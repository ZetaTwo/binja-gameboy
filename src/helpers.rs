//! An analysis activity that recognizes bank switch helpers, and records what each does as a
//! summary in its function metadata, for the bank switch activity to apply at calls to it.
//!
//! Many games do not write the bank register where they switch banks, but call a routine that
//! does it. Two kinds are recognized, from the flow of values through a routine in bank 0 or
//! RAM:
//!
//! * a routine that selects the bank given in a register and returns with it selected, like
//!   `ld (0x2000), a; ret`;
//! * a far call: a routine that selects the bank given in a register and calls or jumps to an
//!   address given in another register, or to a fixed address in the switchable region, like
//!   Pokémon's `Bankswitch` (bank in B, address in HL).
//!
//! A routine that only jumps to an address given in a register, like `jp hl`, is recorded too,
//! so that a routine that selects a bank and calls it is a far call.
//!
//! Summaries compose: a routine that calls a recognized helper is summarized through the
//! helper's summary, and when a summary changes, the callers are analyzed again.

use std::collections::HashMap;

use binaryninja::architecture::CoreRegister;
use binaryninja::binary_view::MetadataStoreFlags;
use binaryninja::binary_view::{BinaryView, CustomBinaryViewType as _};
use binaryninja::function::{Function, FunctionUpdateType};
use binaryninja::low_level_il::expression::{
    ExpressionHandler as _, LowLevelILExpression, LowLevelILExpressionKind, ValueExpr,
};
use binaryninja::low_level_il::function::{Mutable, NonSSA};
use binaryninja::low_level_il::instruction::{InstructionHandler as _, LowLevelILInstructionKind};
use binaryninja::low_level_il::LowLevelILRegisterKind;
use binaryninja::metadata::Metadata;
use binaryninja::rc::Ref;
use binaryninja::workflow::{activity, Activity, AnalysisContext, Workflow};

use crate::banking::Cartridge;
use crate::constants::{Instruction, Llil, Registers};
use crate::hardware::{in_fixed_memory, SWITCHABLE};
use crate::registers::Register;
use crate::view::GameboyRomViewType;

const ACTIVITY: &str = "analysis.gameboy.findBankHelpers";

/// The function metadata that records a helper's summary.
const SELECTS_BANK: &str = "gameboy.selects_bank";
const FAR_CALL: &str = "gameboy.far_call";
const CALLS_THROUGH: &str = "gameboy.calls_through";

/// Adds the activity to the function analysis workflow.
pub fn register_activity() -> Result<(), ()> {
    let config = activity::Config::action(
        ACTIVITY,
        "Game Boy: Find Bank Switch Helpers",
        "Recognize routines that select the ROM bank given in a register, and far calls that \
         call an address in a bank given in registers, for bank switch resolution to follow.",
    )
    .eligibility(
        activity::Eligibility::auto()
            .predicate(activity::ViewType::in_([GameboyRomViewType::NAME])),
    );
    let activity = Activity::new_with_action(config, find_helpers);
    Workflow::cloned("core.function.metaAnalysis")
        .ok_or(())?
        .activity_after(&activity, "core.function.generateLiftedIL")?
        .register()?;
    Ok(())
}

/// What a helper does, as far as bank switching goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Summary {
    /// Selects the bank in the register on entry, and returns with it selected.
    SelectsBank(Register),
    /// Calls or jumps to `target` in `bank`: each is a register on entry, or a constant (a bank
    /// number, or an address in the switchable region).
    FarCall { bank: Value, target: Value },
    /// Jumps to the address in the register on entry, without switching banks.
    CallsThrough(Register),
}

impl Summary {
    /// The summary recorded for `function`, if any.
    pub fn of(function: &Function) -> Option<Self> {
        let register = |metadata: Ref<Metadata>| {
            let name = metadata.get_string()?;
            register_named(&name.to_string_lossy())
        };
        if let Some(bank) = function.query_metadata(SELECTS_BANK).and_then(register) {
            return Some(Self::SelectsBank(bank));
        }
        if let Some(through) = function.query_metadata(CALLS_THROUGH).and_then(register) {
            return Some(Self::CallsThrough(through));
        }
        // A register is recorded by its name, a constant as a number
        let value = |metadata: &Ref<Metadata>| match metadata.get_unsigned_integer() {
            Some(constant) => Some(Value::Const(constant)),
            None => register(metadata.clone()).map(Value::Entry),
        };
        let far_call = function.query_metadata(FAR_CALL)?.get_value_store()?;
        let bank = value(far_call.get("bank")?)?;
        let target = value(far_call.get("target")?)?;
        Some(Self::FarCall { bank, target })
    }

    /// The summary of the function at the constant address `target` calls, if any.
    pub fn at(view: &BinaryView, target: u64) -> Option<Self> {
        view.functions_at(target).iter().find_map(|f| Self::of(&f))
    }

    /// Records `summary` for `function`, replacing what was recorded.
    fn store(function: &Function, summary: Option<Self>) {
        for key in [SELECTS_BANK, FAR_CALL, CALLS_THROUGH] {
            function.remove_metadata(key);
        }
        let name = Register::as_str;
        match summary {
            None => {}
            Some(Self::SelectsBank(bank)) => {
                function.store_metadata(SELECTS_BANK, name(bank), MetadataStoreFlags::PERSISTENT);
            }
            Some(Self::CallsThrough(through)) => {
                let value = name(through);
                function.store_metadata(CALLS_THROUGH, value, MetadataStoreFlags::PERSISTENT);
            }
            Some(Self::FarCall { bank, target }) => {
                let value = |value| -> Ref<Metadata> {
                    match value {
                        Value::Entry(register) => name(register).into(),
                        Value::Const(constant) => constant.into(),
                    }
                };
                let far_call: HashMap<&str, Ref<Metadata>> =
                    HashMap::from([("bank", value(bank)), ("target", value(target))]);
                function.store_metadata(FAR_CALL, far_call, MetadataStoreFlags::PERSISTENT);
            }
        }
    }
}

fn register_named(name: &str) -> Option<Register> {
    Register::ALL.into_iter().find(|r| r.as_str() == name)
}

/// A value in a routine, relative to its entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Value {
    /// The value a register had on entry.
    Entry(Register),
    Const(u64),
}

/// The selected bank at a point in a routine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Bank {
    /// Not reached yet while solving.
    Unreached,
    /// Not written since the routine was entered.
    Unchanged,
    Selected(Value),
    Unknown,
}

impl Bank {
    fn meet(self, other: Self) -> Self {
        match (self, other) {
            (Self::Unreached, x) | (x, Self::Unreached) => x,
            (a, b) if a == b => a,
            _ => Self::Unknown,
        }
    }
}

/// What is known at a point in a routine: register values, the selected bank, and values stored
/// at constant addresses, such as a saved copy of the selected bank.
#[derive(Clone, PartialEq)]
struct State {
    registers: Registers<Value>,
    bank: Bank,
    memory: HashMap<u64, Value>,
}

impl State {
    fn unreached() -> Self {
        Self {
            registers: Registers::default(),
            bank: Bank::Unreached,
            memory: HashMap::new(),
        }
    }

    /// The state on entry: every register holds its own entry value.
    fn entry() -> Self {
        let registers = Register::ALL
            .into_iter()
            .filter(|r| !matches!(r, Register::SP | Register::PC))
            .map(|r| {
                use binaryninja::architecture::Register as _;
                (r.id(), Value::Entry(r))
            })
            .collect();
        Self {
            registers,
            bank: Bank::Unchanged,
            memory: HashMap::new(),
        }
    }

    fn meet(&self, other: &Self) -> Self {
        if self.bank == Bank::Unreached {
            return other.clone();
        }
        if other.bank == Bank::Unreached {
            return self.clone();
        }
        let mut registers = self.registers.clone();
        registers.keep_equal(&other.registers);
        let mut memory = self.memory.clone();
        memory.retain(|address, value| other.memory.get(address) == Some(value));
        Self {
            registers,
            bank: self.bank.meet(other.bank),
            memory,
        }
    }

    fn value(&self, expr: &LowLevelILExpression<Mutable, NonSSA, ValueExpr>) -> Option<Value> {
        match expr.kind() {
            LowLevelILExpressionKind::Const(op) | LowLevelILExpressionKind::ConstPtr(op) => {
                Some(Value::Const(op.value()))
            }
            LowLevelILExpressionKind::Reg(op) => self.registers.get(op.source_reg().id()),
            LowLevelILExpressionKind::Load(op) => match self.value(&op.source_expr()) {
                Some(Value::Const(address)) => self.memory.get(&address).copied(),
                _ => None,
            },
            _ => None,
        }
    }

    fn register(&self, register: Register) -> Option<Value> {
        use binaryninja::architecture::Register as _;
        self.registers.get(register.id())
    }

    /// Forgets what a call may change: the memory, and the registers in `clobbered`, or every
    /// register if those are not known.
    fn forget(&mut self, clobbered: Option<Vec<CoreRegister>>) {
        match clobbered {
            Some(clobbered) => {
                for register in clobbered {
                    self.registers
                        .set(LowLevelILRegisterKind::Arch(register), None);
                }
            }
            None => self.registers.clear(),
        }
        self.memory.clear();
    }
}

/// What leaves a routine, as found while walking it.
#[derive(Default)]
struct Exits {
    /// The selected bank at each return.
    returns: Vec<Bank>,
    /// Calls and jumps to an entry value or to the switchable region, with the bank selected.
    transfers: Vec<(Value, Bank)>,
    /// Whether anything else leaves the routine, such as a jump to an unknown address.
    other: bool,
}

fn find_helpers(context: &AnalysisContext) {
    let function = context.function();
    if !in_fixed_memory(function.start()) {
        return;
    }
    let view = context.view();
    let Some(cartridge) = Cartridge::of(&view) else {
        return;
    };
    // SAFETY: the activity runs inside the analysis of this function, which owns its IL; it is
    // only read here.
    let Some(il) = (unsafe { context.lifted_il_function() }) else {
        return;
    };
    let summary = summarize(&il, &view, &cartridge);
    if summary != Summary::of(&function) {
        Summary::store(&function, summary);
        function.mark_caller_updates_required(FunctionUpdateType::FullAutoFunctionUpdate);
    }
}

/// The summary of the routine of `il`, if it is a bank switch helper.
fn summarize(il: &Llil, view: &BinaryView, cartridge: &Cartridge) -> Option<Summary> {
    classify(&walk(il, view, cartridge))
}

/// The summary of a routine that is left the ways `exits` gives, if it is one.
fn classify(exits: &Exits) -> Option<Summary> {
    // A far call: the first transfer to an address given on entry with a known bank selected,
    // or to a fixed address in the switchable region with the bank from a register (with a
    // constant bank as well, it is a plain jump, which the bank switch activity follows)
    let far_call = exits.transfers.iter().find_map(|&(target, bank)| {
        let Bank::Selected(bank) = bank else {
            return None;
        };
        let given = match (target, bank) {
            (Value::Entry(_), _) => true,
            (Value::Const(address), Value::Entry(_)) => SWITCHABLE.contains(&address),
            (Value::Const(_), Value::Const(_)) => false,
        };
        given.then_some(Summary::FarCall { bank, target })
    });
    if far_call.is_some() {
        return far_call;
    }
    if exits.other {
        return None;
    }
    // Selects a bank: every return has the bank from the same register selected
    if let Some(&Bank::Selected(Value::Entry(bank))) = exits.returns.first() {
        let all = exits
            .returns
            .iter()
            .all(|&b| b == Bank::Selected(Value::Entry(bank)));
        if all && exits.transfers.is_empty() {
            return Some(Summary::SelectsBank(bank));
        }
    }
    // Calls through a register: only jumps to the same entry value, with no bank switch
    if let Some(&(Value::Entry(through), Bank::Unchanged)) = exits.transfers.first() {
        let all = exits
            .transfers
            .iter()
            .all(|&t| t == (Value::Entry(through), Bank::Unchanged));
        if all && exits.returns.is_empty() {
            return Some(Summary::CallsThrough(through));
        }
    }
    None
}

/// Solves the state on entry to each block of `il`, then collects how the routine is left.
fn walk(il: &Llil, view: &BinaryView, cartridge: &Cartridge) -> Exits {
    let blocks = il.basic_blocks();
    let mut entries = vec![State::unreached(); blocks.len()];
    let mut exits = vec![State::unreached(); blocks.len()];
    let mut changed = true;
    while changed {
        changed = false;
        for block in &blocks {
            let index = block.index();
            let mut entry = if index == 0 {
                State::entry()
            } else {
                State::unreached()
            };
            for edge in &block.incoming_edges() {
                entry = entry.meet(&exits[edge.source.index()]);
            }
            let mut state = entry.clone();
            for instruction in block.iter() {
                transfer(
                    &instruction,
                    &mut state,
                    view,
                    cartridge,
                    &mut Exits::default(),
                );
            }
            if entry != entries[index] || state != exits[index] {
                (entries[index], exits[index]) = (entry, state);
                changed = true;
            }
        }
    }

    let mut found = Exits::default();
    for block in &blocks {
        let mut state = entries[block.index()].clone();
        if state.bank == Bank::Unreached {
            continue;
        }
        for instruction in block.iter() {
            transfer(&instruction, &mut state, view, cartridge, &mut found);
        }
    }
    found
}

/// Applies the effect of `instruction` to `state`, and records in `exits` how it leaves the
/// routine, if it does.
fn transfer(
    instruction: &Instruction,
    state: &mut State,
    view: &BinaryView,
    cartridge: &Cartridge,
    exits: &mut Exits,
) {
    match instruction.kind() {
        LowLevelILInstructionKind::SetReg(op) => {
            let value = state.value(&op.source_expr());
            state.registers.set(op.dest_reg(), value);
        }
        LowLevelILInstructionKind::SetRegSplit(op) => {
            state.registers.set(op.dest_reg_high(), None);
            state.registers.set(op.dest_reg_low(), None);
        }
        LowLevelILInstructionKind::Store(op) => {
            let value = state.value(&op.source_expr());
            match state.value(&op.dest_expr()) {
                Some(Value::Const(address)) if cartridge.selects_bank(address) => {
                    state.bank = value.map_or(Bank::Unknown, Bank::Selected);
                }
                Some(Value::Const(address)) => match value {
                    Some(value) => {
                        state.memory.insert(address, value);
                    }
                    None => {
                        state.memory.remove(&address);
                    }
                },
                // A store through an unknown pointer may change anything in memory
                _ => state.memory.clear(),
            }
        }
        LowLevelILInstructionKind::Call(op) => {
            let target = constant(&op.target());
            let summary = target.and_then(|t| Summary::at(view, t));
            apply_call(summary, state, exits, false);
            state.forget(target.and_then(|t| clobbered_registers(view, t)));
        }
        LowLevelILInstructionKind::TailCall(op) => {
            let summary = constant(&op.target()).and_then(|t| Summary::at(view, t));
            let target = constant(&op.target());
            match summary {
                Some(summary) => apply_call(Some(summary), state, exits, true),
                None => match target {
                    Some(address) if SWITCHABLE.contains(&address) => {
                        exits.transfers.push((Value::Const(address), state.bank));
                    }
                    // Another routine finishes this one, with the bank as it is
                    _ => exits.returns.push(state.bank),
                },
            }
        }
        LowLevelILInstructionKind::Jump(op) => match state.value(&op.target()) {
            Some(target @ Value::Entry(_)) => exits.transfers.push((target, state.bank)),
            Some(target @ Value::Const(address)) if SWITCHABLE.contains(&address) => {
                exits.transfers.push((target, state.bank));
            }
            _ => exits.other = true,
        },
        LowLevelILInstructionKind::Ret(_) => exits.returns.push(state.bank),
        LowLevelILInstructionKind::JumpTo(_) => exits.other = true,
        _ => {}
    }
}

/// Applies the summary of a called routine to `state`; with `tail`, the call also leaves the
/// routine.
fn apply_call(summary: Option<Summary>, state: &mut State, exits: &mut Exits, tail: bool) {
    match summary {
        Some(Summary::SelectsBank(register)) => {
            state.bank = state
                .register(register)
                .map_or(Bank::Unknown, Bank::Selected);
            if tail {
                exits.returns.push(state.bank);
            }
        }
        Some(Summary::CallsThrough(register)) => {
            if let Some(target) = state.register(register) {
                exits.transfers.push((target, state.bank));
            }
        }
        Some(Summary::FarCall { bank, target }) => {
            let value = |value| match value {
                Value::Entry(register) => state.register(register),
                constant @ Value::Const(_) => Some(constant),
            };
            if let (Some(target), Some(bank)) = (value(target), value(bank)) {
                exits.transfers.push((target, Bank::Selected(bank)));
            }
        }
        None if tail => exits.returns.push(state.bank),
        None => {}
    }
}

/// The registers that the function at `address` may change, once Binary Ninja knows them.
fn clobbered_registers(view: &BinaryView, address: u64) -> Option<Vec<CoreRegister>> {
    let function = view.function_at(&*view.default_platform()?, address)?;
    let clobbered = function.clobbered_registers();
    (clobbered.confidence > 0).then(|| clobbered.contents.iter().collect())
}

/// The address `expr` is, if it is a constant.
fn constant(expr: &LowLevelILExpression<Mutable, NonSSA, ValueExpr>) -> Option<u64> {
    match expr.kind() {
        LowLevelILExpressionKind::Const(op) | LowLevelILExpressionKind::ConstPtr(op) => {
            Some(op.value())
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: Register = Register::A;
    const B: Register = Register::B;
    const HL: Register = Register::HL;

    fn exits(returns: &[Bank], transfers: &[(Value, Bank)], other: bool) -> Exits {
        Exits {
            returns: returns.to_vec(),
            transfers: transfers.to_vec(),
            other,
        }
    }

    #[test]
    fn a_routine_that_returns_with_the_bank_from_a_register_selects_it() {
        let selected = Bank::Selected(Value::Entry(A));
        assert_eq!(
            classify(&exits(&[selected, selected], &[], false)),
            Some(Summary::SelectsBank(A))
        );
    }

    #[test]
    fn a_selector_must_select_the_same_register_at_every_return() {
        let returns = [Bank::Selected(Value::Entry(A)), Bank::Unchanged];
        assert_eq!(classify(&exits(&returns, &[], false)), None);
        let returns = [
            Bank::Selected(Value::Entry(A)),
            Bank::Selected(Value::Entry(B)),
        ];
        assert_eq!(classify(&exits(&returns, &[], false)), None);
        let returns = [Bank::Selected(Value::Const(3))];
        assert_eq!(classify(&exits(&returns, &[], false)), None);
    }

    #[test]
    fn a_selector_that_also_jumps_away_is_not_one() {
        let selected = Bank::Selected(Value::Entry(A));
        let jump = (Value::Entry(HL), Bank::Unchanged);
        assert_eq!(classify(&exits(&[selected], &[jump], false)), None);
        assert_eq!(classify(&exits(&[selected], &[], true)), None);
    }

    #[test]
    fn a_transfer_with_the_bank_from_a_register_is_a_far_call() {
        let bank = Bank::Selected(Value::Entry(B));
        // Pokémon's Bankswitch also returns, through the code it pushes to restore the bank
        let returns = [Bank::Unknown];
        assert_eq!(
            classify(&exits(&returns, &[(Value::Entry(HL), bank)], true)),
            Some(Summary::FarCall {
                bank: Value::Entry(B),
                target: Value::Entry(HL)
            })
        );
        assert_eq!(
            classify(&exits(&[], &[(Value::Const(0x4100), bank)], false)),
            Some(Summary::FarCall {
                bank: Value::Entry(B),
                target: Value::Const(0x4100)
            })
        );
    }

    #[test]
    fn a_far_call_needs_a_switchable_target_and_something_given_on_entry() {
        let fixed_target = (Value::Const(0x0200), Bank::Selected(Value::Entry(B)));
        assert_eq!(classify(&exits(&[], &[fixed_target], false)), None);
        // Wario Blast selects bank 7 and calls HL
        let constant_bank = (Value::Entry(HL), Bank::Selected(Value::Const(7)));
        assert_eq!(
            classify(&exits(&[], &[constant_bank], false)),
            Some(Summary::FarCall {
                bank: Value::Const(7),
                target: Value::Entry(HL)
            })
        );
        // A jump to a fixed address in a fixed bank is followed where it is
        let plain_jump = (Value::Const(0x4100), Bank::Selected(Value::Const(7)));
        assert_eq!(classify(&exits(&[], &[plain_jump], false)), None);
    }

    #[test]
    fn a_routine_that_only_jumps_through_a_register_calls_through_it() {
        let jump = (Value::Entry(HL), Bank::Unchanged);
        assert_eq!(
            classify(&exits(&[], &[jump, jump], false)),
            Some(Summary::CallsThrough(HL))
        );
        assert_eq!(classify(&exits(&[Bank::Unchanged], &[jump], false)), None);
        assert_eq!(classify(&exits(&[], &[jump], true)), None);
    }

    #[test]
    fn a_routine_with_no_exits_has_no_summary() {
        assert_eq!(classify(&exits(&[], &[], false)), None);
        assert_eq!(classify(&exits(&[Bank::Unchanged], &[], false)), None);
    }
}
