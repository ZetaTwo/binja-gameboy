//! Constant tracking within a basic block, for the analysis activities.

use std::collections::HashMap;

use binaryninja::architecture::{CoreRegister, RegisterId, RegisterInfo as _};
use binaryninja::low_level_il::expression::{
    ExpressionHandler as _, LowLevelILExpression, LowLevelILExpressionKind, ValueExpr,
};
use binaryninja::low_level_il::function::{LowLevelILFunction, Mutable, NonSSA};
use binaryninja::low_level_il::instruction::{
    InstructionHandler as _, LowLevelILInstruction, LowLevelILInstructionKind,
};
use binaryninja::low_level_il::LowLevelILRegisterKind;

use crate::registers::Register;

/// The lifted IL that the activities read and rewrite.
pub type Llil = LowLevelILFunction<Mutable, NonSSA>;
pub type Instruction<'a> = LowLevelILInstruction<'a, Mutable, NonSSA>;

/// Registers known to hold constants, within a basic block.
#[derive(Default)]
pub struct Constants(HashMap<RegisterId, u64>);

impl Constants {
    /// The value of `expr`, if it is a constant or a register known to hold one.
    pub fn value(&self, expr: &LowLevelILExpression<Mutable, NonSSA, ValueExpr>) -> Option<u64> {
        match expr.kind() {
            LowLevelILExpressionKind::Const(op) | LowLevelILExpressionKind::ConstPtr(op) => {
                Some(op.value())
            }
            LowLevelILExpressionKind::Reg(op) => self.0.get(&op.source_reg().id()).copied(),
            _ => None,
        }
    }

    fn set(&mut self, register: LowLevelILRegisterKind<CoreRegister>, value: Option<u64>) {
        // Writing a register changes its whole register pair
        let storage = |id| Register::try_from(id).map(|r| r.parent().unwrap_or(r));
        match register {
            LowLevelILRegisterKind::Arch(_) => {
                let written = storage(register.id());
                self.0
                    .retain(|&id, _| storage(id).is_err() || storage(id) != written);
            }
            LowLevelILRegisterKind::Temp(_) => {
                self.0.remove(&register.id());
            }
        }
        if let Some(value) = value {
            self.0.insert(register.id(), value);
        }
    }

    /// Applies the effect of `instruction` on the registers.
    pub fn track(&mut self, instruction: &Instruction) {
        match instruction.kind() {
            LowLevelILInstructionKind::SetReg(op) => {
                let value = self.value(&op.source_expr());
                self.set(op.dest_reg(), value);
            }
            // The callee may change any register
            LowLevelILInstructionKind::Call(_) => self.0.clear(),
            _ => {}
        }
    }
}
