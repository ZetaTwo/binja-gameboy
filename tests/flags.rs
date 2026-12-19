//! Flag lifting: each case runs one instruction followed by `PUSH AF`, which reads all four
//! flags, so the analyzed LLIL shows how every flag is computed.

mod common;

use std::fmt::Write;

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

const MAIN: usize = 0x150;
const FIRST_CASE: usize = 0x200;
const CASE_STRIDE: usize = 0x10;

fn case_addr(index: usize) -> usize {
    FIRST_CASE + index * CASE_STRIDE
}

/// A ROM whose entry point calls every case in turn.
fn build_rom() -> Vec<u8> {
    let fixture = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/test1.gb"
    ))
    .expect("failed to read the test ROM");
    let mut rom = vec![0; 0x8000];
    // The view recognizes ROMs by the logo in the header.
    rom[0x104..0x134].copy_from_slice(&fixture[0x104..0x134]);

    // _start: JP main
    let [lo, hi, ..] = MAIN.to_le_bytes();
    rom[0x100..0x103].copy_from_slice(&[0xC3, lo, hi]);

    let mut main = Vec::new();
    for index in 0..CASES.len() {
        let [lo, hi, ..] = case_addr(index).to_le_bytes();
        main.extend([0xCD, lo, hi]); // CALL case
    }
    main.push(0x76); // HALT
    rom[MAIN..MAIN + main.len()].copy_from_slice(&main);

    for (index, (_, encoding)) in CASES.iter().enumerate() {
        let body = [*encoding, &[0xF5, 0xC9]].concat(); // <case>; PUSH AF; RET
        let addr = case_addr(index);
        rom[addr..addr + body.len()].copy_from_slice(&body);
    }
    rom
}

#[test]
fn flags_are_lifted_as_snapshot() {
    let _session = common::session();
    let path = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("flags.gb");
    std::fs::write(&path, build_rom()).expect("failed to write the ROM");

    let view = binaryninja::load(&path).expect("failed to load the ROM");
    let functions = common::function_llil(&view);
    let mut report = String::new();
    for (index, (mnemonic, _)) in CASES.iter().enumerate() {
        let addr = case_addr(index) as u64;
        let (_, lines) = functions
            .iter()
            .find(|(start, _)| *start == addr)
            .unwrap_or_else(|| panic!("no function for {mnemonic} at {addr:#x}"));
        writeln!(report, "## {mnemonic}").unwrap();
        for line in lines {
            writeln!(report, "  {line}").unwrap();
        }
    }

    view.file().close();
    insta::assert_snapshot!(report);
}
