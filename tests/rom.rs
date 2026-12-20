//! Loads a real ROM and snapshots the view layout and the analyzed LLIL.
//!
//! `fixtures/test1.gb` is built from `test/test1` with GBDK-2020 (`make` in that directory).
//! The LLIL depends on Binary Ninja's analysis, so a core update can change this snapshot too.

mod common;

use std::fmt::Write;
use std::path::Path;

use binaryninja::binary_view::{BinaryView, BinaryViewBase, BinaryViewType};
use binaryninja::file_metadata::FileMetadata;

const ROM: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/test1.gb");

fn rom_is_loaded_and_analyzed_as_snapshot() {
    let view = binaryninja::load(Path::new(ROM)).expect("failed to load the test ROM");
    let mut report = String::new();

    writeln!(report, "view: {}", view.view_type()).unwrap();
    writeln!(report, "entry: {:#x}", view.entry_point()).unwrap();
    for segment in &view.segments() {
        let range = segment.address_range();
        writeln!(
            report,
            "segment {:#06x}..{:#06x} r={} w={} x={}",
            range.start,
            range.end,
            segment.readable(),
            segment.writable(),
            segment.executable()
        )
        .unwrap();
    }
    let mut sections: Vec<String> = view
        .sections()
        .iter()
        .map(|s| {
            let range = s.address_range();
            format!(
                "section {} {:#06x}..{:#06x} {:?}",
                s.name().to_string_lossy(),
                range.start,
                range.end,
                s.semantics()
            )
        })
        .collect();
    sections.sort();
    for section in sections {
        writeln!(report, "{section}").unwrap();
    }
    let mut symbols: Vec<(u64, String)> = view
        .symbols()
        .iter()
        .map(|s| {
            (
                s.address(),
                format!("{} {:?}", s.raw_name().to_string_lossy(), s.sym_type()),
            )
        })
        .collect();
    symbols.sort();
    for (address, symbol) in symbols {
        writeln!(report, "symbol {address:#06x} {symbol}").unwrap();
    }

    // Only the variables the view defines: analysis finds others, which change with the core
    let mut data_variables: Vec<(u64, String)> = view
        .data_variables()
        .iter()
        .filter(|var| var.address < 0x1_0000 && view.symbol_by_address(var.address).is_some())
        .map(|var| (var.address, var.ty.contents.to_string()))
        .collect();
    data_variables.sort();
    for (address, ty) in data_variables {
        writeln!(report, "data {address:#06x} {ty}").unwrap();
    }
    let header = view
        .type_by_name("cartridge_header")
        .and_then(|ty| ty.get_structure())
        .expect("the header type is defined");
    for member in header.members() {
        writeln!(
            report,
            "header {:#05x} {} {}",
            member.offset, member.ty.contents, member.name
        )
        .unwrap();
    }

    for (start, lines) in common::function_llil(&view) {
        writeln!(report, "\nfunction {start:#06x}").unwrap();
        for line in lines {
            writeln!(report, "  {line}").unwrap();
        }
    }

    view.file().close();
    insta::assert_snapshot!(report);
}

/// A three-bank ROM without the Nintendo logo, as unlicensed cartridges have, and with nonsense
/// in the header: an unknown cartridge type and ROM size, and a wrong header checksum.
fn build_rom_without_logo() -> Vec<u8> {
    let mut rom = vec![0; 3 * 0x4000];
    rom[0x147] = 0xEE; // cartridge type
    rom[0x148] = 0xFF; // ROM size
    rom[0x14D] = 0x12; // header checksum
    rom[0x100..0x104].copy_from_slice(&[0x00, 0xC3, 0x50, 0x01]); // nop; jp 0x0150
    rom[0x150..0x155].copy_from_slice(&[0xCD, 0x00, 0x02, 0x18, 0xFE]); // call 0x0200; jr 0x0153
    rom[0x200..0x203].copy_from_slice(&[0x3E, 0x01, 0xC9]); // ld a, 1; ret
    rom
}

fn rom_without_logo_opens_on_request_as_snapshot() {
    let file = FileMetadata::new();
    let raw = BinaryView::from_data(&file, &build_rom_without_logo());
    let view_type = BinaryViewType::by_name("Gameboy ROM").expect("view type not registered");
    let mut report = String::new();

    let mut offered: Vec<_> = BinaryViewType::valid_types_for_data(&raw)
        .iter()
        .map(|t| t.name())
        .collect();
    offered.sort();
    writeln!(report, "offered: {offered:?}").unwrap();
    writeln!(report, "force loadable: {}", view_type.is_force_loadable()).unwrap();

    let view = view_type
        .create(&raw)
        .expect("failed to open as Gameboy ROM");
    view.update_analysis_and_wait();
    writeln!(report, "view: {}", view.view_type()).unwrap();
    for segment in &view.segments() {
        let range = segment.address_range();
        writeln!(report, "segment {:#07x}..{:#07x}", range.start, range.end).unwrap();
    }
    let mut functions: Vec<_> = view.functions().iter().map(|f| f.start()).collect();
    functions.sort_unstable();
    writeln!(report, "functions: {functions:#x?}").unwrap();

    view.file().close();
    file.close();
    insta::assert_snapshot!(report);
}

fn main() {
    common::run(&[
        (
            "rom_is_loaded_and_analyzed_as_snapshot",
            rom_is_loaded_and_analyzed_as_snapshot,
        ),
        (
            "rom_without_logo_opens_on_request_as_snapshot",
            rom_without_logo_opens_on_request_as_snapshot,
        ),
    ]);
}
