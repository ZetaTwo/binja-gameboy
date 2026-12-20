//! Calls to routines that jump through a table of addresses right after the call: the call does
//! not return to the table, and the table's targets are code. Routines that jump elsewhere, or
//! that return past data after the call, are not dispatchers.

mod common;

use std::fmt::Write;

/// The SML3 dispatcher: add a, a; pop hl; ld e, a; ld d, 0; add hl, de; ld e, (hl); inc hl;
/// ld d, (hl); ld h, d; ld l, e; jp (hl)
const DISPATCHER: [u8; 12] = [
    0x87, 0xE1, 0x5F, 0x16, 0x00, 0x19, 0x5E, 0x23, 0x56, 0x62, 0x6B, 0xE9,
];

/// The Link's Awakening dispatcher: ld e, a; ld d, 0; sla e; rl d; pop hl; add hl, de;
/// ld e, (hl); inc hl; ld d, (hl); push de; pop hl; jp (hl)
const DISPATCHER_PUSH_POP: [u8; 15] = [
    0x5F, 0x16, 0x00, 0xCB, 0x23, 0xCB, 0x12, 0xE1, 0x19, 0x5E, 0x23, 0x56, 0xD5, 0xE1, 0xE9,
];

fn put(rom: &mut [u8], address: usize, code: &[u8]) {
    rom[address..address + code.len()].copy_from_slice(code);
}

fn build_rom() -> Vec<u8> {
    let mut rom = common::rom_with_header(0x8000);
    rom[0x100..0x103].copy_from_slice(&[0xC3, 0x50, 0x01]); // jp 0x0150
    #[rustfmt::skip]
    put(&mut rom, 0x150, &[
        0xCD, 0x00, 0x10, // call 0x1000
        0xCD, 0x00, 0x11, // call 0x1100
        0xCD, 0x00, 0x12, // call 0x1200
        0xCD, 0x00, 0x13, // call 0x1300
        0xCD, 0x00, 0x14, // call 0x1400
        0x18, 0xFE,       // jr $
    ]);
    put(&mut rom, 0x00, &[0xC3, 0x00, 0x21]); // rst $00: jp 0x2100
    put(&mut rom, 0x28, &DISPATCHER);
    put(&mut rom, 0x2100, &DISPATCHER_PUSH_POP);

    // rst $28 with a table that ends where its first target starts
    #[rustfmt::skip]
    put(&mut rom, 0x1000, &[
        0xFA, 0x00, 0xC0, // ld a, (0xC000)
        0xEF,             // rst $28
        0x08, 0x10, 0x0C, 0x10, // dw 0x1008, 0x100C
        0x3E, 0x01, 0xC9, // 0x1008: ld a, 1; ret
        0x00,
        0x3E, 0x02, 0xC9, // 0x100C: ld a, 2; ret
    ]);
    // rst $00 to a dispatcher elsewhere, with a table that ends at an address outside ROM
    #[rustfmt::skip]
    put(&mut rom, 0x1100, &[
        0xFA, 0x00, 0xC0, // ld a, (0xC000)
        0xC7,             // rst $00
        0x10, 0x11, 0x14, 0x11, 0x23, 0xC1, // dw 0x1110, 0x1114, 0xC123
    ]);
    put(&mut rom, 0x1110, &[0x3E, 0x03, 0xC9]); // ld a, 3; ret
    put(&mut rom, 0x1114, &[0x3E, 0x04, 0xC9]); // ld a, 4; ret
                                                // A plain call to the dispatcher
    #[rustfmt::skip]
    put(&mut rom, 0x1200, &[
        0xFA, 0x00, 0xC0, // ld a, (0xC000)
        0xCD, 0x28, 0x00, // call 0x0028
        0x0A, 0x12, 0x0D, 0x12, // dw 0x120A, 0x120D
        0x3E, 0x05, 0xC9, // 0x120A: ld a, 5; ret
        0x3E, 0x06, 0xC9, // 0x120D: ld a, 6; ret
    ]);

    // Not dispatchers. A jump to an address read from (hl), which may return:
    // ld a, (hl+); ld h, (hl); ld l, a; jp (hl)
    put(&mut rom, 0x2200, &[0x2A, 0x66, 0x6F, 0xE9]);
    put(&mut rom, 0x1300, &[0xCD, 0x00, 0x22, 0x3E, 0x07, 0xC9]); // call 0x2200; ld a, 7; ret
                                                                  // A routine that returns past two bytes of data after the call:
                                                                  // pop hl; inc hl; inc hl; push hl; ret
    put(&mut rom, 0x2300, &[0xE1, 0x23, 0x23, 0xE5, 0xC9]);
    #[rustfmt::skip]
    put(&mut rom, 0x1400, &[
        0xCD, 0x00, 0x23, // call 0x2300
        0x34, 0x12,       // dw 0x1234
        0x3E, 0x08, 0xC9, // ld a, 8; ret
    ]);
    rom
}

/// The analyzed functions with their LLIL, marked when they cannot return, and the data
/// variables in the callers' code.
fn report(name: &str, rom: &[u8]) -> String {
    let view = common::load_rom(name, rom);
    let mut report = String::new();
    for (start, lines) in common::function_llil(&view) {
        let function = view
            .function_at(&view.default_platform().unwrap(), start)
            .expect("listed functions exist");
        let returns = if function.can_return().contents {
            ""
        } else {
            " (does not return)"
        };
        writeln!(report, "function {start:#06x}{returns}").unwrap();
        for line in lines {
            writeln!(report, "  {line}").unwrap();
        }
    }
    let mut data_variables: Vec<(u64, String)> = view
        .data_variables()
        .iter()
        .filter(|var| (0x1000..0x2000).contains(&var.address))
        .map(|var| (var.address, var.ty.contents.to_string()))
        .collect();
    data_variables.sort();
    for (address, ty) in data_variables {
        writeln!(report, "data {address:#06x} {ty}").unwrap();
    }
    view.file().close();
    report
}

fn dispatch_tables_as_snapshot() {
    insta::assert_snapshot!(report("dispatch.gb", &build_rom()));
}

fn main() {
    common::run(&[("dispatch_tables_as_snapshot", dispatch_tables_as_snapshot)]);
}
