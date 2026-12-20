//! An analysis activity that makes functions of the switchable-region targets of calls and jumps
//! from bank 0 and RAM.
//!
//! The architecture reports no branch target for calls and conditional jumps from bank 0 or RAM
//! into the switchable region (0x4000-0x7FFF), and an indirect branch for unconditional jumps
//! there, because one instruction cannot know which bank is selected: a target in bank 1 would
//! make a stray function wherever a bank switch points the reference at another bank. This
//! activity runs after the bank switch activity, if that one runs, and makes functions of the
//! targets the lifted IL ends up with; without it, they are the bank 1 addresses the lifter
//! chose. It runs in every view with the `LR35902` architecture, raw ones included, so that
//! turning bank switch resolution off does not lose functions.

use binaryninja::binary_view::BinaryViewBase as _;
use binaryninja::low_level_il::expression::{ExpressionHandler as _, LowLevelILExpressionKind};
use binaryninja::low_level_il::instruction::{InstructionHandler as _, LowLevelILInstructionKind};
use binaryninja::workflow::{activity, Activity, AnalysisContext, Workflow};

use crate::arch::ARCH_NAME;
use crate::hardware::{in_fixed_memory, SWITCHABLE};

const ACTIVITY: &str = "analysis.gameboy.addSwitchableTargets";

/// Adds the activity to the function analysis workflow, after the bank switch activity.
pub fn register_activity() -> Result<(), ()> {
    let config = activity::Config::action(
        ACTIVITY,
        "Game Boy: Add Switchable Region Targets",
        "Make functions of the targets of calls and jumps from bank 0 and RAM into the \
         switchable ROM region.",
    )
    .eligibility(
        activity::Eligibility::without_setting().predicate(activity::Platform::in_([ARCH_NAME])),
    );
    let activity = Activity::new_with_action(config, add_targets);
    Workflow::cloned("core.function.metaAnalysis")
        .ok_or(())?
        .activity_after(&activity, crate::banking::ACTIVITY)?
        .register()?;
    Ok(())
}

fn add_targets(context: &AnalysisContext) {
    if !in_fixed_memory(context.function().start()) {
        return;
    }
    // SAFETY: the activity runs inside the analysis of this function, which owns its IL.
    let Some(il) = (unsafe { context.lifted_il_function() }) else {
        return;
    };
    let view = context.view();
    for block in &il.basic_blocks() {
        for instruction in block.iter() {
            let target = match instruction.kind() {
                LowLevelILInstructionKind::Call(op) | LowLevelILInstructionKind::TailCall(op) => {
                    op.target()
                }
                LowLevelILInstructionKind::Jump(op) => op.target(),
                _ => continue,
            };
            let LowLevelILExpressionKind::ConstPtr(constant) = target.kind() else {
                continue;
            };
            // Bank N is mapped at N << 16 | 0x4000
            let address = constant.value();
            if SWITCHABLE.contains(&(address & 0xFFFF)) && view.offset_valid(address) {
                view.add_auto_function(address);
            }
        }
    }
}
