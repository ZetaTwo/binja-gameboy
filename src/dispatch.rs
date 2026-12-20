//! An analysis activity that recognizes routines that dispatch through a table after the call.
//!
//! Games often branch on a value with `rst` or `call` to a routine that pops its return
//! address, reads the entry selected by A from the table of addresses that follows the call,
//! and jumps there. The call never comes back to the byte after it. Binary Ninja assumes it
//! does, as it must for a jump to an address it cannot know, so the table is disassembled as
//! code.
//!
//! The activity recognizes these routines in Binary Ninja's own data flow, so it does not
//! depend on the registers or the instructions a game uses: a dispatcher never returns, and
//! ends in jumps to values read from memory at addresses computed from its return address, or
//! in tail calls to dispatchers. It marks dispatchers as not returning, so that calls to them
//! do not fall through, and records them in function metadata.
//!
//! A function that calls a dispatcher returns when the code it dispatches to returns, which
//! Binary Ninja cannot see. Unless analysis finds other ways for it to return, it would be
//! taken as not returning, and its own callers would stop at the call; so it is marked as
//! returning, as Binary Ninja would assume without the dispatcher.

use std::collections::HashSet;

use binaryninja::binary_view::{BinaryView, MetadataStoreFlags};
use binaryninja::function::{Function, FunctionUpdateType};
use binaryninja::medium_level_il::{
    MediumLevelILFunction, MediumLevelILLiftedInstruction, MediumLevelILLiftedInstructionKind,
    MediumLevelILLiftedOperand,
};
use binaryninja::variable::{RegisterValueType, SSAVariable};
use binaryninja::workflow::{activity, Activity, AnalysisContext, Workflow};

use crate::arch::ARCH_NAME;

const ACTIVITY: &str = "analysis.gameboy.findDispatchers";

/// The function metadata that marks a dispatcher.
pub const DISPATCHER: &str = "gameboy.dispatcher";

/// Adds the activity to the function analysis workflow, after Binary Ninja's own decision on
/// whether a function returns.
pub fn register_activity() -> Result<(), ()> {
    let config = activity::Config::action(
        ACTIVITY,
        "Game Boy: Find Dispatchers",
        "Recognize routines that jump through a table after the call, and stop calls to them \
         from falling through into the table.",
    )
    .eligibility(activity::Eligibility::auto().predicate(activity::Platform::in_([ARCH_NAME])));
    let activity = Activity::new_with_action(config, find_dispatchers);
    Workflow::cloned("core.function.metaAnalysis")
        .ok_or(())?
        .activity_after(&activity, "core.function.checkForReturn")?
        .register()?;
    Ok(())
}

/// Whether `function` was recognized as a dispatcher.
pub fn is_dispatcher(function: &Function) -> bool {
    function.query_metadata(DISPATCHER).is_some()
}

fn find_dispatchers(context: &AnalysisContext) {
    // Only the analysis modes that build MLIL can tell
    let Some(mlil) = context.mlil_function() else {
        return;
    };
    let ssa = mlil.ssa_form();
    let function = context.function();
    let view = function.view();
    let dispatcher = dispatches(&ssa, &view);
    if dispatcher {
        set_can_return(&function, false);
    } else if calls_dispatcher(&ssa, &view) {
        set_can_return(&function, true);
    }
    if dispatcher != is_dispatcher(&function) {
        if dispatcher {
            function.store_metadata(DISPATCHER, true, MetadataStoreFlags::PERSISTENT);
        } else {
            function.remove_metadata(DISPATCHER);
        }
        function.mark_caller_updates_required(FunctionUpdateType::FullAutoFunctionUpdate);
    }
}

/// Sets whether `function` can return, and has its callers analyzed again if that changes.
fn set_can_return(function: &Function, can_return: bool) {
    if function.can_return().contents != can_return {
        function.set_can_return_auto(can_return);
        function.mark_caller_updates_required(FunctionUpdateType::FullAutoFunctionUpdate);
    }
}

/// Whether the function of `ssa` is a dispatcher: it never returns, and every jump that leaves
/// it goes to a value read through its return address or to another dispatcher.
fn dispatches(ssa: &MediumLevelILFunction, view: &BinaryView) -> bool {
    use MediumLevelILLiftedInstructionKind as Kind;
    let mut dispatches = false;
    for block in &ssa.basic_blocks() {
        for instruction in block.iter() {
            let instruction = instruction.lift();
            let dispatch = match &instruction.kind {
                Kind::Ret(_) | Kind::JumpTo(_) => false,
                Kind::Jump(op) => depends_on(ssa, &op.dest, &mut HashSet::new(), &|expr| {
                    is_read_through_return_address(ssa, expr)
                }),
                Kind::Tailcall(_) | Kind::TailcallSsa(_) | Kind::TailcallUntypedSsa(_) => {
                    calls_a_dispatcher(&instruction, view)
                }
                _ => continue,
            };
            if !dispatch {
                return false;
            }
            dispatches = true;
        }
    }
    dispatches
}

/// Whether the function of `ssa` calls a dispatcher.
fn calls_dispatcher(ssa: &MediumLevelILFunction, view: &BinaryView) -> bool {
    use MediumLevelILLiftedInstructionKind as Kind;
    ssa.basic_blocks().iter().any(|block| {
        block.iter().any(|instruction| {
            let instruction = instruction.lift();
            matches!(instruction.kind, Kind::CallSsa(_) | Kind::CallUntypedSsa(_))
                && calls_a_dispatcher(&instruction, view)
        })
    })
}

/// Whether `call`, a call or tail call, goes to a constant address where a dispatcher starts.
fn calls_a_dispatcher(call: &MediumLevelILLiftedInstruction, view: &BinaryView) -> bool {
    use MediumLevelILLiftedInstructionKind as Kind;
    let target = call
        .operands()
        .into_iter()
        .find_map(|(name, operand)| match operand {
            MediumLevelILLiftedOperand::Expr(dest) if name == "dest" => match dest.kind {
                Kind::ConstPtr(op) | Kind::Const(op) => Some(op.constant),
                _ => None,
            },
            _ => None,
        });
    target.is_some_and(|target| view.functions_at(target).iter().any(|f| is_dispatcher(&f)))
}

/// Whether `expr` is a value read from memory at an address computed from the return address.
fn is_read_through_return_address(
    ssa: &MediumLevelILFunction,
    expr: &MediumLevelILLiftedInstruction,
) -> bool {
    use MediumLevelILLiftedInstructionKind as Kind;
    match &expr.kind {
        Kind::Load(op) => depends_on(ssa, &op.src, &mut HashSet::new(), &|e| {
            is_return_address(ssa, e)
        }),
        Kind::LoadSsa(op) => depends_on(ssa, &op.src, &mut HashSet::new(), &|e| {
            is_return_address(ssa, e)
        }),
        _ => false,
    }
}

/// Whether Binary Ninja's data flow knows `expr` to be the function's return address.
fn is_return_address(ssa: &MediumLevelILFunction, expr: &MediumLevelILLiftedInstruction) -> bool {
    ssa.instruction_from_expr_index(expr.expr_index)
        .is_some_and(|e| e.value().state == RegisterValueType::ReturnAddressValue)
}

/// Whether `expr`, or a value it is computed from, satisfies `leaf`. Variables are followed to
/// the assignments that define them, but not into the results of calls.
fn depends_on(
    ssa: &MediumLevelILFunction,
    expr: &MediumLevelILLiftedInstruction,
    seen: &mut HashSet<SSAVariable>,
    leaf: &dyn Fn(&MediumLevelILLiftedInstruction) -> bool,
) -> bool {
    if leaf(expr) {
        return true;
    }
    expr.operands()
        .into_iter()
        .any(|(_, operand)| match operand {
            MediumLevelILLiftedOperand::Expr(e) => depends_on(ssa, &e, seen, leaf),
            MediumLevelILLiftedOperand::ExprList(list) => {
                list.iter().any(|e| depends_on(ssa, e, seen, leaf))
            }
            MediumLevelILLiftedOperand::VarSsa(var) => variable_depends_on(ssa, var, seen, leaf),
            MediumLevelILLiftedOperand::VarSsaList(vars) => vars
                .into_iter()
                .any(|var| variable_depends_on(ssa, var, seen, leaf)),
            _ => false,
        })
}

/// Whether the value assigned to `var` depends on a value that satisfies `leaf`.
fn variable_depends_on(
    ssa: &MediumLevelILFunction,
    var: SSAVariable,
    seen: &mut HashSet<SSAVariable>,
    leaf: &dyn Fn(&MediumLevelILLiftedInstruction) -> bool,
) -> bool {
    use MediumLevelILLiftedInstructionKind as Kind;
    if !seen.insert(var) {
        return false;
    }
    let Some(definition) = ssa.ssa_variable_definition(&var) else {
        return false;
    };
    let definition = definition.lift();
    match definition.kind {
        Kind::SetVarSsa(_)
        | Kind::SetVarSsaField(_)
        | Kind::SetVarAliased(_)
        | Kind::SetVarAliasedField(_)
        | Kind::SetVarSplitSsa(_)
        | Kind::VarPhi(_) => {}
        _ => return false,
    }
    // The operands other than the assigned variables: for a write to part of a variable, the
    // value written and the previous version that keeps the rest
    definition
        .operands()
        .into_iter()
        .filter(|(name, _)| !matches!(*name, "dest" | "high" | "low"))
        .any(|(_, operand)| match operand {
            MediumLevelILLiftedOperand::Expr(e) => depends_on(ssa, &e, seen, leaf),
            MediumLevelILLiftedOperand::VarSsa(var) => variable_depends_on(ssa, var, seen, leaf),
            MediumLevelILLiftedOperand::VarSsaList(vars) => vars
                .into_iter()
                .any(|var| variable_depends_on(ssa, var, seen, leaf)),
            _ => false,
        })
}
