//! Flag lifting: each case runs one instruction followed by `PUSH AF`, which reads all four
//! flags, so the analyzed LLIL shows how every flag is computed.

mod common;

/// (mnemonic, encoding)
const CASES: &[(&str, &[u8])] = &[
    ("add a, c", &[0x81]),
    ("adc a, c", &[0x89]),
    ("sub c", &[0x91]),
    ("sbc a, c", &[0x99]),
    ("and c", &[0xA1]),
    ("xor c", &[0xA9]),
    ("or c", &[0xB1]),
    ("cp c", &[0xB9]),
    ("inc c", &[0x0C]),
    ("dec c", &[0x0D]),
    ("rlca", &[0x07]),
    ("rrca", &[0x0F]),
    ("rla", &[0x17]),
    ("rra", &[0x1F]),
    ("rlc c", &[0xCB, 0x01]),
    ("rrc c", &[0xCB, 0x09]),
    ("rl c", &[0xCB, 0x11]),
    ("rr c", &[0xCB, 0x19]),
    ("sla c", &[0xCB, 0x21]),
    ("sra c", &[0xCB, 0x29]),
    ("swap c", &[0xCB, 0x31]),
    ("srl c", &[0xCB, 0x39]),
    ("bit 3, c", &[0xCB, 0x59]),
    ("add hl, bc", &[0x09]),
    ("add sp, 5", &[0xE8, 0x05]),
    ("ld hl, sp+5", &[0xF8, 0x05]),
    ("daa", &[0x27]),
    ("cpl", &[0x2F]),
    ("scf", &[0x37]),
    ("ccf", &[0x3F]),
];

fn flags_are_lifted_as_snapshot() {
    let cases: Vec<(&str, Vec<u8>)> = CASES
        .iter()
        .map(|&(name, code)| (name, [code, &[0xF5, 0xC9]].concat())) // <case>; PUSH AF; RET
        .collect();

    let report = common::analyze_cases("flags.gb", &cases);

    insta::assert_snapshot!(report);
}

fn main() {
    common::run(&[("flags_are_lifted_as_snapshot", flags_are_lifted_as_snapshot)]);
}
