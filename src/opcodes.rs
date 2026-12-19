//! Instruction decoding backed by the opcode table in `opcodes.json`.

use std::collections::HashMap;
use std::sync::LazyLock;

use serde::Deserialize;

use crate::hardware::resolve;

#[derive(Deserialize)]
struct RawEntry {
    mnemonic: String,
    length: usize,
    operand1: Option<String>,
    operand2: Option<String>,
}

#[derive(Deserialize)]
struct RawTable {
    unprefixed: HashMap<String, RawEntry>,
    cbprefixed: HashMap<String, RawEntry>,
}

/// One piece of an operand as written in the opcode table, e.g. `(HL+)` is
/// `[MemStart, Register("HL"), Plus, MemEnd]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Atom {
    MemStart,
    MemEnd,
    Plus,
    Minus,
    Register(&'static str),
    Condition(&'static str),
    /// The bit index of `BIT`/`RES`/`SET`.
    BitIndex(u8),
    /// `d8`
    Imm8,
    /// `d16`
    Imm16,
    /// `a8`, an offset into high memory
    Addr8,
    /// `a16`
    Addr16,
    /// `r8` as a relative jump target
    Rel8,
    /// `r8` as a signed offset from SP, in `SP+r8`
    SpOffset,
    /// The target of `RST`.
    RstVector(u8),
    /// The operand of `STOP`.
    StopOperand,
}

const REGISTERS: [&str; 12] = [
    "A", "B", "C", "D", "E", "H", "L", "AF", "BC", "DE", "HL", "SP",
];
const CONDITIONS: [&str; 4] = ["C", "NC", "Z", "NZ"];

/// Splits an operand such as `(HL+)` or `SP+r8` into parts, keeping the delimiters.
fn split_operand(operand: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut start = 0;
    for (i, ch) in operand.char_indices() {
        if matches!(ch, '(' | ')' | '+' | '-') {
            if start < i {
                parts.push(&operand[start..i]);
            }
            parts.push(&operand[i..=i]);
            start = i + 1;
        }
    }
    if start < operand.len() {
        parts.push(&operand[start..]);
    }
    parts
}

/// Conditions, registers and bit indexes, which are told apart by the mnemonic.
fn named_atom(mnemonic: &str, part: &str) -> Option<Atom> {
    let find = |names: &[&'static str]| names.iter().copied().find(|name| *name == part);
    if matches!(mnemonic, "CALL" | "RET" | "JR" | "JP") {
        if let Some(condition) = find(&CONDITIONS) {
            return Some(Atom::Condition(condition));
        }
    }
    if let Some(register) = find(&REGISTERS) {
        return Some(Atom::Register(register));
    }
    if matches!(mnemonic, "BIT" | "RES" | "SET") {
        return part.parse().ok().filter(|bit| *bit < 8).map(Atom::BitIndex);
    }
    None
}

fn parse_operand(mnemonic: &str, operand: &str) -> Result<Vec<Atom>, String> {
    match mnemonic {
        "STOP" => return Ok(vec![Atom::StopOperand]),
        "RST" => {
            // Written as e.g. "28H"
            let vector = operand
                .strip_suffix('H')
                .and_then(|hex| u8::from_str_radix(hex, 16).ok())
                .ok_or_else(|| format!("invalid RST operand {operand}"))?;
            return Ok(vec![Atom::RstVector(vector)]);
        }
        _ => {}
    }

    let parts = split_operand(operand);
    let mut atoms = Vec::with_capacity(parts.len());
    let mut depth = 0i32;
    for &part in &parts {
        let atom = match part {
            "d8" => Atom::Imm8,
            "d16" => Atom::Imm16,
            "a8" => Atom::Addr8,
            "a16" => Atom::Addr16,
            "r8" if parts[0] == "SP" => Atom::SpOffset,
            "r8" => Atom::Rel8,
            "(" => {
                depth += 1;
                Atom::MemStart
            }
            ")" => {
                depth -= 1;
                if depth < 0 {
                    return Err(format!("unbalanced parenthesis in {operand}"));
                }
                Atom::MemEnd
            }
            "+" => Atom::Plus,
            "-" => Atom::Minus,
            _ => named_atom(mnemonic, part)
                .ok_or_else(|| format!("unrecognized atom {part} in {operand} for {mnemonic}"))?,
        };
        atoms.push(atom);
    }
    Ok(atoms)
}

#[derive(Debug)]
pub struct OpcodeInfo {
    /// Lowercase mnemonic, as displayed.
    pub mnemonic: String,
    pub length: usize,
    pub operands: Vec<Vec<Atom>>,
}

struct Tables {
    unprefixed: Vec<Option<OpcodeInfo>>,
    cbprefixed: Vec<Option<OpcodeInfo>>,
}

static TABLES: LazyLock<Tables> = LazyLock::new(|| {
    let raw: RawTable =
        serde_json::from_str(include_str!("../opcodes.json")).expect("opcodes.json is malformed");
    Tables {
        unprefixed: build_table(raw.unprefixed),
        cbprefixed: build_table(raw.cbprefixed),
    }
});

fn build_table(raw: HashMap<String, RawEntry>) -> Vec<Option<OpcodeInfo>> {
    let mut table: Vec<Option<OpcodeInfo>> = (0..256).map(|_| None).collect();
    for (key, entry) in raw {
        let opcode = u8::from_str_radix(key.trim_start_matches("0x"), 16)
            .unwrap_or_else(|_| panic!("invalid opcode key {key} in opcodes.json"));
        // The CB prefix is decoded through the second table, never as an instruction.
        if entry.mnemonic == "PREFIX" {
            continue;
        }
        let operands = entry
            .operand1
            .iter()
            .chain(&entry.operand2)
            .map(|operand| parse_operand(&entry.mnemonic, operand))
            .collect::<Result<_, _>>()
            .unwrap_or_else(|err| panic!("opcodes.json entry {key}: {err}"));
        table[opcode as usize] = Some(OpcodeInfo {
            mnemonic: entry.mnemonic.to_lowercase(),
            length: entry.length,
            operands,
        });
    }
    table
}

/// A decoded instruction; `data` is guaranteed to hold at least `info.length` bytes.
pub struct Instruction<'a> {
    pub info: &'static OpcodeInfo,
    pub data: &'a [u8],
}

impl Instruction<'_> {
    pub fn len(&self) -> usize {
        self.info.length
    }

    /// The 8-bit immediate operand.
    pub fn imm8(&self) -> u64 {
        u64::from(self.data[1])
    }

    /// The 8-bit immediate operand, sign-extended.
    pub fn rel8(&self) -> i64 {
        i64::from(self.data[1].cast_signed())
    }

    /// The 16-bit little-endian immediate operand.
    pub fn imm16(&self) -> u64 {
        u64::from(u16::from_le_bytes([self.data[1], self.data[2]]))
    }

    /// The 16-bit immediate as an address used by the instruction at `addr`, resolved to the
    /// bank of the instruction if it is in the switchable region.
    pub fn address16(&self, addr: u64) -> u64 {
        resolve(addr, self.imm16())
    }

    /// The address in high memory (`0xFF00 + a8`) addressed by the 8-bit immediate.
    pub fn high_addr(&self) -> u64 {
        0xFF00 + self.imm8()
    }

    /// The address of the instruction following this one at `addr`.
    pub fn next_addr(&self, addr: u64) -> u64 {
        addr + self.len() as u64
    }

    /// The target of a relative jump from `addr`, i.e. the next instruction plus `r8`.
    pub fn relative_target(&self, addr: u64) -> u64 {
        self.next_addr(addr).wrapping_add_signed(self.rel8())
    }
}

pub fn decode(data: &[u8]) -> Option<Instruction<'_>> {
    let info = match *data.first()? {
        0xCB => TABLES.cbprefixed[*data.get(1)? as usize].as_ref()?,
        opcode => TABLES.unprefixed[opcode as usize].as_ref()?,
    };
    (data.len() >= info.length).then_some(Instruction { info, data })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Unprefixed opcodes that do not exist on the LR35902.
    const UNDEFINED: [u8; 11] = [
        0xD3, 0xDB, 0xDD, 0xE3, 0xE4, 0xEB, 0xEC, 0xED, 0xF4, 0xFC, 0xFD,
    ];

    #[test]
    fn every_defined_opcode_decodes() {
        for opcode in 0..=0xFF_u8 {
            let unprefixed = decode(&[opcode, 0, 0]).map(|insn| insn.len());
            let prefixed = decode(&[0xCB, opcode, 0]).map(|insn| insn.len());

            assert!(prefixed == Some(2), "CB {opcode:02x}");
            match unprefixed {
                Some(len) => assert!((1..=3).contains(&len), "{opcode:02x}"),
                None => assert!(
                    UNDEFINED.contains(&opcode) || opcode == 0xCB,
                    "{opcode:02x} should decode"
                ),
            }
        }
    }

    #[test]
    fn truncated_input_does_not_decode() {
        assert!(decode(&[]).is_none());
        assert!(decode(&[0xCB]).is_none());
        assert!(decode(&[0x01, 0x34]).is_none());
        assert!(decode(&[0x01, 0x34, 0x12]).is_some());
    }

    #[test]
    fn operands_split_on_delimiters() {
        assert_eq!(split_operand("(HL+)"), ["(", "HL", "+", ")"]);
        assert_eq!(split_operand("SP+r8"), ["SP", "+", "r8"]);
        assert_eq!(split_operand("A"), ["A"]);
    }

    #[test]
    fn operands_parse_into_atoms() {
        assert_eq!(
            parse_operand("LD", "(HL-)"),
            Ok(vec![
                Atom::MemStart,
                Atom::Register("HL"),
                Atom::Minus,
                Atom::MemEnd
            ])
        );
        assert_eq!(
            parse_operand("LD", "SP+r8"),
            Ok(vec![Atom::Register("SP"), Atom::Plus, Atom::SpOffset])
        );
        assert_eq!(parse_operand("JR", "r8"), Ok(vec![Atom::Rel8]));
        assert_eq!(parse_operand("RST", "38H"), Ok(vec![Atom::RstVector(0x38)]));
        assert_eq!(parse_operand("BIT", "7"), Ok(vec![Atom::BitIndex(7)]));
    }

    #[test]
    fn c_is_a_condition_only_for_branches() {
        assert_eq!(parse_operand("JP", "C"), Ok(vec![Atom::Condition("C")]));
        assert_eq!(parse_operand("LD", "C"), Ok(vec![Atom::Register("C")]));
    }

    #[test]
    fn malformed_operands_are_rejected() {
        assert!(parse_operand("LD", "(HL))").is_err());
        assert!(parse_operand("LD", "Q").is_err());
        assert!(parse_operand("BIT", "8").is_err());
        assert!(parse_operand("RST", "zz").is_err());
    }

    #[test]
    fn immediates_are_little_endian_and_relative_targets_signed() {
        let data = [0x18, 0xFE];
        let insn = decode(&data).unwrap();
        assert_eq!(insn.rel8(), -2);
        assert_eq!(insn.relative_target(0x150), 0x150);

        let data = [0xC3, 0x34, 0x12];
        let insn = decode(&data).unwrap();
        assert_eq!(insn.imm16(), 0x1234);

        let data = [0xE0, 0x40];
        let insn = decode(&data).unwrap();
        assert_eq!(insn.high_addr(), 0xFF40);
    }
}
