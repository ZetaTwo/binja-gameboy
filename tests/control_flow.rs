//! Control flow and instruction lengths in the context of whole functions: each case is
//! analyzed as a function, so a wrong length or a missing branch shows up as missing or
//! misread code after it.

mod common;

fn control_flow_is_analyzed_as_snapshot() {
    let cases: Vec<(&str, Vec<u8>)> = vec![
        // ret nz; ld a, 1; ret
        ("ret nz", vec![0xC0, 0x3E, 0x01, 0xC9]),
        // ret c; ld a, 2; ret
        ("ret c", vec![0xD8, 0x3E, 0x02, 0xC9]),
        ("reti", vec![0xD9]),
        // ld hl, 0x0300; jp hl
        ("jp hl", vec![0x21, 0x00, 0x03, 0xE9]),
        // ldh (c), a; ld a, 3; ret
        ("ldh (c), a", vec![0xE2, 0x3E, 0x03, 0xC9]),
        // ldh a, (c); ld b, 4; ret
        ("ldh a, (c)", vec![0xF2, 0x06, 0x04, 0xC9]),
        // stop; ld a, 5; ret
        ("stop", vec![0x10, 0x00, 0x3E, 0x05, 0xC9]),
        // call nz, 0x0300; ld a, 6; ret
        ("call nz", vec![0xC4, 0x00, 0x03, 0x3E, 0x06, 0xC9]),
        // ld a, 7; jr z, +1; inc a; ret
        ("jr z", vec![0x3E, 0x07, 0x28, 0x01, 0x3C, 0xC9]),
        // ei; halt; ret
        ("ei; halt", vec![0xFB, 0x76, 0xC9]),
    ];

    let report = common::analyze_cases("control_flow.gb", &cases);

    insta::assert_snapshot!(report);
}

fn main() {
    common::run(&[(
        "control_flow_is_analyzed_as_snapshot",
        control_flow_is_analyzed_as_snapshot,
    )]);
}
