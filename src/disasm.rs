//! Disassembly text for decoded instructions.

use binaryninja::disassembly::{InstructionTextToken, InstructionTextTokenKind as Kind};

use crate::hardware::io_register_name;
use crate::opcodes::{Atom, Instruction};

/// Mnemonics are padded to this width before the first operand.
const MNEMONIC_WIDTH: usize = 8;

pub fn instruction_tokens(insn: &Instruction, addr: u64) -> Vec<InstructionTextToken> {
    let mnemonic = &insn.info.mnemonic;
    let mut tokens = vec![InstructionTextToken::new(mnemonic, Kind::Instruction)];
    for (i, operand) in insn.info.operands.iter().enumerate() {
        tokens.push(if i == 0 {
            InstructionTextToken::new(
                " ".repeat(MNEMONIC_WIDTH.saturating_sub(mnemonic.len())),
                Kind::Indentation,
            )
        } else {
            InstructionTextToken::new(", ", Kind::OperandSeparator)
        });
        tokens.extend(operand.iter().map(|atom| atom_token(insn, *atom, addr)));
    }
    tokens
}

fn signed_hex(value: i64) -> String {
    if value < 0 {
        format!("-{:#04x}", -value)
    } else {
        format!("{value:#04x}")
    }
}

fn possible_address(text: String, value: u64) -> InstructionTextToken {
    InstructionTextToken::new(
        text,
        Kind::PossibleAddress {
            value,
            size: None,
            operand: None,
        },
    )
}

fn atom_token(insn: &Instruction, atom: Atom, addr: u64) -> InstructionTextToken {
    match atom {
        Atom::MemStart => InstructionTextToken::new("(", Kind::BeginMemoryOperand),
        Atom::MemEnd => InstructionTextToken::new(")", Kind::EndMemoryOperand),
        Atom::Plus => InstructionTextToken::new("+", Kind::Text),
        Atom::Minus => InstructionTextToken::new("-", Kind::Text),
        Atom::Register(name) => InstructionTextToken::new(name, Kind::Register),
        Atom::Condition(name) => InstructionTextToken::new(name, Kind::Text),
        Atom::BitIndex(bit) => InstructionTextToken::new(bit.to_string(), Kind::Text),
        Atom::Imm8 => {
            let value = insn.imm8();
            InstructionTextToken::new(format!("{value:#04x}"), Kind::PossibleValue { value })
        }
        // The text shows the operand; the value is where it refers to, for navigation
        Atom::Imm16 | Atom::Addr16 => {
            possible_address(format!("{:#06x}", insn.imm16()), insn.address16(addr))
        }
        Atom::Addr8 => {
            let value = insn.high_addr();
            InstructionTextToken::new(io_register_name(value), Kind::DataSymbol { value, size: 0 })
        }
        Atom::Rel8 => {
            let value = insn.relative_target(addr);
            possible_address(format!("{value:#06x}"), value)
        }
        Atom::SpOffset => {
            let value = insn.rel8();
            possible_address(signed_hex(value), value.cast_unsigned())
        }
        Atom::RstVector(vector) => InstructionTextToken::new(
            format!("isr_usr{}", vector / 8),
            Kind::AddressDisplay {
                address: u64::from(vector),
            },
        ),
        Atom::StopOperand => InstructionTextToken::new("0", Kind::Text),
    }
}
