//! ROM banking: every bank is mapped at its own addresses, and code in a bank refers to the
//! switchable region of its own bank.

mod common;

use std::fmt::Write;

use binaryninja::architecture::{ArchitectureExt as _, CoreArchitecture};
use binaryninja::binary_view::{BinaryView, BinaryViewBase};
use binaryninja::file_metadata::FileMetadata;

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

/// A four-bank MBC5 ROM. Bank 0 calls into the switchable region without selecting a bank,
/// and after selecting banks 2 and 3 with constants and once with a value it cannot know,
/// and jumps there conditionally after selecting bank 2 and unconditionally after selecting
/// bank 3;
/// bank 2 calls, jumps to and reads from its own switchable region. Bank 1 has different code
/// at the same CPU addresses, so a wrong bank shows up in the LLIL.
fn build_rom() -> Vec<u8> {
    let mut rom = common::rom_with_header(4 * BANK);
    rom[0x147] = 0x19; // MBC5
    rom[0x148] = 0x01; // 64 KiB, four banks

    // jp 0x0150
    put(&mut rom, 0, 0x100, &[0xC3, 0x50, 0x01]);
    // call 0x4000; call 0x0170; call 0x0180; call 0x0190; call 0x01A0; call 0x01B0;
    // call 0x01C0; jr 0x0165
    let main = [
        0xCD, 0x00, 0x40, 0xCD, 0x70, 0x01, 0xCD, 0x80, 0x01, 0xCD, 0x90, 0x01, 0xCD, 0xA0, 0x01,
        0xCD, 0xB0, 0x01, 0xCD, 0xC0, 0x01, 0x18, 0xFE,
    ];
    put(&mut rom, 0, 0x150, &main);
    // ld a, 2; ld (0x2000), a; call 0x4010; ret
    let call_bank_2 = [0x3E, 0x02, 0xEA, 0x00, 0x20, 0xCD, 0x10, 0x40, 0xC9];
    put(&mut rom, 0, 0x170, &call_bank_2);
    // ld hl, 0x2000; ld (hl), 3; jp 0x4000
    let jump_bank_3 = [0x21, 0x00, 0x20, 0x36, 0x03, 0xC3, 0x00, 0x40];
    put(&mut rom, 0, 0x180, &jump_bank_3);
    // ld a, 2; ld (0x2000), a; ld a, (0x4030); ret
    let load_bank_2 = [0x3E, 0x02, 0xEA, 0x00, 0x20, 0xFA, 0x30, 0x40, 0xC9];
    put(&mut rom, 0, 0x190, &load_bank_2);
    // ld a, (0xC000); ld (0x2000), a; call 0x4010; ret: the bank is not known
    let call_unknown_bank = [0xFA, 0x00, 0xC0, 0xEA, 0x00, 0x20, 0xCD, 0x10, 0x40, 0xC9];
    put(&mut rom, 0, 0x1A0, &call_unknown_bank);
    // ld a, 2; ld (0x2000), a; and a; jp nz, 0x4020; ret
    let jump_if_bank_2 = [0x3E, 0x02, 0xEA, 0x00, 0x20, 0xA7, 0xC2, 0x20, 0x40, 0xC9];
    put(&mut rom, 0, 0x1B0, &jump_if_bank_2);
    // ld a, 3; ld (0x2000), a; jp 0x4040: nothing else refers to 0x4040 in any bank
    let jump_bank_3 = [0x3E, 0x03, 0xEA, 0x00, 0x20, 0xC3, 0x40, 0x40];
    put(&mut rom, 0, 0x1C0, &jump_bank_3);

    put(&mut rom, 1, 0x4000, &[0x3E, 0x01, 0xC9]); // ld a, 1; ret
    put(&mut rom, 1, 0x4010, &[0x3E, 0x11, 0xC9]); // ld a, 0x11; ret
    put(&mut rom, 1, 0x4020, &[0x76, 0xC9]); // halt; ret
    put(&mut rom, 1, 0x4030, &[0x31]);
    put(&mut rom, 1, 0x4040, &[0x3E, 0x41, 0xC9]); // ld a, 0x41; ret

    // call 0x4010; ld a, (0x4030); jp 0x4020
    put(
        &mut rom,
        2,
        0x4000,
        &[0xCD, 0x10, 0x40, 0xFA, 0x30, 0x40, 0xC3, 0x20, 0x40],
    );
    put(&mut rom, 2, 0x4010, &[0x3E, 0x22, 0xC9]); // ld a, 0x22; ret
    put(&mut rom, 2, 0x4020, &[0xC9]); // ret
    put(&mut rom, 2, 0x4030, &[0x32]);

    put(&mut rom, 3, 0x4000, &[0x18, 0xFE]); // jr 0x4000
    put(&mut rom, 3, 0x4040, &[0x3E, 0x43, 0xC9]); // ld a, 0x43; ret
    rom
}

fn banks_are_mapped_and_resolved_as_snapshot() {
    let view = common::load_rom("banking.gb", &build_rom());
    // Nothing calls bank 2's own code, so analyze it explicitly.
    view.add_user_function(0x2_4000);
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
    let mlil = common::function_mlil(&view);
    for ((start, llil), (_, mlil)) in common::function_llil(&view).into_iter().zip(mlil) {
        writeln!(report, "\nfunction {start:#07x}").unwrap();
        for line in llil {
            writeln!(report, "  {line}").unwrap();
        }
        writeln!(report, "  -- mlil").unwrap();
        for line in mlil {
            writeln!(report, "  {line}").unwrap();
        }
    }

    view.file().close();
    insta::assert_snapshot!(report);
}

/// A four-bank MBC5 ROM where code in bank 2 runs on into the start of another function, once
/// after a conditional return and once after an ordinary instruction. Bank 1 has different code
/// at the same CPU addresses.
fn build_fall_through_rom() -> Vec<u8> {
    let mut rom = common::rom_with_header(4 * BANK);
    rom[0x147] = 0x19; // MBC5
    rom[0x148] = 0x01; // 64 KiB, four banks

    // jp 0x0150
    put(&mut rom, 0, 0x100, &[0xC3, 0x50, 0x01]);
    // ld a, 2; ld (0x2000), a; call 0x4000; call 0x4006; call 0x4010; call 0x4014; jr 0x0163
    let main = [
        0x3E, 0x02, 0xEA, 0x00, 0x20, 0xCD, 0x00, 0x40, 0xCD, 0x06, 0x40, 0xCD, 0x10, 0x40, 0xCD,
        0x14, 0x40, 0x18, 0xFE,
    ];
    put(&mut rom, 0, 0x150, &main);

    put(&mut rom, 1, 0x4006, &[0x3E, 0x11, 0xC9]); // ld a, 0x11; ret
    put(&mut rom, 1, 0x4014, &[0x3E, 0x12, 0xC9]); // ld a, 0x12; ret

    // ld a, (0xC000); cp 0x38; ret c; then 0x4006: ld a, 0x21; ret
    let return_if_carry = [0xFA, 0x00, 0xC0, 0xFE, 0x38, 0xD8, 0x3E, 0x21, 0xC9];
    put(&mut rom, 2, 0x4000, &return_if_carry);
    // ld a, (0xC000); ld b, a; then 0x4014: ld a, 0x22; ret
    let run_on = [0xFA, 0x00, 0xC0, 0x47, 0x3E, 0x22, 0xC9];
    put(&mut rom, 2, 0x4010, &run_on);
    rom
}

fn fall_through_stays_in_bank_as_snapshot() {
    let view = common::load_rom("fall_through.gb", &build_fall_through_rom());

    let mut report = String::new();
    for (start, llil) in common::function_llil(&view) {
        writeln!(report, "function {start:#07x}").unwrap();
        for line in llil {
            writeln!(report, "  {line}").unwrap();
        }
        for function in &view.functions_at(start) {
            for branch in &function.indirect_branches() {
                writeln!(
                    report,
                    "  indirect branch {:#07x} -> {:#07x}",
                    branch.source.addr, branch.dest.addr
                )
                .unwrap();
            }
        }
    }

    view.file().close();
    insta::assert_snapshot!(report);
}

/// With bank switches not resolved, references from bank 0 into the switchable region are to
/// bank 1, the way the lifter reads them, and calls there still reach functions.
fn without_bank_switches_calls_reach_bank_1_as_snapshot() {
    let path = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("no_bank_switches.gb");
    std::fs::write(&path, build_rom()).expect("failed to write the ROM");
    let options = r#"{"analysis.gameboy.resolveBankSwitches": false}"#;
    let view = binaryninja::load_with_options(&path, true, Some(options)).expect("failed to load");

    let mut report = String::new();
    for (start, llil) in common::function_llil(&view) {
        writeln!(report, "function {start:#07x}").unwrap();
        for line in llil {
            writeln!(report, "  {line}").unwrap();
        }
    }

    view.file().close();
    insta::assert_snapshot!(report);
}

/// In a raw view with the `LR35902` architecture, which maps the file flat and resolves no bank
/// switches, calls and jumps from bank 0 into the switchable region still reach functions in
/// bank 1.
fn raw_view_calls_reach_bank_1_as_snapshot() {
    let file = FileMetadata::new();
    let view = BinaryView::from_data(&file, &build_rom());
    let platform = CoreArchitecture::by_name("LR35902")
        .and_then(|arch| arch.standalone_platform())
        .expect("architecture not registered");
    view.set_default_platform(&platform);
    view.add_entry_point(0x150);
    view.update_analysis_and_wait();

    let mut report = format!("view: {}\n", view.view_type());
    for (start, llil) in common::function_llil(&view) {
        writeln!(report, "function {start:#07x}").unwrap();
        for line in llil {
            writeln!(report, "  {line}").unwrap();
        }
    }

    view.file().close();
    insta::assert_snapshot!(report);
}

/// A 1 MiB MBC1 ROM, where 0x4000-0x5FFF holds bits 5 and 6 of the ROM bank. Bank 0 selects
/// bank 0x22 (upper bits 1, lower bits 2) and calls 0x4010, then selects upper bits 1 with lower
/// bits 0, which the controller maps to bank 0x21, and calls 0x4010 again. Each bank loads its
/// own number into A at 0x4010. With `multicart`, bank 0x10 has the header logo of a second
/// game, which marks an MBC1 multicart, whose controller is wired differently.
fn build_mbc1_rom(multicart: bool) -> Vec<u8> {
    let mut rom = common::rom_with_header(64 * BANK);
    rom[0x147] = 0x01; // MBC1
    rom[0x148] = 0x05; // 1 MiB, 64 banks

    // jp 0x0150
    put(&mut rom, 0, 0x100, &[0xC3, 0x50, 0x01]);
    // call 0x0170; call 0x0180; jr 0x0156
    put(
        &mut rom,
        0,
        0x150,
        &[0xCD, 0x70, 0x01, 0xCD, 0x80, 0x01, 0x18, 0xFE],
    );
    // ld a, 1; ld (0x4000), a; ld a, 2; ld (0x2000), a; call 0x4010; ret
    let call_bank_22 = [
        0x3E, 0x01, 0xEA, 0x00, 0x40, 0x3E, 0x02, 0xEA, 0x00, 0x20, 0xCD, 0x10, 0x40, 0xC9,
    ];
    put(&mut rom, 0, 0x170, &call_bank_22);
    // ld a, 1; ld (0x4000), a; xor a; ld (0x2000), a; call 0x4010; ret
    let call_bank_21 = [
        0x3E, 0x01, 0xEA, 0x00, 0x40, 0xAF, 0xEA, 0x00, 0x20, 0xCD, 0x10, 0x40, 0xC9,
    ];
    put(&mut rom, 0, 0x180, &call_bank_21);
    for bank in 1..64u8 {
        // ld a, bank; ret
        put(&mut rom, bank.into(), 0x4010, &[0x3E, bank, 0xC9]);
    }
    if multicart {
        let logo = rom[0x104..0x134].to_vec();
        rom[0x10 * BANK + 0x104..0x10 * BANK + 0x134].copy_from_slice(&logo);
    }
    rom
}

/// The functions of `view` with their LLIL.
fn report(view: &BinaryView) -> String {
    let mut report = String::new();
    for (start, llil) in common::function_llil(view) {
        writeln!(report, "function {start:#08x}").unwrap();
        for line in llil {
            writeln!(report, "  {line}").unwrap();
        }
    }
    report
}

/// On a 1 MiB MBC1 cartridge, writes to 0x4000-0x5FFF select banks 0x20 and above.
fn mbc1_upper_bank_bits_as_snapshot() {
    let view = common::load_rom("mbc1_upper_bits.gb", &build_mbc1_rom(false));
    let report = report(&view);
    view.file().close();
    insta::assert_snapshot!(report);
}

/// On an MBC1 multicart the upper bits are not modelled, as they are wired to other bank bits.
fn mbc1_multicart_as_snapshot() {
    let view = common::load_rom("mbc1_multicart.gb", &build_mbc1_rom(true));
    let report = report(&view);
    view.file().close();
    insta::assert_snapshot!(report);
}

fn main() {
    common::run(&[
        (
            "mbc1_upper_bank_bits_as_snapshot",
            mbc1_upper_bank_bits_as_snapshot,
        ),
        ("mbc1_multicart_as_snapshot", mbc1_multicart_as_snapshot),
        (
            "banks_are_mapped_and_resolved_as_snapshot",
            banks_are_mapped_and_resolved_as_snapshot,
        ),
        (
            "fall_through_stays_in_bank_as_snapshot",
            fall_through_stays_in_bank_as_snapshot,
        ),
        (
            "without_bank_switches_calls_reach_bank_1_as_snapshot",
            without_bank_switches_calls_reach_bank_1_as_snapshot,
        ),
        (
            "raw_view_calls_reach_bank_1_as_snapshot",
            raw_view_calls_reach_bank_1_as_snapshot,
        ),
    ]);
}
