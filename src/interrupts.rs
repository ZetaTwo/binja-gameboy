//! An analysis activity that makes functions of the interrupt handlers that code enables.
//!
//! Interrupt vectors are not referenced by code: the hardware calls them, but only for the
//! interrupts enabled in IE. So a vector becomes a function when a function writes IE with the
//! vector's bit set: a constant, or IE with the bit set in it, as `set` on (hl) and a read,
//! `set` and write back do. A write whose value is not known could enable any of them, so it
//! makes functions of all five.

use binaryninja::binary_view::{BinaryViewBase as _, CustomBinaryViewType as _};
use binaryninja::low_level_il::expression::{
    ExpressionHandler as _, LowLevelILExpression, LowLevelILExpressionKind, ValueExpr,
};
use binaryninja::low_level_il::function::{Mutable, NonSSA};
use binaryninja::low_level_il::instruction::{InstructionHandler as _, LowLevelILInstructionKind};
use binaryninja::workflow::{activity, Activity, AnalysisContext, Workflow};

use crate::constants::{Constants, Llil, Registers};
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
        // For each register, the interrupts that writing it to IE would enable
        let mut enables = Registers::default();
        for instruction in block.iter() {
            match instruction.kind() {
                LowLevelILInstructionKind::Store(op)
                    if constants.value(&op.dest_expr()) == Some(IE) =>
                {
                    enabled |= enabled_by(&op.source_expr(), &constants, &enables);
                }
                LowLevelILInstructionKind::SetReg(op) => {
                    let value = enabled_by(&op.source_expr(), &constants, &enables);
                    enables.set(op.dest_reg(), Some(value));
                }
                LowLevelILInstructionKind::Call(_) => enables.clear(),
                _ => {}
            }
            constants.track(&instruction);
        }
    }
    enabled
}

/// The interrupts that writing `value` to IE enables, as IE bits: the bits it may set that IE
/// did not already have. A value read from IE enables none, and so neither does IE with bits
/// cleared, while IE with bits set enables those bits.
fn enabled_by(
    value: &LowLevelILExpression<Mutable, NonSSA, ValueExpr>,
    constants: &Constants,
    enables: &Registers<u64>,
) -> u64 {
    if let Some(value) = constants.value(value) {
        return value & INTERRUPTS;
    }
    match value.kind() {
        LowLevelILExpressionKind::Load(op) if constants.value(&op.source_expr()) == Some(IE) => 0,
        LowLevelILExpressionKind::Reg(op) => {
            enables.get(op.source_reg().id()).unwrap_or(INTERRUPTS)
        }
        LowLevelILExpressionKind::Or(op) => {
            enabled_by(&op.left(), constants, enables) | enabled_by(&op.right(), constants, enables)
        }
        LowLevelILExpressionKind::And(op) => {
            enabled_by(&op.left(), constants, enables) & enabled_by(&op.right(), constants, enables)
        }
        _ => INTERRUPTS,
    }
}
