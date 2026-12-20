//! An analysis activity that makes functions of the interrupt handlers that code enables.
//!
//! Interrupt vectors are not referenced by code: the hardware calls them, but only for the
//! interrupts enabled in IE. So a vector becomes a function when a function writes IE with the
//! vector's bit set. A write whose value is not known could enable any of them, so it makes
//! functions of all five.

use binaryninja::binary_view::{BinaryViewBase as _, CustomBinaryViewType as _};
use binaryninja::low_level_il::instruction::{InstructionHandler as _, LowLevelILInstructionKind};
use binaryninja::workflow::{activity, Activity, AnalysisContext, Workflow};

use crate::constants::{Constants, Llil};
use crate::hardware::{interrupt_vector, IE, INTERRUPTS};
use crate::view::GameboyRomViewType;

const ACTIVITY: &str = "analysis.gameboy.findInterruptHandlers";

/// Adds the activity to the function analysis workflow.
pub fn register_activity() -> Result<(), ()> {
    let config = activity::Config::action(
        ACTIVITY,
        "Game Boy: Find Interrupt Handlers",
        "Make functions of the interrupt vectors that a write to IE enables.",
    )
    .eligibility(
        activity::Eligibility::auto()
            .predicate(activity::ViewType::in_([GameboyRomViewType::NAME])),
    );
    let activity = Activity::new_with_action(config, find_interrupt_handlers);
    Workflow::cloned("core.function.metaAnalysis")
        .ok_or(())?
        .activity_after(&activity, "core.function.generateLiftedIL")?
        .register()?;
    Ok(())
}

fn find_interrupt_handlers(context: &AnalysisContext) {
    // SAFETY: the activity runs inside the analysis of this function, which owns its IL; it
    // only reads it.
    let Some(il) = (unsafe { context.lifted_il_function() }) else {
        return;
    };
    let enabled = enabled_interrupts(&il);
    let view = context.view();
    for bit in 0..INTERRUPTS.count_ones() {
        if enabled & 1 << bit != 0 {
            let vector = interrupt_vector(bit);
            if view.offset_valid(vector) {
                view.add_auto_function(vector);
            }
        }
    }
}

/// The interrupts that writes to IE in `il` enable, as IE bits.
fn enabled_interrupts(il: &Llil) -> u64 {
    let mut enabled = 0;
    for block in &il.basic_blocks() {
        let mut constants = Constants::default();
        for instruction in block.iter() {
            if let LowLevelILInstructionKind::Store(op) = instruction.kind() {
                if constants.value(&op.dest_expr()) == Some(IE) {
                    enabled |=
                        constants.value(&op.source_expr()).unwrap_or(INTERRUPTS) & INTERRUPTS;
                }
            }
            constants.track(&instruction);
        }
    }
    enabled
}
