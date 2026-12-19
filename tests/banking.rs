//! ROM banking: every bank is mapped at its own addresses, and code in a bank refers to the
//! switchable region of its own bank.

mod common;

use std::fmt::Write;

use binaryninja::binary_view::BinaryViewBase;

const BANK: usize = 0x4000;

/// Places `code` at `offset` in the switchable region of `bank`.
fn put(rom: &mut [u8], bank: usize, offset: usize, code: &[u8]) {
    let start = if bank == 0 {
        offset
    } else {
        bank * BANK + offset - BANK
    };
    rom[start..start + code.len()].copy_from_slice(code);
}

/// A four-bank MBC5 ROM. Bank 0 calls into the switchable region without selecting a bank;
/// bank 2 calls, jumps to and reads from its own switchable region. Bank 1 has different code
/// at the same CPU addresses, so a wrong bank shows up in the LLIL.
fn build_rom() -> Vec<u8> {
    let mut rom = common::rom_with_header(4 * BANK);
    rom[0x147] = 0x19; // MBC5
    rom[0x148] = 0x01; // 64 KiB, four banks

    put(&mut rom, 0, 0x100, &[0xC3, 0x50, 0x01]); // jp 0x0150
    put(&mut rom, 0, 0x150, &[0xCD, 0x00, 0x40, 0x18, 0xFE]); // call 0x4000; jr 0x0153

    put(&mut rom, 1, 0x4000, &[0x3E, 0x01, 0xC9]); // ld a, 1; ret
    put(&mut rom, 1, 0x4010, &[0x3E, 0x11, 0xC9]); // ld a, 0x11; ret
    put(&mut rom, 1, 0x4020, &[0x76, 0xC9]); // halt; ret

    // call 0x4010; ld a, (0x4030); jp 0x4020
    put(
        &mut rom,
        2,
        0x4000,
        &[0xCD, 0x10, 0x40, 0xFA, 0x30, 0x40, 0xC3, 0x20, 0x40],
    );
    put(&mut rom, 2, 0x4010, &[0x3E, 0x22, 0xC9]); // ld a, 0x22; ret
    put(&mut rom, 2, 0x4020, &[0xC9]); // ret

    put(&mut rom, 3, 0x4000, &[0x18, 0xFE]); // jr 0x4000
    rom
}

#[test]
fn banks_are_mapped_and_resolved_as_snapshot() {
    let _session = common::session();
    let view = common::load_rom("banking.gb", &build_rom());
    // Nothing selects bank 2 yet, so analyze its code explicitly.
    for address in [0x2_4000, 0x3_4000] {
        view.add_user_function(address);
    }
    view.update_analysis_and_wait();

    let mut report = String::new();
    writeln!(report, "length: {:#x}", view.len()).unwrap();
    for segment in &view.segments() {
        let range = segment.address_range();
        writeln!(report, "segment {:#07x}..{:#07x}", range.start, range.end).unwrap();
    }
    let mut sections: Vec<_> = view
        .sections()
        .iter()
        .map(|s| {
            let range = s.address_range();
            (
                range.start,
                format!("{} {:?}", s.name().to_string_lossy(), s.semantics()),
            )
        })
        .collect();
    sections.sort();
    for (start, section) in sections {
        writeln!(report, "section {start:#07x} {section}").unwrap();
    }
    for (start, lines) in common::function_llil(&view) {
        writeln!(report, "\nfunction {start:#07x}").unwrap();
        for line in lines {
            writeln!(report, "  {line}").unwrap();
        }
    }

    view.file().close();
    insta::assert_snapshot!(report);
}
