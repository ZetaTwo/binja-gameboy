//! Lifting of LR35902 instructions to LLIL.

use binaryninja::architecture::{Architecture, FlagCondition};
use binaryninja::low_level_il::expression::ValueExpr;
use binaryninja::low_level_il::lifting::{
    get_default_flag_write_llil, LowLevelILFlagWriteOp, LowLevelILLabel,
    LowLevelILRegisterOrConstant,
};
use binaryninja::low_level_il::{
    LowLevelILMutableExpression, LowLevelILMutableFunction, LowLevelILRegisterKind,
};

use crate::hardware::pointer_size;
use crate::opcodes::Instruction;
use crate::registers::{Flag, FlagWrite, Intrinsic, Register};

type Il = LowLevelILMutableFunction;
type Expr<'a> = LowLevelILMutableExpression<'a, ValueExpr>;

/// A constant pointer to view address `address`, wide enough for any bank.
fn pointer(il: &Il, address: u64) -> Expr<'_> {
    il.const_ptr_sized(pointer_size(address), address)
}

/// An 8-bit operand as encoded in the low three bits of most opcodes.
#[derive(Clone, Copy)]
enum Operand8 {
    Reg(Register),
    HlPtr,
}

fn operand8(index: u8) -> Operand8 {
    match index & 7 {
        0 => Operand8::Reg(Register::B),
        1 => Operand8::Reg(Register::C),
        2 => Operand8::Reg(Register::D),
        3 => Operand8::Reg(Register::E),
        4 => Operand8::Reg(Register::H),
        5 => Operand8::Reg(Register::L),
        6 => Operand8::HlPtr,
        _ => Operand8::Reg(Register::A),
    }
}

fn read8(il: &Il, op: Operand8) -> Expr<'_> {
    match op {
        Operand8::Reg(r) => il.reg(1, r),
        Operand8::HlPtr => il.load(1, il.reg(2, Register::HL)).build(),
    }
}

fn write8<'a>(il: &'a Il, op: Operand8, value: Expr<'a>) {
    match op {
        Operand8::Reg(r) => il.set_reg(1, r, value).append(),
        Operand8::HlPtr => il.store(1, il.reg(2, Register::HL), value).append(),
    }
}

/// The 16-bit register pair encoded in bits 4-5 of LD/INC/DEC/ADD opcodes.
fn reg16(opcode: u8) -> Register {
    [Register::BC, Register::DE, Register::HL, Register::SP][(opcode >> 4 & 3) as usize]
}

/// The condition encoded in bits 3-4 of conditional branches: NZ, Z, NC, C.
fn condition(il: &Il, opcode: u8) -> Expr<'_> {
    match opcode >> 3 & 3 {
        0 => il.flag_cond(FlagCondition::LLFC_NE),
        1 => il.flag_cond(FlagCondition::LLFC_E),
        2 => il.not(0, il.flag(Flag::C)).build(),
        _ => il.flag(Flag::C),
    }
}

fn jump_to(il: &Il, dest: u64) {
    match il.label_for_address(dest) {
        Some(mut label) => il.goto(&mut label).append(),
        None => il.jump(pointer(il, dest)).append(),
    }
}

fn branch_conditional<'a>(il: &'a Il, cond: Expr<'a>, dest: u64, next: u64) {
    let true_label = il.label_for_address(dest);
    if let (Some(mut t), Some(mut f)) = (true_label, il.label_for_address(next)) {
        il.if_expr(cond, &mut t, &mut f).append();
        return;
    }

    let mut new_true = LowLevelILLabel::new();
    let mut new_false = LowLevelILLabel::new();
    il.if_expr(cond, &mut new_true, &mut new_false).append();
    il.mark_label(&mut new_true);
    match true_label {
        Some(mut t) => il.goto(&mut t).append(),
        None => il.jump(pointer(il, dest)).append(),
    }
    il.mark_label(&mut new_false);
}

#[derive(Clone, Copy)]
enum Alu {
    Add,
    Adc,
    Sub,
    Sbc,
    And,
    Xor,
    Or,
    Cp,
}

fn lift_alu<'a>(il: &'a Il, op: Alu, src: Expr<'a>) {
    let a = il.reg(1, Register::A);
    let expr = match op {
        Alu::Add => il.add(1, a, src),
        Alu::Adc => il.adc(1, a, src, il.flag(Flag::C)),
        Alu::Sub | Alu::Cp => il.sub(1, a, src),
        Alu::Sbc => il.sbb(1, a, src, il.flag(Flag::C)),
        Alu::And => il.and(1, a, src),
        Alu::Xor => il.xor(1, a, src),
        Alu::Or => il.or(1, a, src),
    }
    .with_flag_write(FlagWrite::All);

    match op {
        Alu::Cp => expr.append(),
        _ => il.set_reg(1, Register::A, expr).append(),
    }
}

fn alu_op(opcode: u8) -> Alu {
    [
        Alu::Add,
        Alu::Adc,
        Alu::Sub,
        Alu::Sbc,
        Alu::And,
        Alu::Xor,
        Alu::Or,
        Alu::Cp,
    ][(opcode >> 3 & 7) as usize]
}

fn step_hl(il: &Il, increment: bool) {
    let hl = il.reg(2, Register::HL);
    let one = il.const_int(2, 1);
    let value = if increment {
        il.add(2, hl, one)
    } else {
        il.sub(2, hl, one)
    };
    il.set_reg(2, Register::HL, value).append();
}

fn set_flag_const(il: &Il, flag: Flag, value: u64) {
    il.set_flag(flag, il.const_int(1, value)).append();
}

fn intrinsic(il: &Il, intrinsic: Intrinsic) {
    il.intrinsic(Il::NO_OUTPUTS, intrinsic, Il::NO_INPUTS)
        .append();
}

/// Lifts one instruction. Returns `false` if the instruction has no lifting.
pub fn lift_instruction(insn: &Instruction, addr: u64, il: &Il) -> bool {
    let opcode = insn.data[0];
    let next = insn.next_addr(addr);

    match opcode {
        0x00 => il.nop().append(),
        0xCB => lift_cb(insn.data[1], il),

        // 16-bit loads and arithmetic
        0x01 | 0x11 | 0x21 | 0x31 => il
            .set_reg(2, reg16(opcode), il.const_int(2, insn.imm16()))
            .append(),
        0x03 | 0x13 | 0x23 | 0x33 => {
            let r = reg16(opcode);
            il.set_reg(2, r, il.add(2, il.reg(2, r), il.const_int(2, 1)))
                .append();
        }
        0x0B | 0x1B | 0x2B | 0x3B => {
            let r = reg16(opcode);
            il.set_reg(2, r, il.sub(2, il.reg(2, r), il.const_int(2, 1)))
                .append();
        }
        0x09 | 0x19 | 0x29 | 0x39 => {
            let sum = il
                .add(2, il.reg(2, Register::HL), il.reg(2, reg16(opcode)))
                .with_flag_write(FlagWrite::Nhc);
            il.set_reg(2, Register::HL, sum).append();
        }
        0x08 => il
            .store(2, il.const_ptr(insn.imm16()), il.reg(2, Register::SP))
            .append(),
        // ADD SP, r8 and LD HL, SP+r8. H and C come from adding the unsigned offset byte to the
        // low byte of SP, so the default flags of a 16-bit add do not apply.
        0xE8 | 0xF8 => {
            let byte = insn.imm8();
            let carry_from_low_bits = |bits: u64| {
                let mask = (1 << bits) - 1;
                let sum = il.add(
                    2,
                    il.and(2, il.reg(2, Register::SP), il.const_int(2, mask)),
                    il.const_int(2, byte & mask),
                );
                il.test_bit(2, sum, il.const_int(2, bits))
            };
            il.set_flag(Flag::H, carry_from_low_bits(4)).append();
            il.set_flag(Flag::C, carry_from_low_bits(8)).append();
            set_flag_const(il, Flag::Z, 0);
            set_flag_const(il, Flag::N, 0);

            let offset = il.sx(2, il.const_int(1, insn.rel8().cast_unsigned()));
            let sum = il.add(2, il.reg(2, Register::SP), offset);
            let dest = if opcode == 0xE8 {
                Register::SP
            } else {
                Register::HL
            };
            il.set_reg(2, dest, sum).append();
        }
        0xF9 => il
            .set_reg(2, Register::SP, il.reg(2, Register::HL))
            .append(),

        // Loads through register pairs
        0x02 | 0x12 => il
            .store(1, il.reg(2, reg16(opcode)), il.reg(1, Register::A))
            .append(),
        0x0A | 0x1A => il
            .set_reg(1, Register::A, il.load(1, il.reg(2, reg16(opcode))))
            .append(),
        0x22 | 0x32 => {
            write8(il, Operand8::HlPtr, il.reg(1, Register::A));
            step_hl(il, opcode == 0x22);
        }
        0x2A | 0x3A => {
            write8(il, Operand8::Reg(Register::A), read8(il, Operand8::HlPtr));
            step_hl(il, opcode == 0x2A);
        }

        // 8-bit increment, decrement and immediate loads
        _ if opcode & 0xC7 == 0x04 || opcode & 0xC7 == 0x05 => {
            let op = operand8(opcode >> 3);
            let one = il.const_int(1, 1);
            let value = if opcode & 1 == 0 {
                il.add(1, read8(il, op), one)
            } else {
                il.sub(1, read8(il, op), one)
            };
            write8(il, op, value.with_flag_write(FlagWrite::Znh).build());
        }
        _ if opcode & 0xC7 == 0x06 => {
            write8(il, operand8(opcode >> 3), il.const_int(1, insn.imm8()));
        }

        // Rotates of A; unlike the CB-prefixed variants these always clear Z
        0x07 | 0x0F | 0x17 | 0x1F => {
            let a = il.reg(1, Register::A);
            let one = il.const_int(1, 1);
            let value = match opcode {
                0x07 => il.rol(1, a, one).with_flag_write(FlagWrite::Nhc),
                0x0F => il.ror(1, a, one).with_flag_write(FlagWrite::Nhc),
                0x17 => il
                    .rlc(1, a, one, il.flag(Flag::C))
                    .with_flag_write(FlagWrite::Nhc),
                _ => il
                    .rrc(1, a, one, il.flag(Flag::C))
                    .with_flag_write(FlagWrite::Nhc),
            };
            il.set_reg(1, Register::A, value).append();
            set_flag_const(il, Flag::Z, 0);
        }

        0x10 => intrinsic(il, Intrinsic::Stop),
        0x76 => intrinsic(il, Intrinsic::Halt),
        0xF3 => intrinsic(il, Intrinsic::Di),
        0xFB => intrinsic(il, Intrinsic::Ei),

        0x27 => lift_daa(il),
        0x2F => {
            il.set_reg(
                1,
                Register::A,
                il.xor(1, il.reg(1, Register::A), il.const_int(1, 0xFF)),
            )
            .append();
            set_flag_const(il, Flag::N, 1);
            set_flag_const(il, Flag::H, 1);
        }
        0x37 => {
            set_flag_const(il, Flag::C, 1);
            set_flag_const(il, Flag::N, 0);
            set_flag_const(il, Flag::H, 0);
        }
        0x3F => {
            il.set_flag(Flag::C, il.xor(1, il.flag(Flag::C), il.const_int(1, 1)))
                .append();
            set_flag_const(il, Flag::N, 0);
            set_flag_const(il, Flag::H, 0);
        }

        // LD r, r'
        0x40..=0x7F => {
            write8(il, operand8(opcode >> 3), read8(il, operand8(opcode)));
        }

        // ALU A, r and ALU A, d8
        0x80..=0xBF => lift_alu(il, alu_op(opcode), read8(il, operand8(opcode))),
        _ if opcode & 0xC7 == 0xC6 => {
            lift_alu(il, alu_op(opcode), il.const_int(1, insn.imm8()));
        }

        // Control flow
        0x18 => jump_to(il, insn.relative_target(addr)),
        0x20 | 0x28 | 0x30 | 0x38 => {
            let dest = insn.relative_target(addr);
            branch_conditional(il, condition(il, opcode), dest, next);
        }
        0xC3 => jump_to(il, insn.address16(addr)),
        0xC2 | 0xCA | 0xD2 | 0xDA => {
            branch_conditional(il, condition(il, opcode), insn.address16(addr), next);
        }
        // JP (HL) jumps to the address in HL; the parentheses are Z80 notation, not a load
        0xE9 => il.jump(il.reg(2, Register::HL)).append(),
        0xCD => il.call(pointer(il, insn.address16(addr))).append(),
        0xC4 | 0xCC | 0xD4 | 0xDC => {
            let mut taken = LowLevelILLabel::new();
            let mut not_taken = LowLevelILLabel::new();
            il.if_expr(condition(il, opcode), &mut taken, &mut not_taken)
                .append();
            il.mark_label(&mut taken);
            il.call(pointer(il, insn.address16(addr))).append();
            il.mark_label(&mut not_taken);
        }
        0xC7 | 0xCF | 0xD7 | 0xDF | 0xE7 | 0xEF | 0xF7 | 0xFF => {
            il.call(il.const_ptr(u64::from(opcode & 0x38))).append();
        }
        0xC9 => il.ret(il.pop(2)).append(),
        // RETI enables interrupts without EI's one-instruction delay
        0xD9 => {
            intrinsic(il, Intrinsic::Ei);
            il.ret(il.pop(2)).append();
        }
        0xC0 | 0xC8 | 0xD0 | 0xD8 => {
            let mut taken = LowLevelILLabel::new();
            let mut not_taken = LowLevelILLabel::new();
            il.if_expr(condition(il, opcode), &mut taken, &mut not_taken)
                .append();
            il.mark_label(&mut taken);
            il.ret(il.pop(2)).append();
            il.mark_label(&mut not_taken);
        }

        // Stack
        0xC5 | 0xD5 | 0xE5 => il.push(2, il.reg(2, reg16(opcode - 0xC0))).append(),
        0xC1 | 0xD1 | 0xE1 => il.set_reg(2, reg16(opcode - 0xC0), il.pop(2)).append(),
        0xF5 => lift_push_af(il),
        0xF1 => lift_pop_af(il),

        // High memory and absolute loads
        0xE0 => il
            .store(1, il.const_ptr(insn.high_addr()), il.reg(1, Register::A))
            .append(),
        0xF0 => il
            .set_reg(1, Register::A, il.load(1, il.const_ptr(insn.high_addr())))
            .append(),
        0xE2 => il
            .store(1, high_c_pointer(il), il.reg(1, Register::A))
            .append(),
        0xF2 => il
            .set_reg(1, Register::A, il.load(1, high_c_pointer(il)))
            .append(),
        // Stores are not resolved to a bank: writes to ROM addresses go to the bank controller
        0xEA => il
            .store(1, il.const_ptr(insn.imm16()), il.reg(1, Register::A))
            .append(),
        0xFA => il
            .set_reg(
                1,
                Register::A,
                il.load(1, pointer(il, insn.address16(addr))),
            )
            .append(),

        _ => return false,
    }
    true
}

/// Lifts the body of `if cond { ... }`, emitted by `body`.
fn when<'a>(il: &'a Il, cond: Expr<'a>, body: impl FnOnce()) {
    let mut taken = LowLevelILLabel::new();
    let mut not_taken = LowLevelILLabel::new();
    il.if_expr(cond, &mut taken, &mut not_taken).append();
    il.mark_label(&mut taken);
    body();
    il.mark_label(&mut not_taken);
}

/// DAA, as gbz80(7) describes it: after an addition (N clear), add 0x06 if H is set or the
/// low nybble of A is above 9, and add 0x60 and set C if C is set or A is above 0x99. After a
/// subtraction, subtract 0x06 if H is set and 0x60 if C is set.
fn lift_daa(il: &Il) {
    let adjustment = LowLevelILRegisterKind::<Register>::from_temp(0);
    let a = || il.reg(1, Register::A);
    let adjust_by = |value| {
        let sum = il.or(1, il.reg(1, adjustment), il.const_int(1, value));
        il.set_reg(1, adjustment, sum).append();
    };
    il.set_reg(1, adjustment, il.const_int(1, 0)).append();

    let mut after_subtraction = LowLevelILLabel::new();
    let mut after_addition = LowLevelILLabel::new();
    let mut done = LowLevelILLabel::new();
    il.if_expr(
        il.flag(Flag::N),
        &mut after_subtraction,
        &mut after_addition,
    )
    .append();

    il.mark_label(&mut after_addition);
    let low_nybble = il.and(1, a(), il.const_int(1, 0x0F));
    let low_overflow = il.cmp_ugt(1, low_nybble, il.const_int(1, 9));
    when(il, il.or(0, il.flag(Flag::H), low_overflow).build(), || {
        adjust_by(0x06);
    });
    let high_overflow = il.cmp_ugt(1, a(), il.const_int(1, 0x99));
    when(
        il,
        il.or(0, il.flag(Flag::C), high_overflow).build(),
        || {
            adjust_by(0x60);
            set_flag_const(il, Flag::C, 1);
        },
    );
    il.set_reg(1, Register::A, il.add(1, a(), il.reg(1, adjustment)))
        .append();
    il.goto(&mut done).append();

    il.mark_label(&mut after_subtraction);
    when(il, il.flag(Flag::H), || adjust_by(0x06));
    when(il, il.flag(Flag::C), || adjust_by(0x60));
    il.set_reg(1, Register::A, il.sub(1, a(), il.reg(1, adjustment)))
        .append();

    il.mark_label(&mut done);
    il.set_flag(Flag::Z, il.cmp_e(1, a(), il.const_int(1, 0)))
        .append();
    set_flag_const(il, Flag::H, 0);
}

/// `0xFF00 + C`
fn high_c_pointer(il: &Il) -> Expr<'_> {
    il.add(2, il.const_ptr(0xFF00), il.zx(2, il.reg(1, Register::C)))
        .build()
}

fn lift_push_af(il: &Il) {
    il.push(1, il.reg(1, Register::A)).append();
    let bit = |flag, shift| il.lsl(1, il.flag(flag), il.const_int(1, shift));
    let flags = il.or(
        1,
        il.or(1, bit(Flag::Z, 7), bit(Flag::N, 6)),
        il.or(1, bit(Flag::H, 5), bit(Flag::C, 4)),
    );
    il.push(1, flags).append();
}

fn lift_pop_af(il: &Il) {
    let temp = LowLevelILRegisterKind::<Register>::from_temp(0);
    il.set_reg(1, temp, il.pop(1)).append();
    for (flag, bit) in [(Flag::Z, 7), (Flag::N, 6), (Flag::H, 5), (Flag::C, 4)] {
        il.set_flag(flag, il.test_bit(1, il.reg(1, temp), il.const_int(1, bit)))
            .append();
    }
    il.set_reg(1, Register::A, il.pop(1)).append();
}

fn lift_cb(opcode: u8, il: &Il) {
    let op = operand8(opcode);
    let bit = opcode >> 3 & 7;
    let one = il.const_int(1, 1);

    let value = match opcode >> 6 {
        0 => {
            // Rotates and shifts. RL/RR rotate through carry.
            let src = read8(il, op);
            match bit {
                0 => il.rol(1, src, one).with_flag_write(FlagWrite::All),
                1 => il.ror(1, src, one).with_flag_write(FlagWrite::All),
                2 => il
                    .rlc(1, src, one, il.flag(Flag::C))
                    .with_flag_write(FlagWrite::All),
                3 => il
                    .rrc(1, src, one, il.flag(Flag::C))
                    .with_flag_write(FlagWrite::All),
                4 => il.lsl(1, src, one).with_flag_write(FlagWrite::All),
                5 => il.asr(1, src, one).with_flag_write(FlagWrite::All),
                // SWAP exchanges nybbles, which is a rotate by 4
                6 => il
                    .ror(1, src, il.const_int(1, 4))
                    .with_flag_write(FlagWrite::Znh),
                _ => il.lsr(1, src, one).with_flag_write(FlagWrite::All),
            }
        }
        1 => {
            let set = il.test_bit(1, read8(il, op), il.const_int(1, u64::from(bit)));
            // Z is set when the tested bit is zero
            il.set_flag(Flag::Z, il.not(0, set)).append();
            set_flag_const(il, Flag::N, 0);
            set_flag_const(il, Flag::H, 1);
            return;
        }
        2 => il.and(1, read8(il, op), il.const_int(1, u64::from(!(1u8 << bit)))),
        _ => il.or(1, read8(il, op), il.const_int(1, 1 << bit)),
    };
    write8(il, op, value.build());
    if opcode & 0xF8 == 0x30 {
        // SWAP clears C
        set_flag_const(il, Flag::C, 0);
    }
}

fn operand_expr<'a>(
    il: &'a Il,
    size: usize,
    operand: &LowLevelILRegisterOrConstant<Register>,
) -> Expr<'a> {
    match *operand {
        LowLevelILRegisterOrConstant::Register(_, reg) => il.reg(size, reg),
        LowLevelILRegisterOrConstant::Constant(_, value) => il.const_int(size, value),
    }
}

/// The value of half-carry: the carry out of bit 3 for 8-bit operations, and out of bit 11 for
/// 16-bit ones (`ADD HL, rr`), computed by applying `op` to the low bits of the operands.
fn half_carry<'a, F>(
    il: &'a Il,
    size: usize,
    left: &LowLevelILRegisterOrConstant<Register>,
    right: &LowLevelILRegisterOrConstant<Register>,
    op: F,
) -> Expr<'a>
where
    F: FnOnce(Expr<'a>, Expr<'a>) -> Expr<'a>,
{
    let bit = if size == 1 { 4 } else { 12 };
    let low_bits = |operand| {
        il.and(
            size,
            il.const_int(size, (1 << bit) - 1),
            operand_expr(il, size, operand),
        )
        .build()
    };
    let result = op(low_bits(left), low_bits(right));
    il.test_bit(size, result, il.const_int(size, bit)).build()
}

/// Flag values the default flag lifting does not model for this architecture.
#[expect(clippy::match_same_arms, reason = "the arms are grouped by flag")]
pub fn lift_flag_write<'a, A>(
    arch: &A,
    flag: Flag,
    flag_write: FlagWrite,
    op: LowLevelILFlagWriteOp<Register>,
    il: &'a Il,
) -> Expr<'a>
where
    A: Architecture<Register = Register, Flag = Flag, FlagWrite = FlagWrite>,
{
    use binaryninja::architecture::{Flag as _, FlagWrite as _};
    use LowLevelILFlagWriteOp as Op;

    let constant = |value| Some(il.const_int(1, value));
    let custom = match (flag, &op) {
        (Flag::Z, Op::And(size, l, r)) => Some(
            il.cmp_e(
                *size,
                il.and(
                    *size,
                    operand_expr(il, *size, l),
                    operand_expr(il, *size, r),
                ),
                il.const_int(1, 0),
            )
            .build(),
        ),
        (Flag::Z, Op::Xor(size, l, r)) => Some(
            il.cmp_e(
                *size,
                il.xor(
                    *size,
                    operand_expr(il, *size, l),
                    operand_expr(il, *size, r),
                ),
                il.const_int(1, 0),
            )
            .build(),
        ),
        (Flag::Z, Op::Or(size, l, r)) => Some(
            il.cmp_e(
                *size,
                il.or(
                    *size,
                    operand_expr(il, *size, l),
                    operand_expr(il, *size, r),
                ),
                il.const_int(1, 0),
            )
            .build(),
        ),

        (Flag::N, Op::Sub(..) | Op::Sbb(..)) => constant(1),
        (
            Flag::N,
            Op::And(..)
            | Op::Xor(..)
            | Op::Or(..)
            | Op::Add(..)
            | Op::Adc(..)
            | Op::Rol(..)
            | Op::Ror(..)
            | Op::Rlc(..)
            | Op::Rrc(..)
            | Op::Lsl(..)
            | Op::Lsr(..)
            | Op::Asr(..),
        ) => constant(0),

        (Flag::H, Op::And(..)) => constant(1),
        (
            Flag::H,
            Op::Xor(..)
            | Op::Or(..)
            | Op::Rol(..)
            | Op::Ror(..)
            | Op::Rlc(..)
            | Op::Rrc(..)
            | Op::Lsl(..)
            | Op::Lsr(..)
            | Op::Asr(..),
        ) => constant(0),
        (Flag::H, Op::Add(size, l, r)) => Some(half_carry(il, *size, l, r, |a, b| {
            il.add(*size, a, b).build()
        })),
        (Flag::H, Op::Sub(size, l, r)) => Some(half_carry(il, *size, l, r, |a, b| {
            il.sub(*size, a, b).build()
        })),
        (Flag::H, Op::Adc(size, l, r, _)) => Some(half_carry(il, *size, l, r, |a, b| {
            il.adc(*size, a, b, il.flag(Flag::C)).build()
        })),
        (Flag::H, Op::Sbb(size, l, r, _)) => Some(half_carry(il, *size, l, r, |a, b| {
            il.sbb(*size, a, b, il.flag(Flag::C)).build()
        })),

        (Flag::C, Op::And(..) | Op::Xor(..) | Op::Or(..)) => constant(0),
        (Flag::C, Op::Sbb(size, l, r, _)) => {
            // Subtract at twice the width: a borrow sets the bit above the operands
            let wide = *size * 2;
            let difference = il.sbb(
                wide,
                il.zx(wide, operand_expr(il, *size, l)),
                il.zx(wide, operand_expr(il, *size, r)),
                il.flag(Flag::C),
            );
            Some(
                il.test_bit(wide, difference, il.const_int(1, (*size * 8) as u64))
                    .build(),
            )
        }
        (Flag::C, Op::Rol(size, l, _) | Op::Rlc(size, l, ..)) => Some(
            il.test_bit(1, operand_expr(il, *size, l), il.const_int(1, 7))
                .build(),
        ),
        (Flag::C, Op::Ror(size, l, _) | Op::Rrc(size, l, ..) | Op::Asr(size, l, _)) => Some(
            il.test_bit(1, operand_expr(il, *size, l), il.const_int(1, 0))
                .build(),
        ),
        _ => None,
    };

    custom
        .unwrap_or_else(|| get_default_flag_write_llil(arch, flag.role(flag_write.class()), op, il))
}
