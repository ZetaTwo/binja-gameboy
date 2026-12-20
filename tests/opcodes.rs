//! Disassembly, branch info and lifted IL for every opcode, as one snapshot.

mod common;

use std::fmt::Write;

use binaryninja::architecture::{Architecture, CoreArchitecture};

const ADDR: u64 = 0x1234;

/// Renders one encoding the way the snapshot lists it.
fn describe(arch: CoreArchitecture, data: &[u8]) -> String {
    let mut out = String::new();
    let hex: Vec<String> = data.iter().map(|b| format!("{b:02x}")).collect();
    writeln!(out, "## {}", hex.join(" ")).unwrap();

    match arch.instruction_text(data, ADDR) {
        Some((len, tokens)) => {
            let text: String = tokens.iter().map(|t| t.text.as_str()).collect();
            writeln!(out, "text: {text} (len {len})").unwrap();
            for token in &tokens {
                writeln!(out, "  {:?} {:?}", token.text, token.kind()).unwrap();
            }
        }
        None => writeln!(out, "text: <invalid>").unwrap(),
    }

    match arch.instruction_info(data, ADDR) {
        Some(info) => {
            let branches: Vec<String> = info
                .branches
                .iter()
                .flatten()
                .map(|b| format!("{:x?}", b.kind))
                .collect();
            writeln!(out, "info: len {} {}", info.length, branches.join(" ")).unwrap();
        }
        None => writeln!(out, "info: <invalid>").unwrap(),
    }

    let (len, lines) = common::lift(data, ADDR);
    match len {
        Some(len) => writeln!(out, "llil: len {len}").unwrap(),
        None => writeln!(out, "llil: <failed>").unwrap(),
    }
    for line in lines {
        writeln!(out, "  {line}").unwrap();
    }
    out
}

/// Every opcode with operand bytes that make immediates and relative targets distinguishable.
fn encodings() -> impl Iterator<Item = Vec<u8>> {
    let unprefixed = (0..=0xFF_u8)
        .filter(|op| *op != 0xCB)
        .map(|op| vec![op, 0x85, 0xFF]);
    let prefixed = (0..=0xFF_u8).map(|op| vec![0xCB, op, 0x00]);
    unprefixed.chain(prefixed)
}

fn every_opcode_matches_snapshot() {
    let arch = CoreArchitecture::by_name(common::ARCH_NAME).expect("architecture registered");

    let report: String = encodings().map(|data| describe(arch, &data)).collect();

    insta::assert_snapshot!(report);
}

fn relative_jumps_go_backwards_with_negative_offsets() {
    let arch = CoreArchitecture::by_name(common::ARCH_NAME).expect("architecture registered");

    // JR NZ, -2 jumps to itself.
    let report = describe(arch, &[0x20, 0xFE]);

    insta::assert_snapshot!(report);
}

fn truncated_instructions_are_invalid() {
    let arch = CoreArchitecture::by_name(common::ARCH_NAME).expect("architecture registered");

    // LD BC, d16 needs three bytes; a lone CB prefix needs two.
    for data in [&[0x01, 0x00][..], &[0xCB][..], &[][..]] {
        assert!(arch.instruction_info(data, ADDR).is_none(), "{data:02x?}");
        assert!(arch.instruction_text(data, ADDR).is_none(), "{data:02x?}");
    }
}

fn main() {
    common::run(&[
        (
            "every_opcode_matches_snapshot",
            every_opcode_matches_snapshot,
        ),
        (
            "relative_jumps_go_backwards_with_negative_offsets",
            relative_jumps_go_backwards_with_negative_offsets,
        ),
        (
            "truncated_instructions_are_invalid",
            truncated_instructions_are_invalid,
        ),
    ]);
}
