//! Binary view for Game Boy ROM images.

use binaryninja::architecture::{ArchitectureExt, CoreArchitecture};
use binaryninja::binary_view::{
    BinaryView, BinaryViewBase, CustomBinaryView, CustomBinaryViewType,
};
use binaryninja::section::{SectionBuilder, Semantics};
use binaryninja::segment::{SegmentBuilder, SegmentFlags};
use binaryninja::symbol::{SymbolBuilder, SymbolType};
use binaryninja::types::Type;
use binaryninja::Endianness;

use crate::arch::ARCH_NAME;
use crate::hardware::{
    bank_addresses, bank_at, BANK_SIZE, INTERRUPT_HANDLERS, IO_REGISTERS, RAM_REGIONS, START_ADDR,
};

const ROM_SIG_OFFSET: u64 = 0x104;
const ROM_SIG: [u8; 0x30] = [
    0xCE, 0xED, 0x66, 0x66, 0xCC, 0x0D, 0x00, 0x0B, 0x03, 0x73, 0x00, 0x83, 0x00, 0x0C, 0x00, 0x0D,
    0x00, 0x08, 0x11, 0x1F, 0x88, 0x89, 0x00, 0x0E, 0xDC, 0xCC, 0x6E, 0xE6, 0xDD, 0xDD, 0xD9, 0x99,
    0xBB, 0xBB, 0x67, 0x63, 0x6E, 0x0E, 0xEC, 0xCC, 0xDD, 0xDC, 0x99, 0x9F, 0xBB, 0xB9, 0x33, 0x3E,
];
const HDR_OFFSET: u64 = 0x134;
const HDR_SIZE: usize = 0x1C;

pub struct GameboyRomViewType;

impl CustomBinaryViewType for GameboyRomViewType {
    type CustomBinaryView = GameboyRomView;
    // Same names as the Python plugin so existing databases keep opening.
    const NAME: &'static str = "Gameboy Bank 0";
    const LONG_NAME: &'static str = "Gameboy ROM (bank 0)";

    fn create_binary_view(&self, data: &BinaryView) -> Result<GameboyRomView, ()> {
        // Every ROM has at least two banks; a partial last bank still counts.
        let banks = data.len().div_ceil(BANK_SIZE).max(2);
        Ok(GameboyRomView { banks })
    }

    fn is_valid_for(&self, data: &BinaryView) -> bool {
        data.read_vec(ROM_SIG_OFFSET, ROM_SIG.len()) == ROM_SIG
            && data.read_vec(HDR_OFFSET, HDR_SIZE).len() == HDR_SIZE
    }
}

pub struct GameboyRomView {
    /// The number of ROM banks in the file.
    banks: u64,
}

impl BinaryViewBase for GameboyRomView {
    fn offset_valid(&self, offset: u64) -> bool {
        bank_at(offset).is_some_and(|bank| bank < self.banks)
    }

    fn start(&self) -> u64 {
        0
    }

    fn len(&self) -> u64 {
        // The CPU address space, and every bank mapped above it
        bank_addresses(self.banks - 1).end.max(0x10000)
    }

    fn executable(&self) -> bool {
        true
    }

    fn entry_point(&self) -> u64 {
        START_ADDR
    }

    fn default_endianness(&self) -> Endianness {
        Endianness::LittleEndian
    }

    // Should match the architecture's address size (2), but that breaks
    // synthetic builtins when the ROM mapping uses the whole memory, so it stays 8.
    fn address_size(&self) -> usize {
        8
    }
}

impl CustomBinaryView for GameboyRomView {
    fn initialize(&mut self, view: &BinaryView) -> bool {
        let Some(platform) =
            CoreArchitecture::by_name(ARCH_NAME).and_then(|arch| arch.standalone_platform())
        else {
            tracing::error!("{ARCH_NAME} architecture is not registered");
            return false;
        };
        view.set_default_platform(&platform);

        let header_len = view
            .parent_view()
            .map(|parent| parent.read_vec(HDR_OFFSET, HDR_SIZE).len());
        if header_len != Some(HDR_SIZE) {
            tracing::error!("ROM header is truncated");
            return false;
        }

        let rom_flags = SegmentFlags::new().readable(true).executable(true);
        // ROM is not marked as code because linear sweep picks up too much data
        for bank in 0..self.banks {
            let addresses = bank_addresses(bank);
            let file = bank * BANK_SIZE..(bank + 1) * BANK_SIZE;
            view.add_segment(
                SegmentBuilder::new(addresses.clone())
                    .parent_backing(file)
                    .flags(rom_flags)
                    .is_auto(true),
            );
            let name = if bank == 0 {
                "ROM0".to_string()
            } else {
                format!("ROMX_{bank:02X}")
            };
            view.add_section(
                SectionBuilder::new(name, addresses)
                    .semantics(Semantics::DefaultSection)
                    .is_auto(true),
            );
        }

        let ram_flags = SegmentFlags::new()
            .readable(true)
            .writable(true)
            .executable(true);
        for (_, address, length) in RAM_REGIONS {
            view.add_segment(
                SegmentBuilder::new(address..address + length)
                    .flags(ram_flags)
                    .is_auto(true),
            );
        }

        let byte = Type::int(1, true);
        for (address, name) in IO_REGISTERS {
            let symbol = SymbolBuilder::new(SymbolType::Data, name, address).create();
            view.define_auto_symbol_with_type(&symbol, &platform, &*byte);
        }

        view.define_auto_symbol(
            &SymbolBuilder::new(SymbolType::Function, "_start", START_ADDR).create(),
        );
        view.add_entry_point(START_ADDR);
        // Workaround to disable linear sweep
        view.add_section(
            SectionBuilder::new("entrypoint".into(), START_ADDR..START_ADDR + 8)
                .semantics(Semantics::ReadOnlyCode)
                .is_auto(false),
        );

        for (name, address) in INTERRUPT_HANDLERS {
            view.define_auto_symbol(
                &SymbolBuilder::new(SymbolType::Function, name, address).create(),
            );
            view.add_entry_point(address);
        }

        true
    }
}
