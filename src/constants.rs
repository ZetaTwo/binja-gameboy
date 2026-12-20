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

/// Values known for registers.
#[derive(Clone, PartialEq)]
pub struct Registers<T>(HashMap<RegisterId, T>);

impl<T> FromIterator<(RegisterId, T)> for Registers<T> {
    fn from_iter<I: IntoIterator<Item = (RegisterId, T)>>(iter: I) -> Self {
        Self(iter.into_iter().collect())
    }
}

impl<T> Default for Registers<T> {
    fn default() -> Self {
        Self(HashMap::new())
    }
}

impl<T: Copy> Registers<T> {
    /// The value known for `register`.
    pub fn get(&self, register: RegisterId) -> Option<T> {
        self.0.get(&register).copied()
    }

    /// Records the value of `register` after it is written, and forgets the registers whose
    /// storage the write changes: the pair a half belongs to, or the halves of a pair. The
    /// other half of a pair keeps its value.
    pub fn set(&mut self, register: LowLevelILRegisterKind<CoreRegister>, value: Option<T>) {
        match register {
            LowLevelILRegisterKind::Arch(_) => {
                if let Ok(written) = Register::try_from(register.id()) {
                    let overlaps = |other: Register| {
                        other == written
                            || written.parent() == Some(other)
                            || other.parent() == Some(written)
                    };
                    self.0.retain(|&id, _| {
                        Register::try_from(id).map_or(true, |other| !overlaps(other))
                    });
                }
            }
            LowLevelILRegisterKind::Temp(_) => {
                self.0.remove(&register.id());
            }
        }
        if let Some(value) = value {
            self.0.insert(register.id(), value);
        }
    }

    /// Forgets every register.
    pub fn clear(&mut self) {
        self.0.clear();
    }

    /// Forgets the registers whose value is not the same in `other`, as where two paths meet.
    pub fn keep_equal(&mut self, other: &Self)
    where
        T: PartialEq,
    {
        self.0.retain(|id, value| other.0.get(id) == Some(value));
    }
}

/// Registers known to hold constants, within a basic block.
#[derive(Default)]
pub struct Constants(Registers<u64>);

impl Constants {
    /// The value of `expr`, if it is a constant, a register known to hold one, or a register
    /// combined with itself to 0, as `xor a` and `sub a` do.
    pub fn value(&self, expr: &LowLevelILExpression<Mutable, NonSSA, ValueExpr>) -> Option<u64> {
        match expr.kind() {
            LowLevelILExpressionKind::Const(op) | LowLevelILExpressionKind::ConstPtr(op) => {
                Some(op.value())
            }
            LowLevelILExpressionKind::Reg(op) => self.0.get(op.source_reg().id()),
            LowLevelILExpressionKind::Xor(op) | LowLevelILExpressionKind::Sub(op) => {
                match (op.left().kind(), op.right().kind()) {
                    (LowLevelILExpressionKind::Reg(left), LowLevelILExpressionKind::Reg(right))
                        if left.source_reg() == right.source_reg() =>
                    {
                        Some(0)
                    }
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// The constant known to be in `register`.
    pub fn register(&self, register: Register) -> Option<u64> {
        use binaryninja::architecture::Register as _;
        self.0.get(register.id())
    }

    /// Applies the effect of `instruction` on the registers.
    pub fn track(&mut self, instruction: &Instruction) {
        match instruction.kind() {
            LowLevelILInstructionKind::SetReg(op) => {
                let value = self.value(&op.source_expr());
                self.0.set(op.dest_reg(), value);
            }
            // The callee may change any register
            LowLevelILInstructionKind::Call(_) => self.0.clear(),
            _ => {}
        }
    }
}
