//! Functions at the RST and interrupt vectors: only the vectors that code refers to, with `rst`
//! for the RST vectors and by enabling the interrupt in IE for the interrupt vectors. The
//! comments give the interrupts that each write to IE enables.

mod common;

use std::fmt::Write;

/// A 32 KiB ROM that jumps from the entry point to `main` at 0x150. Every vector holds `nop`
/// filler except those in `handlers`, which hold `code`.
fn build_rom(main: &[u8], handlers: &[(usize, &[u8])]) -> Vec<u8> {
    let mut rom = common::rom_with_header(0x8000);
    rom[0x100..0x103].copy_from_slice(&[0xC3, 0x50, 0x01]); // jp 0x0150
    rom[0x150..0x150 + main.len()].copy_from_slice(main);
    for &(address, code) in handlers {
        rom[address..address + code.len()].copy_from_slice(code);
    }
    rom
}

/// The analyzed functions of `rom`, with their LLIL.
fn report(name: &str, rom: &[u8]) -> String {
    let view = common::load_rom(name, rom);
    let mut report = String::new();
    for (start, lines) in common::function_llil(&view) {
        writeln!(report, "function {start:#06x}").unwrap();
        for line in lines {
            writeln!(report, "  {line}").unwrap();
        }
    }
    view.file().close();
    report
}

fn vectors_with_known_references_as_snapshot() {
    // rst 0x08; ld a, 0x05; ldh (IE), a; ld hl, 0xFFFF; ld (hl), 0x10; ei; jr $
    let main = [
        0xCF, 0x3E, 0x05, 0xE0, 0xFF, 0x21, 0xFF, 0xFF, 0x36, 0x10, 0xFB, 0x18, 0xFE,
    ];
    let reti: &[u8] = &[0xD9];
    let rom = build_rom(
        &main,
        &[(0x08, &[0xC9]), (0x40, reti), (0x50, reti), (0x60, reti)],
    );
    insta::assert_snapshot!(report("vectors_known.gb", &rom));
}

fn vectors_with_an_unknown_interrupt_enable_as_snapshot() {
    // ld a, (0xC000); ldh (IE), a; ei; jr $
    let main = [0xFA, 0x00, 0xC0, 0xE0, 0xFF, 0xFB, 0x18, 0xFE];
    let reti: &[u8] = &[0xD9];
    let handlers: Vec<(usize, &[u8])> = [0x40, 0x48, 0x50, 0x58, 0x60]
        .into_iter()
        .map(|address| (address, reti))
        .collect();
    insta::assert_snapshot!(report("vectors_unknown.gb", &build_rom(&main, &handlers)));
}

fn vectors_enabled_bit_by_bit_as_snapshot() {
    let main = [
        0xAF, 0xE0, 0xFF, // xor a; ldh (IE), a: none
        0xF0, 0xFF, 0xCB, 0xCF, 0xE0, 0xFF, // ldh a, (IE); set 1, a; ldh (IE), a: LCD
        0xF0, 0xFF, 0xCB, 0x87, 0xE0, 0xFF, // ldh a, (IE); res 0, a; ldh (IE), a: none
        0x21, 0xFF, 0xFF, 0xCB, 0xDE, // ld hl, 0xFFFF; set 3, (hl): serial
        0xCB, 0xA6, // res 4, (hl): none
        0xFB, 0x18, 0xFE, // ei; jr $
    ];
    let reti: &[u8] = &[0xD9];
    let handlers: Vec<(usize, &[u8])> = [0x40, 0x48, 0x50, 0x58, 0x60]
        .into_iter()
        .map(|address| (address, reti))
        .collect();
    insta::assert_snapshot!(report("vectors_bits.gb", &build_rom(&main, &handlers)));
}

fn main() {
    common::run(&[
        (
            "vectors_with_known_references_as_snapshot",
            vectors_with_known_references_as_snapshot,
        ),
        (
            "vectors_with_an_unknown_interrupt_enable_as_snapshot",
            vectors_with_an_unknown_interrupt_enable_as_snapshot,
        ),
        (
            "vectors_enabled_bit_by_bit_as_snapshot",
            vectors_enabled_bit_by_bit_as_snapshot,
        ),
    ]);
}
