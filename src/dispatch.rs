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
//! At each call to a dispatcher, the activity reads the table after the call, makes functions
//! of its targets and types it as an array of code pointers. Nothing says how long a table is,
//! so it reads 2-byte entries until one is not a ROM address, or points back into the table,
//! or the table reaches the first target after it: tables are often followed by their code.
//!
//! A function that calls a dispatcher returns when the code it dispatches to returns, which
//! Binary Ninja cannot see. Unless analysis finds other ways for it to return, it would be
//! taken as not returning, and its own callers would stop at the call; so it is marked as
//! returning, as Binary Ninja would assume without the dispatcher.

use std::collections::HashSet;

use binaryninja::binary_view::{BinaryView, BinaryViewBase as _, MetadataStoreFlags};
use binaryninja::function::{Function, FunctionUpdateType};
use binaryninja::medium_level_il::{
    MediumLevelILFunction, MediumLevelILLiftedInstruction, MediumLevelILLiftedInstructionKind,
    MediumLevelILLiftedOperand,
};
use binaryninja::types::Type;
use binaryninja::variable::{RegisterValueType, SSAVariable};
use binaryninja::workflow::{activity, Activity, AnalysisContext, Workflow};

use crate::arch::ARCH_NAME;
use crate::hardware::{
    in_fixed_memory, resolve, HEADER_END, HEADER_START, INTERRUPT_HANDLERS, SWITCHABLE, VECTORS_END,
};

const ACTIVITY: &str = "analysis.gameboy.findDispatchers";

/// The most entries a table can have: A selects an entry, and dispatchers double it to index
/// 2-byte entries.
const MAX_ENTRIES: u64 = 128;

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
    let calls = dispatch_calls(&ssa, &view);
    if dispatcher {
        set_can_return(&function, false);
    } else if !calls.is_empty() {
        set_can_return(&function, true);
    }
    for call in calls {
        read_table(&view, &function, call);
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

/// The addresses of the calls to dispatchers in the function of `ssa`.
fn dispatch_calls(ssa: &MediumLevelILFunction, view: &BinaryView) -> Vec<u64> {
    use MediumLevelILLiftedInstructionKind as Kind;
    let mut calls = Vec::new();
    for block in &ssa.basic_blocks() {
        for instruction in block.iter() {
            let instruction = instruction.lift();
            if matches!(instruction.kind, Kind::CallSsa(_) | Kind::CallUntypedSsa(_))
                && calls_a_dispatcher(&instruction, view)
            {
                calls.push(instruction.address);
            }
        }
    }
    calls
}

/// Reads the table after the dispatch call at `call` in `function`: makes functions of its
/// targets, and types it as an array of code pointers.
fn read_table(view: &BinaryView, function: &Function, call: u64) {
    let mut opcode = [0];
    if view.read(&mut opcode, call) != 1 {
        return;
    }
    // Only rst and an unconditional call can be followed by a table: after a conditional call
    // that is not taken, execution goes on there
    let table = match opcode[0] {
        0xCD => call + 3,
        op if op & 0xC7 == 0xC7 => call + 1,
        _ => return,
    };
    let read = |address| {
        let mut entry = [0; 2];
        (view.read(&mut entry, address) == 2).then(|| u16::from_le_bytes(entry))
    };
    let entries = table_entries(table, read);
    if entries.is_empty() {
        return;
    }
    for target in entries.iter().flatten() {
        view.add_auto_function(*target);
    }
    let pointer = Type::pointer(&function.arch(), &Type::void());
    view.define_auto_data_var(table, &Type::array(&pointer, entries.len() as u64));
}

/// The entries of the table at view address `table`, read with `read`: the view addresses of
/// their targets, or `None` for a target in the switchable region from a table in fixed memory,
/// whose bank is not known.
fn table_entries(table: u64, read: impl Fn(u64) -> Option<u16>) -> Vec<Option<u64>> {
    let mut entries = Vec::new();
    let mut end = table + 2 * MAX_ENTRIES;
    let mut entry = table;
    while entry + 2 <= end {
        let Some(value) = read(entry).map(u64::from) else {
            break;
        };
        if value >= SWITCHABLE.end || !can_be_entered(value) {
            break;
        }
        let target = (!in_fixed_memory(table) || !SWITCHABLE.contains(&value))
            .then(|| resolve(table, value));
        if let Some(target) = target {
            if (table..entry + 2).contains(&target) {
                break;
            }
            if target > entry {
                end = end.min(target);
            }
        }
        entries.push(target);
        entry += 2;
    }
    entries
}

/// Whether code can start at `address`, as far as the layout of bank 0 tells. The vectors
/// (0x00-0x67) are entered only at their addresses, though their code may run on past the next
/// one, and the cartridge header (0x104-0x14F) is data. Games put code anywhere else, the free
/// space between the vectors and the entry point included.
fn can_be_entered(address: u64) -> bool {
    let vector = INTERRUPT_HANDLERS.iter().any(|&(_, v)| v == address);
    let in_vectors = address < VECTORS_END && !vector;
    let in_header = (HEADER_START..HEADER_END).contains(&address);
    !in_vectors && !in_header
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Reads entries from `bytes` placed at view address `at`.
    fn reader(at: u64, bytes: &[u8]) -> impl Fn(u64) -> Option<u16> + '_ {
        move |address| {
            let offset = usize::try_from(address.checked_sub(at)?).ok()?;
            Some(u16::from_le_bytes(
                bytes.get(offset..offset + 2)?.try_into().ok()?,
            ))
        }
    }

    #[test]
    fn tables_end_where_their_first_target_after_them_starts() {
        // 0x1004: dw 0x1008, 0x1010; then code at 0x1008 that reads as an entry 0x2000
        let bytes = [0x08, 0x10, 0x10, 0x10, 0x00, 0x20, 0x00, 0x20];
        let entries = table_entries(0x1004, reader(0x1004, &bytes));
        assert_eq!(entries, [Some(0x1008), Some(0x1010)]);
    }

    #[test]
    fn tables_end_at_an_entry_outside_rom() {
        let bytes = [0x00, 0x20, 0x00, 0x30, 0x00, 0xC1, 0x00, 0x20];
        let entries = table_entries(0x1004, reader(0x1004, &bytes));
        assert_eq!(entries, [Some(0x2000), Some(0x3000)]);
    }

    #[test]
    fn tables_end_at_an_entry_into_the_table() {
        let bytes = [0x00, 0x20, 0x04, 0x10, 0x00, 0x20];
        let entries = table_entries(0x1004, reader(0x1004, &bytes));
        assert_eq!(entries, [Some(0x2000)]);
    }

    #[test]
    fn tables_end_at_an_entry_into_the_vectors_or_the_header() {
        // Vectors, the entry point, then an address inside the vector area, as Heisei Tensai
        // Bakabon's code after a table reads
        let bytes = [0x08, 0x00, 0x40, 0x00, 0x00, 0x01, 0x04, 0x00, 0x00, 0x20];
        let entries = table_entries(0x1004, reader(0x1004, &bytes));
        assert_eq!(entries, [Some(0x08), Some(0x40), Some(0x100)]);
        // An address in the cartridge header
        let bytes = [0x00, 0x20, 0x34, 0x01, 0x00, 0x20];
        let entries = table_entries(0x1004, reader(0x1004, &bytes));
        assert_eq!(entries, [Some(0x2000)]);
        // The free space after the vectors holds code
        let bytes = [0x80, 0x00, 0xD3, 0x00, 0x00, 0x20];
        let entries = table_entries(0x1004, reader(0x1004, &bytes));
        assert_eq!(entries, [Some(0x80), Some(0xD3), Some(0x2000)]);
    }

    #[test]
    fn tables_have_at_most_128_entries() {
        let bytes = [0x00, 0x30].repeat(200);
        let entries = table_entries(0x1004, reader(0x1004, &bytes));
        assert_eq!(entries.len(), 128);
    }

    #[test]
    fn banked_entries_resolve_to_the_bank_of_the_table() {
        // A table in bank 3 that points into bank 3 and bank 0
        let bytes = [0x00, 0x50, 0x00, 0x20, 0x00, 0xC1];
        let entries = table_entries(0x3_4000, reader(0x3_4000, &bytes));
        assert_eq!(entries, [Some(0x3_5000), Some(0x2000)]);
    }

    #[test]
    fn banked_entries_from_fixed_memory_have_no_known_bank() {
        let bytes = [0x00, 0x50, 0x00, 0x20, 0x00, 0xC1];
        let entries = table_entries(0x1004, reader(0x1004, &bytes));
        assert_eq!(entries, [None, Some(0x2000)]);
    }
}
