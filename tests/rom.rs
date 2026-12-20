//! Loads a real ROM and snapshots the view layout and the analyzed LLIL.
//!
//! `fixtures/test1.gb` is built from `test/test1` with GBDK-2020 (`make` in that directory).
//! The LLIL depends on Binary Ninja's analysis, so a core update can change this snapshot too.

mod common;

use std::fmt::Write;
use std::path::Path;

use binaryninja::binary_view::BinaryViewBase;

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

fn main() {
    common::run(&[(
        "rom_is_loaded_and_analyzed_as_snapshot",
        rom_is_loaded_and_analyzed_as_snapshot,
    )]);
}
