//! An analysis activity that follows constant writes to the bank controller.
//!
//! The lifter resolves an address in the switchable region (0x4000-0x7FFF) to the bank of the
//! code using it, and code in bank 0 or RAM to bank 1, because one instruction cannot know which
//! bank is selected. This activity looks at whole functions in bank 0 and RAM: after a known
//! value is written to the bank register, calls, jumps and loads into the switchable region are
//! pointed at the bank that the write selected.
//!
//! Code running from the switchable region that selects another bank switches itself out, so
//! functions there are left alone, except for one repair that applies to every function: a jump
//! that Binary Ninja adds where a block runs on into another function holds a two-byte address,
//! which is pointed back at the bank the jump is in.
//!
//! The architecture reports no branch target for calls, jumps and conditional jumps from bank 0
//! or RAM into the switchable region, so that Binary Ninja does not make functions in bank 1
//! that a bank switch redirects; this activity creates the functions instead. An unconditional
//! jump reports an indirect branch instead, since it has to end its basic block; Binary Ninja
//! cannot resolve that from the instruction alone, so the target is left to this activity too.

use binaryninja::binary_view::{BinaryView, BinaryViewBase, CustomBinaryViewType as _};
use binaryninja::low_level_il::expression::{ExpressionHandler as _, LowLevelILExpressionKind};
use binaryninja::low_level_il::instruction::{InstructionHandler as _, LowLevelILInstructionKind};
use binaryninja::low_level_il::VisitorAction;
use binaryninja::workflow::{activity, Activity, AnalysisContext, Workflow};

use crate::cartridge::{rom_banks, Mbc, CARTRIDGE_TYPE, ROM_SIZE};
use crate::constants::{Constants, Instruction, Llil};
use crate::hardware::{bank_addresses, in_fixed_memory, pointer_size, resolve, SWITCHABLE};
use crate::view::GameboyRomViewType;

const ACTIVITY: &str = "analysis.gameboy.resolveBankSwitches";

/// Adds the activity to the function analysis workflow.
pub fn register_activity() -> Result<(), ()> {
    let config = activity::Config::action(
        ACTIVITY,
        "Game Boy: Resolve Bank Switches",
        "Point calls, jumps and loads into the switchable ROM region at the bank selected by a \
         preceding write of a constant to the bank controller.",
    )
    .eligibility(
        activity::Eligibility::auto()
            .predicate(activity::ViewType::in_([GameboyRomViewType::NAME])),
    );
    let activity = Activity::new_with_action(config, resolve_bank_switches);
    Workflow::cloned("core.function.metaAnalysis")
        .ok_or(())?
        .activity_after(&activity, "core.function.generateLiftedIL")?
        .register()?;
    Ok(())
}

/// What is known about the selected ROM bank at a point in a function.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Selected {
    /// Not reached yet while solving.
    Unreached,
    Bank(u64),
    Unknown,
}

impl Selected {
    fn meet(self, other: Self) -> Self {
        match (self, other) {
            (Self::Unreached, x) | (x, Self::Unreached) => x,
            (Self::Bank(a), Self::Bank(b)) if a == b => self,
            _ => Self::Unknown,
        }
    }
}

/// The bank controller of the cartridge in a view.
struct Cartridge {
    mbc: Mbc,
    /// From the header, to wrap bank numbers the way the controller does.
    banks: Option<u64>,
}

impl Cartridge {
    fn of(view: &BinaryView) -> Option<Self> {
        let byte = |address| view.read_vec(address, 1).first().copied();
        let (cartridge_type, rom_size) = (byte(CARTRIDGE_TYPE)?, byte(ROM_SIZE)?);
        let mbc = Mbc::from_cartridge_type(cartridge_type)?;
        (mbc != Mbc::None).then(|| Self {
            mbc,
            banks: rom_banks(rom_size),
        })
    }

    /// The effect of a store on the selected bank, or `None` if it does not touch the bank
    /// register.
    fn store(&self, address: u64, value: Option<u64>, current: Selected) -> Option<Selected> {
        // Any value tells whether the address is the bank register
        self.mbc.select_bank(address, 0, 1)?;
        let Some(value) = value.and_then(|v| u8::try_from(v).ok()) else {
            return Some(Selected::Unknown);
        };
        let current = match current {
            Selected::Bank(bank) => bank,
            _ => 1,
        };
        let bank = self.mbc.select_bank(address, value, current)?;
        Some(Selected::Bank(match self.banks {
            Some(banks) => bank % banks,
            None => bank,
        }))
    }
}

fn resolve_bank_switches(context: &AnalysisContext) {
    // The lifted IL is rewritten, so that tail calls are translated from the resolved targets.
    // SAFETY: the activity runs inside the analysis of this function, which owns its IL.
    let Some(il) = (unsafe { context.lifted_il_function() }) else {
        return;
    };
    widen_jumps(&il);
    if !in_fixed_memory(context.function().start()) {
        return;
    }
    let view = context.view();
    // Without a modelled bank controller no bank is ever known, but calls still need functions
    let cartridge = Cartridge::of(&view);

    let entries = solve(&il, cartridge.as_ref());
    for block in &il.basic_blocks() {
        let mut selected = entries[block.index()];
        let mut constants = Constants::default();
        for instruction in block.iter() {
            let bank = match selected {
                Selected::Bank(bank) if view.offset_valid(bank_addresses(bank).start) => bank,
                // The lifter's choice for code in bank 0
                _ => 1,
            };
            retarget(&view, &il, &instruction, bank);
            selected = transfer(cartridge.as_ref(), &instruction, selected, &mut constants);
        }
    }
}

/// Points jumps to a two-byte constant address at the bank they are in. Binary Ninja ends a
/// block that runs on into another function with a jump of the architecture's address size, two
/// bytes, which cuts an address in bank 2 or above down to bank 1; the code runs on in its own
/// bank.
fn widen_jumps(il: &Llil) {
    for block in &il.basic_blocks() {
        for instruction in block.iter() {
            let LowLevelILInstructionKind::Jump(op) = instruction.kind() else {
                continue;
            };
            let target = op.target();
            let LowLevelILExpressionKind::ConstPtr(constant) = target.kind() else {
                continue;
            };
            if constant.size() != 2 {
                continue;
            }
            let address = resolve(instruction.address(), constant.value());
            if address != constant.value() {
                let pointer = il.const_ptr_sized(pointer_size(address), address);
                // SAFETY: the replacement is a constant pointer, like the expression it replaces.
                unsafe { il.replace_expression(target.index, pointer) };
            }
        }
    }
}

/// The selected bank on entry to each basic block, by block index.
fn solve(il: &Llil, cartridge: Option<&Cartridge>) -> Vec<Selected> {
    let blocks = il.basic_blocks();
    let mut entries = vec![Selected::Unreached; blocks.len()];
    let mut exits = vec![Selected::Unreached; blocks.len()];
    let mut changed = true;
    while changed {
        changed = false;
        for block in &blocks {
            let index = block.index();
            // The selected bank is not known when the function is called
            let mut entry = if index == 0 {
                Selected::Unknown
            } else {
                Selected::Unreached
            };
            for edge in &block.incoming_edges() {
                entry = entry.meet(exits[edge.source.index()]);
            }
            let mut constants = Constants::default();
            let exit = block.iter().fold(entry, |selected, insn| {
                transfer(cartridge, &insn, selected, &mut constants)
            });
            if (entry, exit) != (entries[index], exits[index]) {
                (entries[index], exits[index]) = (entry, exit);
                changed = true;
            }
        }
    }
    entries
}

/// The selected bank after `instruction`, updating the known constants.
fn transfer(
    cartridge: Option<&Cartridge>,
    instruction: &Instruction,
    selected: Selected,
    constants: &mut Constants,
) -> Selected {
    let mut after = selected;
    if let (LowLevelILInstructionKind::Store(op), Some(cartridge)) = (instruction.kind(), cartridge)
    {
        if let Some(address) = constants.value(&op.dest_expr()) {
            let value = constants.value(&op.source_expr());
            after = cartridge
                .store(address, value, selected)
                .unwrap_or(selected);
        }
    }
    constants.track(instruction);
    after
}

/// Points the switchable-region targets of `instruction` at `bank`, and makes sure that the
/// targets of calls are functions: the architecture leaves them out of the branch information,
/// because it cannot know the bank.
fn retarget(view: &BinaryView, il: &Llil, instruction: &Instruction, bank: u64) {
    #[derive(PartialEq)]
    enum Use {
        Call,
        Jump,
        Load,
    }
    let mut targets = Vec::new();
    match instruction.kind() {
        LowLevelILInstructionKind::Call(op) | LowLevelILInstructionKind::TailCall(op) => {
            targets.push((op.target(), Use::Call));
        }
        LowLevelILInstructionKind::Jump(op) => targets.push((op.target(), Use::Jump)),
        _ => {}
    }
    instruction.visit_tree(&mut |expr| {
        if let LowLevelILExpressionKind::Load(op) = expr.kind() {
            targets.push((op.source_expr(), Use::Load));
        }
        VisitorAction::Descend
    });

    for (target, use_) in targets {
        let LowLevelILExpressionKind::ConstPtr(op) = target.kind() else {
            continue;
        };
        let address = op.value();
        if !SWITCHABLE.contains(&address) {
            continue;
        }
        let resolved = bank_addresses(bank).start + (address - SWITCHABLE.start);
        if resolved != address {
            let pointer = il.const_ptr_sized(pointer_size(resolved), resolved);
            // SAFETY: the replacement is a constant pointer, like the expression it replaces.
            unsafe { il.replace_expression(target.index, pointer) };
        }
        if use_ != Use::Load {
            view.add_auto_function(resolved);
        }
    }
}
