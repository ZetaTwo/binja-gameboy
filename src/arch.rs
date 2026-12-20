//! The LR35902 (Game Boy CPU) architecture.

use binaryninja::architecture::{
    Architecture, BranchKind, CoreArchitecture, CustomArchitectureHandle, FlagCondition, FlagId,
    FlagWriteId, InstructionInfo, IntrinsicId, RegisterId, UnusedRegisterStack,
};
use binaryninja::disassembly::InstructionTextToken;
use binaryninja::low_level_il::expression::ValueExpr;
use binaryninja::low_level_il::lifting::LowLevelILFlagWriteOp;
use binaryninja::low_level_il::{LowLevelILMutableExpression, LowLevelILMutableFunction};
use binaryninja::Endianness;

use crate::disasm::instruction_tokens;
use crate::hardware::{in_fixed_memory, SWITCHABLE};
use crate::lift::{lift_flag_write, lift_instruction};
use crate::opcodes::{decode, Instruction};
use crate::registers::{
    flags_required_for_condition, Flag, FlagClass, FlagGroup, FlagWrite, Intrinsic, Register,
};

pub const ARCH_NAME: &str = "LR35902";

pub struct Lr35902 {
    handle: CoreArchitecture,
    custom_handle: CustomArchitectureHandle<Lr35902>,
}

impl Lr35902 {
    pub fn new(handle: CoreArchitecture, custom_handle: CustomArchitectureHandle<Lr35902>) -> Self {
        Self {
            handle,
            custom_handle,
        }
    }
}

impl AsRef<CoreArchitecture> for Lr35902 {
    fn as_ref(&self) -> &CoreArchitecture {
        &self.handle
    }
}

/// Adds the two outgoing edges of a conditional branch.
/// Whether `insn` at `addr` refers to the switchable region from bank 0 or RAM, where it means
/// whichever bank is selected at run time.
fn into_selected_bank(insn: &Instruction, addr: u64) -> bool {
    in_fixed_memory(addr) && SWITCHABLE.contains(&insn.imm16())
}

fn add_conditional_branch(info: &mut InstructionInfo, when_true: u64, when_false: u64) {
    info.add_branch(BranchKind::True(when_true));
    info.add_branch(BranchKind::False(when_false));
}

impl Architecture for Lr35902 {
    type Handle = CustomArchitectureHandle<Self>;
    type RegisterInfo = Register;
    type Register = Register;
    type RegisterStackInfo = UnusedRegisterStack<Register>;
    type RegisterStack = UnusedRegisterStack<Register>;
    type Flag = Flag;
    type FlagWrite = FlagWrite;
    type FlagClass = FlagClass;
    type FlagGroup = FlagGroup;
    type Intrinsic = Intrinsic;

    fn endianness(&self) -> Endianness {
        Endianness::LittleEndian
    }

    fn address_size(&self) -> usize {
        2
    }

    fn default_integer_size(&self) -> usize {
        1
    }

    fn instruction_alignment(&self) -> usize {
        1
    }

    fn max_instr_len(&self) -> usize {
        3
    }

    fn associated_arch_by_addr(&self, _addr: &mut u64) -> CoreArchitecture {
        self.handle
    }

    fn instruction_info(&self, data: &[u8], addr: u64) -> Option<InstructionInfo> {
        let insn = decode(data)?;
        let mut info = InstructionInfo::new(insn.len(), 0);
        let next = insn.next_addr(addr);

        match data[0] {
            0x18 => info.add_branch(BranchKind::Unconditional(insn.relative_target(addr))),
            0x20 | 0x28 | 0x30 | 0x38 => {
                add_conditional_branch(&mut info, insn.relative_target(addr), next);
            }
            // From bank 0 or RAM the bank behind the switchable region is not known here; the
            // bank switch activity resolves these, and creates the functions that they reach
            0xC3 if into_selected_bank(&insn, addr) => info.add_branch(BranchKind::Indirect),
            0xC3 => info.add_branch(BranchKind::Unconditional(insn.address16(addr))),
            0xC2 | 0xCA | 0xD2 | 0xDA if into_selected_bank(&insn, addr) => {
                info.add_branch(BranchKind::False(next));
            }
            0xC2 | 0xCA | 0xD2 | 0xDA => {
                add_conditional_branch(&mut info, insn.address16(addr), next);
            }
            0xE9 => info.add_branch(BranchKind::Indirect),
            0xC9 | 0xD9 => info.add_branch(BranchKind::FunctionReturn),
            // A conditional return falls through when the condition does not hold
            0xC0 | 0xC8 | 0xD0 | 0xD8 => {
                info.add_branch(BranchKind::FunctionReturn);
                info.add_branch(BranchKind::False(next));
            }
            // RST calls its vector in bank 0, which makes the vectors in use functions
            0xC7 | 0xCF | 0xD7 | 0xDF | 0xE7 | 0xEF | 0xF7 | 0xFF => {
                info.add_branch(BranchKind::Call(u64::from(data[0] & 0x38)));
            }
            0xCD | 0xC4 | 0xCC | 0xD4 | 0xDC if into_selected_bank(&insn, addr) => {}
            0xCD | 0xC4 | 0xCC | 0xD4 | 0xDC => {
                info.add_branch(BranchKind::Call(insn.address16(addr)));
            }
            _ => {}
        }

        Some(info)
    }

    fn instruction_text(
        &self,
        data: &[u8],
        addr: u64,
    ) -> Option<(usize, Vec<InstructionTextToken>)> {
        let insn = decode(data)?;
        Some((insn.len(), instruction_tokens(&insn, addr)))
    }

    fn instruction_llil(
        &self,
        data: &[u8],
        addr: u64,
        il: &LowLevelILMutableFunction,
    ) -> Option<(usize, bool)> {
        let insn = decode(data)?;
        lift_instruction(&insn, addr, il).then_some((insn.len(), true))
    }

    fn flag_write_llil<'a>(
        &self,
        flag: Flag,
        flag_write_type: FlagWrite,
        op: LowLevelILFlagWriteOp<Register>,
        il: &'a LowLevelILMutableFunction,
    ) -> Option<LowLevelILMutableExpression<'a, ValueExpr>> {
        Some(lift_flag_write(self, flag, flag_write_type, op, il))
    }

    fn flags_required_for_flag_condition(
        &self,
        condition: FlagCondition,
        _class: Option<FlagClass>,
    ) -> Vec<Flag> {
        flags_required_for_condition(condition)
    }

    fn registers_all(&self) -> Vec<Register> {
        Register::ALL.to_vec()
    }

    fn register_from_id(&self, id: RegisterId) -> Option<Register> {
        id.try_into().ok()
    }

    fn registers_full_width(&self) -> Vec<Register> {
        Register::FULL_WIDTH.to_vec()
    }

    fn stack_pointer_reg(&self) -> Option<Register> {
        Some(Register::SP)
    }

    fn flags(&self) -> Vec<Flag> {
        Flag::ALL.to_vec()
    }

    fn flag_from_id(&self, id: FlagId) -> Option<Flag> {
        id.try_into().ok()
    }

    fn flag_write_types(&self) -> Vec<FlagWrite> {
        FlagWrite::ALL.to_vec()
    }

    fn flag_write_from_id(&self, id: FlagWriteId) -> Option<FlagWrite> {
        id.try_into().ok()
    }

    fn intrinsics(&self) -> Vec<Intrinsic> {
        Intrinsic::ALL.to_vec()
    }

    fn intrinsic_from_id(&self, id: IntrinsicId) -> Option<Intrinsic> {
        id.try_into().ok()
    }

    fn handle(&self) -> Self::Handle {
        self.custom_handle
    }
}
