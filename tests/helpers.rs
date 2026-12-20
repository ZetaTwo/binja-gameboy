//! Bank switch helpers: routines that select the bank given in a register, and far calls that
//! call an address given in a register in a bank given in another.

mod common;

use std::fmt::Write;

const BANK: usize = 0x4000;

/// Places `code` at `offset` in the switchable region of `bank`, or at `offset` in bank 0.
fn put(rom: &mut [u8], bank: usize, offset: usize, code: &[u8]) {
    let start = if bank == 0 {
        offset
    } else {
        bank * BANK + offset - BANK
    };
    rom[start..start + code.len()].copy_from_slice(code);
}

/// A four-bank MBC5 ROM with two helpers in bank 0, and code at the same CPU addresses in banks
/// 1, 2 and 3 that loads a different value into A in each, so a wrong bank shows in the LLIL:
///
/// * 0x0200 selects the bank in A and returns with it selected;
/// * 0x0210 calls HL in the bank in B, as Pokémon's `Bankswitch` does: it saves the selected
///   bank, pushes the address of code that restores it, and jumps to HL;
/// * 0x0230 selects the bank in A, calls a fixed routine and selects bank 1 again, so it does
///   not leave the bank in A selected;
/// * 0x0250 calls HL in the bank in A by calling the selector, as Kirby's Dream Land 2 does: HL
///   has to be known to survive the call;
/// * 0x0260 calls HL in the bank in A through a `jp (hl)` routine at 0x0280, keeping the bank it
///   replaces, read from 0x4000, as Harvest Moon GB does;
/// * 0x02A0 calls HL in bank 3, a constant, and selects bank 1 again on return, as Wario Blast
///   does with bank 7.
fn build_rom() -> Vec<u8> {
    let mut rom = common::rom_with_header(4 * BANK);
    rom[0x147] = 0x19; // MBC5
    rom[0x148] = 0x01; // 64 KiB, four banks

    // jp 0x0150
    put(&mut rom, 0, 0x100, &[0xC3, 0x50, 0x01]);
    // call 0x0170; call 0x0180; call 0x0190; call 0x01A0; call 0x01B0; call 0x01C0; ld a, 2;
    // ld (0x2000), a; call 0x4000; jr 0x016D
    let main = [
        0xCD, 0x70, 0x01, 0xCD, 0x80, 0x01, 0xCD, 0x90, 0x01, 0xCD, 0xA0, 0x01, 0xCD, 0xB0, 0x01,
        0xCD, 0xC0, 0x01, 0x3E, 0x02, 0xEA, 0x00, 0x20, 0xCD, 0x00, 0x40, 0x18, 0xFE,
    ];
    put(&mut rom, 0, 0x150, &main);
    // ld a, 2; call 0x0200; call 0x4030; ret: the selector leaves bank 2 selected
    put(
        &mut rom,
        0,
        0x170,
        &[0x3E, 0x02, 0xCD, 0x00, 0x02, 0xCD, 0x30, 0x40, 0xC9],
    );
    // ld b, 3; ld hl, 0x4010; call 0x0210; ret: a far call to 0x4010 in bank 3
    put(
        &mut rom,
        0,
        0x180,
        &[0x06, 0x03, 0x21, 0x10, 0x40, 0xCD, 0x10, 0x02, 0xC9],
    );
    // ld a, 2; call 0x0230; call 0x4030; ret: bank 1 is selected again after the call
    put(
        &mut rom,
        0,
        0x190,
        &[0x3E, 0x02, 0xCD, 0x30, 0x02, 0xCD, 0x30, 0x40, 0xC9],
    );

    // ld a, 3; ld hl, 0x4020; call 0x0250; ret: a far call to 0x4020 in bank 3
    put(
        &mut rom,
        0,
        0x1A0,
        &[0x3E, 0x03, 0x21, 0x20, 0x40, 0xCD, 0x50, 0x02, 0xC9],
    );
    // ld a, 3; ld hl, 0x4030; call 0x0260; ret: a far call to 0x4030 in bank 3
    put(
        &mut rom,
        0,
        0x1B0,
        &[0x3E, 0x03, 0x21, 0x30, 0x40, 0xCD, 0x60, 0x02, 0xC9],
    );
    // ld hl, 0x4010; call 0x02A0; ret: a far call to 0x4010 in bank 3
    put(
        &mut rom,
        0,
        0x1C0,
        &[0x21, 0x10, 0x40, 0xCD, 0xA0, 0x02, 0xC9],
    );

    // ld (0xC100), a; ld (0x2000), a; ret
    put(
        &mut rom,
        0,
        0x200,
        &[0xEA, 0x00, 0xC1, 0xEA, 0x00, 0x20, 0xC9],
    );
    // ldh a, (0xB8); push af; ld a, b; ldh (0xB8), a; ld (0x2000), a; ld bc, 0x021E; push bc;
    // jp (hl); 0x021E: pop bc; ld a, b; ldh (0xB8), a; ld (0x2000), a; ret
    let far_call = [
        0xF0, 0xB8, 0xF5, 0x78, 0xE0, 0xB8, 0xEA, 0x00, 0x20, 0x01, 0x1E, 0x02, 0xC5, 0xE9, 0xC1,
        0x78, 0xE0, 0xB8, 0xEA, 0x00, 0x20, 0xC9,
    ];
    put(&mut rom, 0, 0x210, &far_call);
    // ld (0x2000), a; call 0x0240; ld a, 1; ld (0x2000), a; ret
    let switch_and_back = [
        0xEA, 0x00, 0x20, 0xCD, 0x40, 0x02, 0x3E, 0x01, 0xEA, 0x00, 0x20, 0xC9,
    ];
    put(&mut rom, 0, 0x230, &switch_and_back);
    // ld a, (0x4000); ret
    put(&mut rom, 0, 0x240, &[0xFA, 0x00, 0x40, 0xC9]);
    // call 0x0200; jp (hl)
    put(&mut rom, 0, 0x250, &[0xCD, 0x00, 0x02, 0xE9]);
    // push bc; ld b, a; ld a, (0x4000); ld c, a; ld a, b; ld (0x2100), a; ld a, c; pop bc;
    // push af; call 0x0280; pop af; ld (0x2100), a; ret
    let far_call_keeping_bank = [
        0xC5, 0x47, 0xFA, 0x00, 0x40, 0x4F, 0x78, 0xEA, 0x00, 0x21, 0x79, 0xC1, 0xF5, 0xCD, 0x80,
        0x02, 0xF1, 0xEA, 0x00, 0x21, 0xC9,
    ];
    put(&mut rom, 0, 0x260, &far_call_keeping_bank);
    // jp (hl)
    put(&mut rom, 0, 0x280, &[0xE9]);
    // push af; ld a, 3; ld (0x2000), a; pop af; ld bc, 0x02AC; push bc; jp (hl);
    // 0x02AC: ld a, 1; ld (0x2000), a; ret
    let far_call_to_bank_3 = [
        0xF5, 0x3E, 0x03, 0xEA, 0x00, 0x20, 0xF1, 0x01, 0xAC, 0x02, 0xC5, 0xE9, 0x3E, 0x01, 0xEA,
        0x00, 0x20, 0xC9,
    ];
    put(&mut rom, 0, 0x2A0, &far_call_to_bank_3);

    for bank in 1..4u8 {
        let tens = bank << 4;
        // 0x4010, 0x4020 and 0x4030: ld a, 0xN1/0xN2/0xN3; ret
        put(&mut rom, bank.into(), 0x4010, &[0x3E, tens | 1, 0xC9]);
        put(&mut rom, bank.into(), 0x4020, &[0x3E, tens | 2, 0xC9]);
        put(&mut rom, bank.into(), 0x4030, &[0x3E, tens | 3, 0xC9]);
    }
    // In bank 2, 0x4000: ld b, 3; ld hl, 0x4020; call 0x0210; ret: a far call from a switchable
    // bank to 0x4020 in bank 3
    put(
        &mut rom,
        2,
        0x4000,
        &[0x06, 0x03, 0x21, 0x20, 0x40, 0xCD, 0x10, 0x02, 0xC9],
    );
    rom
}

/// A string, an unsigned integer, or a map of them, as `key=value` pairs in key order.
fn describe(value: &binaryninja::metadata::Metadata) -> String {
    if let Some(string) = value.get_string() {
        return string.to_string_lossy().into_owned();
    }
    if let Some(number) = value.get_unsigned_integer() {
        return format!("{number:#x}");
    }
    let mut pairs: Vec<_> = value
        .get_value_store()
        .unwrap_or_default()
        .into_iter()
        .map(|(key, value)| format!("{key}={}", describe(&value)))
        .collect();
    pairs.sort();
    pairs.join(" ")
}

fn helpers_are_followed_as_snapshot() {
    let view = common::load_rom("helpers.gb", &build_rom());

    let mut report = String::new();
    for (start, llil) in common::function_llil(&view) {
        writeln!(report, "function {start:#07x}").unwrap();
        for function in &view.functions_at(start) {
            for key in [
                "gameboy.selects_bank",
                "gameboy.far_call",
                "gameboy.calls_through",
            ] {
                if let Some(value) = function.query_metadata(key) {
                    writeln!(report, "  {key}: {}", describe(&value)).unwrap();
                }
            }
        }
        for line in llil {
            writeln!(report, "  {line}").unwrap();
        }
        for function in &view.functions_at(start) {
            let mut tags: Vec<_> = function
                .tags()
                .iter()
                .map(|t| format!("  tag {:#07x}: {}", t.addr, t.tag.data()))
                .collect();
            tags.sort();
            for tag in tags {
                writeln!(report, "{tag}").unwrap();
            }
        }
    }

    view.file().close();
    insta::assert_snapshot!(report);
}

fn main() {
    common::run(&[(
        "helpers_are_followed_as_snapshot",
        helpers_are_followed_as_snapshot,
    )]);
}
