//! Game Boy hardware facts: the memory map, IO registers and interrupt vectors.

use std::ops::Range;

/// Where execution starts after the boot ROM.
pub const START_ADDR: u64 = 0x100;
/// The cartridge header, after the entry point; the code after it usually starts at its end.
pub const HEADER_START: u64 = 0x104;
pub const HEADER_END: u64 = 0x150;
/// The end of the RST and interrupt vectors; the last, joypad, is at 0x60.
pub const VECTORS_END: u64 = 0x68;

/// The size of a ROM bank.
pub const BANK_SIZE: u64 = 0x4000;
/// Where the CPU sees the switchable ROM bank.
pub const SWITCHABLE: Range<u64> = 0x4000..0x8000;

/// Where ROM bank `bank` is mapped in the view.
///
/// Banks 0 and 1 are at their CPU addresses. Every other bank gets its own copy of the
/// switchable region at `bank << 16 | 0x4000`, so the code in each bank has distinct addresses.
pub fn bank_addresses(bank: u64) -> Range<u64> {
    match bank {
        0 => 0..BANK_SIZE,
        1 => SWITCHABLE,
        _ => bank << 16 | SWITCHABLE.start..bank << 16 | SWITCHABLE.end,
    }
}

/// Resolves a 16-bit CPU address used by the code at view address `from` to a view address.
///
/// An address in the switchable region refers to the bank that `from` is in. Code in bank 0
/// (or in RAM) cannot know which bank is selected, so it gets bank 1.
pub fn resolve(from: u64, address: u64) -> u64 {
    if SWITCHABLE.contains(&address) {
        from & !0xFFFF | address
    } else {
        address
    }
}

/// The size of a constant pointer to view address `address`.
///
/// The architecture's addresses are 2 bytes, but banks 2 and above are mapped above 0xFFFF;
/// a 2-byte pointer to them is cut back to the bank 1 address when the LLIL is translated to
/// MLIL. Pointers into bank 0, bank 1 and RAM keep the architecture's size.
pub fn pointer_size(address: u64) -> usize {
    if address > 0xFFFF {
        4
    } else {
        2
    }
}

/// Whether the code at view address `address` is in bank 0 or RAM: memory that stays mapped
/// whichever bank is selected, so its references to the switchable region depend on the bank
/// selected at run time.
pub fn in_fixed_memory(address: u64) -> bool {
    address < SWITCHABLE.start || (SWITCHABLE.end..0x1_0000).contains(&address)
}

/// The ROM bank that a view address is in, if it is in one.
pub fn bank_at(address: u64) -> Option<u64> {
    let (bank, offset) = (address >> 16, address & 0xFFFF);
    match bank {
        0 if offset < BANK_SIZE => Some(0),
        0 if SWITCHABLE.contains(&offset) => Some(1),
        2.. if SWITCHABLE.contains(&offset) => Some(bank),
        _ => None,
    }
}

/// RAM and IO regions: (name, address, length).
pub const RAM_REGIONS: [(&str, u64, u64); 8] = [
    ("VRAM", 0x8000, 0x2000),
    ("RAM1", 0xA000, 0x2000),
    ("RAM0", 0xC000, 0x2000),
    ("ECHO", 0xE000, 0x1E00),
    ("OAM", 0xFE00, 0xA0),
    // Unusable RAM
    ("VOID", 0xFEA0, 0x60),
    ("IO", 0xFF00, 0x80),
    ("HRAM", 0xFF80, 0x80),
];

/// The interrupt enable register.
pub const IE: u64 = 0xFFFF;
/// The interrupts in IE: bits 0-4, for `VBlank`, LCD, timer, serial and joypad.
pub const INTERRUPTS: u64 = 0x1F;

/// The vector of the interrupt with bit `bit` in IE.
pub const fn interrupt_vector(bit: u32) -> u64 {
    0x40 + 8 * bit as u64
}

/// RST and interrupt vectors: (name, address).
pub const INTERRUPT_HANDLERS: [(&str, u64); 13] = [
    ("isr_usr0", 0x00),
    ("isr_usr1", 0x08),
    ("isr_usr2", 0x10),
    ("isr_usr3", 0x18),
    ("isr_usr4", 0x20),
    ("isr_usr5", 0x28),
    ("isr_usr6", 0x30),
    ("isr_usr7", 0x38),
    ("isr_vblank", 0x40),
    ("isr_lcd", 0x48),
    ("isr_timer", 0x50),
    ("isr_serial", 0x58),
    ("isr_joypad", 0x60),
];

/// Memory-mapped IO registers: (address, name).
pub const IO_REGISTERS: [(u64, &str); 76] = [
    (0xFF00, "P1"),
    (0xFF01, "SB"),
    (0xFF02, "SC"),
    (0xFF04, "DIV"),
    (0xFF05, "TIMA"),
    (0xFF06, "TMA"),
    (0xFF07, "TAC"),
    (0xFF0F, "IF"),
    (0xFF10, "NR10"),
    (0xFF11, "NR11"),
    (0xFF12, "NR12"),
    (0xFF13, "NR13"),
    (0xFF14, "NR14"),
    (0xFF16, "NR21"),
    (0xFF17, "NR22"),
    (0xFF18, "NR23"),
    (0xFF19, "NR24"),
    (0xFF1A, "NR30"),
    (0xFF1B, "NR31"),
    (0xFF1C, "NR32"),
    (0xFF1D, "NR33"),
    (0xFF1E, "NR34"),
    (0xFF20, "NR41"),
    (0xFF21, "NR42"),
    (0xFF22, "NR43"),
    (0xFF23, "NR44"),
    (0xFF24, "NR50"),
    (0xFF25, "NR51"),
    (0xFF26, "NR52"),
    (0xFF30, "WAV0"),
    (0xFF31, "WAV1"),
    (0xFF32, "WAV2"),
    (0xFF33, "WAV3"),
    (0xFF34, "WAV4"),
    (0xFF35, "WAV5"),
    (0xFF36, "WAV6"),
    (0xFF37, "WAV7"),
    (0xFF38, "WAV8"),
    (0xFF39, "WAV9"),
    (0xFF3A, "WAVA"),
    (0xFF3B, "WAVB"),
    (0xFF3C, "WAVC"),
    (0xFF3D, "WAVD"),
    (0xFF3E, "WAVE"),
    (0xFF3F, "WAVF"),
    (0xFF40, "LCDC"),
    (0xFF41, "STAT"),
    (0xFF42, "SCY"),
    (0xFF43, "SCX"),
    (0xFF44, "LY"),
    (0xFF45, "LYC"),
    (0xFF46, "DMA"),
    (0xFF47, "BGP"),
    (0xFF48, "OBP0"),
    (0xFF49, "OBP1"),
    (0xFF4A, "WY"),
    (0xFF4B, "WX"),
    (0xFF4C, "KEY0"),
    (0xFF4D, "KEY1"),
    (0xFF4F, "VBK"),
    (0xFF50, "BANK"),
    (0xFF51, "HDMA1"),
    (0xFF52, "HDMA2"),
    (0xFF53, "HDMA3"),
    (0xFF54, "HDMA4"),
    (0xFF55, "HDMA5"),
    (0xFF56, "RP"),
    (0xFF68, "BCPS"),
    (0xFF69, "BCPD"),
    (0xFF6A, "OCPS"),
    (0xFF6B, "OCPD"),
    (0xFF6C, "OPRI"),
    (0xFF70, "SVBK"),
    (0xFF76, "PCM12"),
    (0xFF77, "PCM34"),
    (0xFFFF, "IE"),
];

/// The flags of the IO registers whose bits are independent flags: (address, flags), with the
/// names of the masks in hardware.inc 6.0.0. Registers with multi-bit fields, like TAC, JOYP or
/// the palettes, are left out, and so are STAT's mode bits: a flag enum would show their values
/// as combinations of flags that do not exist.
pub const IO_REGISTER_FLAGS: [(u64, &[(&str, u64)]); 7] = [
    (
        0xFF02,
        &[("SC_START", 0x80), ("SC_SPEED", 0x02), ("SC_SOURCE", 0x01)],
    ),
    (
        0xFF0F,
        &[
            ("IF_JOYPAD", 0x10),
            ("IF_SERIAL", 0x08),
            ("IF_TIMER", 0x04),
            ("IF_STAT", 0x02),
            ("IF_VBLANK", 0x01),
        ],
    ),
    (
        0xFF26,
        &[
            ("AUDENA_ON", 0x80),
            ("AUDENA_CH4_ON", 0x08),
            ("AUDENA_CH3_ON", 0x04),
            ("AUDENA_CH2_ON", 0x02),
            ("AUDENA_CH1_ON", 0x01),
        ],
    ),
    (
        0xFF40,
        &[
            ("LCDC_ENABLE", 0x80),
            ("LCDC_WIN_MAP", 0x40),
            ("LCDC_WINDOW", 0x20),
            ("LCDC_BLOCKS", 0x10),
            ("LCDC_BG_MAP", 0x08),
            ("LCDC_OBJ_SIZE", 0x04),
            ("LCDC_OBJS", 0x02),
            ("LCDC_BG", 0x01),
        ],
    ),
    (
        0xFF41,
        &[
            ("STAT_LYC", 0x40),
            ("STAT_MODE_2", 0x20),
            ("STAT_MODE_1", 0x10),
            ("STAT_MODE_0", 0x08),
            ("STAT_LYC_EQ", 0x04),
        ],
    ),
    (0xFF4D, &[("SPD_DOUBLE", 0x80), ("SPD_PREPARE", 0x01)]),
    (
        0xFFFF,
        &[
            ("IE_JOYPAD", 0x10),
            ("IE_SERIAL", 0x08),
            ("IE_TIMER", 0x04),
            ("IE_STAT", 0x02),
            ("IE_VBLANK", 0x01),
        ],
    ),
];

/// The display name of a high memory address, as accessed by `LDH`.
pub fn io_register_name(addr: u64) -> String {
    if (0xFF80..=0xFFFE).contains(&addr) {
        return format!("HRAM_{:02X}", addr - 0xFF80);
    }
    match IO_REGISTERS.iter().find(|(a, _)| *a == addr) {
        Some((_, name)) => (*name).to_string(),
        // Should not happen, probably bad disassembly, but return something
        None => format!("UNK_{addr:04X}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn banks_have_distinct_addresses() {
        assert_eq!(bank_addresses(0), 0x0000..0x4000);
        assert_eq!(bank_addresses(1), 0x4000..0x8000);
        assert_eq!(bank_addresses(2), 0x2_4000..0x2_8000);
        assert_eq!(bank_addresses(0x1FF), 0x1FF_4000..0x1FF_8000);
        for bank in [0, 1, 2, 0x1FF] {
            let range = bank_addresses(bank);
            assert_eq!(bank_at(range.start), Some(bank));
            assert_eq!(bank_at(range.end - 1), Some(bank));
        }
    }

    #[test]
    fn switchable_addresses_resolve_to_the_current_bank() {
        assert_eq!(resolve(0x2_4100, 0x4010), 0x2_4010);
        assert_eq!(resolve(0x2_4100, 0x7FFF), 0x2_7FFF);
        // Bank 0, RAM and bank 1 itself all get bank 1
        assert_eq!(resolve(0x0150, 0x4010), 0x4010);
        assert_eq!(resolve(0xC000, 0x4010), 0x4010);
        assert_eq!(resolve(0x4100, 0x4010), 0x4010);
        // Outside the switchable region nothing changes
        assert_eq!(resolve(0x2_4100, 0x0150), 0x0150);
        assert_eq!(resolve(0x2_4100, 0xC000), 0xC000);
    }

    #[test]
    fn bank_0_and_ram_are_fixed_memory() {
        assert!(in_fixed_memory(0x0150));
        assert!(in_fixed_memory(0xC000));
        assert!(in_fixed_memory(0xFF80));
        assert!(!in_fixed_memory(0x4000));
        assert!(!in_fixed_memory(0x2_4000));
    }

    #[test]
    fn pointers_above_the_cpu_address_space_are_wider() {
        assert_eq!(pointer_size(0x4010), 2);
        assert_eq!(pointer_size(0xFFFF), 2);
        assert_eq!(pointer_size(0x2_4010), 4);
    }

    #[test]
    fn addresses_outside_rom_have_no_bank() {
        for address in [0x8000, 0xFFFF, 0x1_4000, 0x2_0000, 0x2_8000] {
            assert_eq!(bank_at(address), None, "{address:#x}");
        }
    }

    #[test]
    fn io_register_flags_are_distinct_bits_of_named_registers() {
        for (address, flags) in IO_REGISTER_FLAGS {
            assert!(IO_REGISTERS.iter().any(|(a, _)| *a == address));
            let mut seen = 0;
            for (_, bit) in flags {
                assert_eq!(bit.count_ones(), 1);
                assert_eq!(seen & bit, 0);
                seen |= bit;
            }
        }
    }

    #[test]
    fn interrupt_vectors_follow_the_ie_bits() {
        let names: Vec<_> = (0..5)
            .map(|bit| {
                let vector = interrupt_vector(bit);
                INTERRUPT_HANDLERS
                    .iter()
                    .find(|(_, a)| *a == vector)
                    .unwrap()
                    .0
            })
            .collect();
        assert_eq!(
            names,
            [
                "isr_vblank",
                "isr_lcd",
                "isr_timer",
                "isr_serial",
                "isr_joypad"
            ]
        );
    }

    #[test]
    fn io_registers_are_named() {
        assert_eq!(io_register_name(0xFF40), "LCDC");
        assert_eq!(io_register_name(0xFFFF), "IE");
    }

    #[test]
    fn high_ram_is_named_by_offset() {
        assert_eq!(io_register_name(0xFF80), "HRAM_00");
        assert_eq!(io_register_name(0xFFFE), "HRAM_7E");
    }

    #[test]
    fn unmapped_io_addresses_are_unknown() {
        assert_eq!(io_register_name(0xFF03), "UNK_FF03");
    }

    #[test]
    fn io_register_table_is_sorted_without_duplicates() {
        assert!(IO_REGISTERS.windows(2).all(|w| w[0].0 < w[1].0));
    }
}
