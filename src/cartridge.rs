//! The cartridge header and the bank controllers (MBCs) it names, as described by Pan Docs.

use std::ops::Range;

/// The header after the entry point: from the logo to the global checksum.
pub const HEADER: Range<u64> = 0x104..0x150;

/// How a header field is typed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Byte,
    Bytes(u64),
    Text(u64),
}

/// The fields of [`HEADER`], in order: (name, type).
///
/// Bytes 0x13F-0x142 were part of the title before the manufacturer code, and 0x143 before the
/// CGB flag, so on older ROMs the title runs on into `cgb_flag`.
pub const HEADER_FIELDS: [(&str, Field); 14] = [
    ("logo", Field::Bytes(0x30)),
    ("title", Field::Text(11)),
    ("manufacturer_code", Field::Text(4)),
    ("cgb_flag", Field::Byte),
    ("new_licensee_code", Field::Text(2)),
    ("sgb_flag", Field::Byte),
    ("cartridge_type", Field::Byte),
    ("rom_size", Field::Byte),
    ("ram_size", Field::Byte),
    ("destination_code", Field::Byte),
    ("old_licensee_code", Field::Byte),
    ("mask_rom_version", Field::Byte),
    ("header_checksum", Field::Byte),
    // Big-endian
    ("global_checksum", Field::Bytes(2)),
];

/// Where the header checksum is in the ROM, and the bytes it covers.
pub const HEADER_CHECKSUM: usize = 0x14D;
const HEADER_CHECKSUMMED: Range<usize> = 0x134..0x14D;
/// Where the global checksum is in the ROM: 2 bytes, big-endian.
pub const GLOBAL_CHECKSUM: usize = 0x14E;

/// The header checksum of `rom`, which the boot ROM checks, or `None` if the header is
/// truncated.
pub fn header_checksum(rom: &[u8]) -> Option<u8> {
    let bytes = rom.get(HEADER_CHECKSUMMED)?;
    Some(
        bytes
            .iter()
            .fold(0u8, |sum, &b| sum.wrapping_sub(b).wrapping_sub(1)),
    )
}

/// The global checksum of `rom`: the sum of every byte except the checksum itself. Nothing
/// checks it on hardware.
pub fn global_checksum(rom: &[u8]) -> u16 {
    let checksum = GLOBAL_CHECKSUM..GLOBAL_CHECKSUM + 2;
    rom.iter()
        .enumerate()
        .filter(|(i, _)| !checksum.contains(i))
        .fold(0u16, |sum, (_, &b)| sum.wrapping_add(u16::from(b)))
}

/// Where the cartridge type is in the header.
pub const CARTRIDGE_TYPE: u64 = 0x147;
/// Where the ROM size is in the header.
pub const ROM_SIZE: u64 = 0x148;

/// The memory bank controllers whose ROM bank selection is modelled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mbc {
    /// No controller: the whole 32 KiB ROM is always mapped.
    None,
    Mbc1,
    /// MBC1 on a cartridge of 1 MiB or more, where 0x4000-0x5FFF holds bits 5 and 6 of the ROM
    /// bank. The mode register at 0x6000-0x7FFF does not change the bank at 0x4000-0x7FFF.
    LargeMbc1,
    Mbc2,
    Mbc3,
    Mbc5,
    /// MBC7, which has the same ROM bank register as MBC5 without its ninth bit.
    Mbc7,
    /// Hudson Soft's HuC-1.
    HuC1,
    /// Hudson Soft's HuC-3.
    HuC3,
    /// The Game Boy Camera's controller.
    Camera,
}

impl Mbc {
    /// The controller named by the cartridge type byte, if its banking is modelled.
    pub fn from_cartridge_type(cartridge_type: u8) -> Option<Self> {
        match cartridge_type {
            0x00 | 0x08 | 0x09 => Some(Self::None),
            0x01..=0x03 => Some(Self::Mbc1),
            0x05 | 0x06 => Some(Self::Mbc2),
            0x0F..=0x13 => Some(Self::Mbc3),
            0x19..=0x1E => Some(Self::Mbc5),
            0x22 => Some(Self::Mbc7),
            0xFC => Some(Self::Camera),
            0xFE => Some(Self::HuC3),
            0xFF => Some(Self::HuC1),
            // MMM01, MBC6 and TAMA5
            _ => None,
        }
    }

    /// An address whose writes select the ROM bank, for a value whose address is not known,
    /// such as one a helper routine writes. For MBC5 it is the register of the low 8 bits.
    pub fn bank_register(self) -> Option<u64> {
        match self {
            Self::None => None,
            Self::Mbc1
            | Self::LargeMbc1
            | Self::Mbc3
            | Self::Mbc5
            | Self::Mbc7
            | Self::HuC1
            | Self::HuC3
            | Self::Camera => Some(0x2000),
            Self::Mbc2 => Some(0x2100),
        }
    }

    /// The ROM bank selected by writing `value` to `address`, given the `current` bank.
    /// `None` if the write does not select a ROM bank.
    pub fn select_bank(self, address: u64, value: u8, current: u64) -> Option<u64> {
        let value = u64::from(value);
        // Most controllers turn bank 0 into bank 1, as bank 0 is always mapped at 0x0000
        let not_zero = |bank| if bank == 0 { 1 } else { bank };
        match self {
            Self::None => None,
            Self::Mbc1 => (0x2000..0x4000)
                .contains(&address)
                .then(|| not_zero(value & 0x1F)),
            // Bank 0 becomes bank 1 on the low 5 bits alone, so 0x20, 0x40 and 0x60 become
            // 0x21, 0x41 and 0x61
            Self::LargeMbc1 => match address {
                0x2000..0x4000 => Some(current & 0x60 | not_zero(value & 0x1F)),
                0x4000..0x6000 => Some((value & 3) << 5 | not_zero(current & 0x1F)),
                _ => None,
            },
            // Bit 8 of the address tells the ROM bank register from RAM enable
            Self::Mbc2 => {
                (address < 0x4000 && address & 0x100 != 0).then(|| not_zero(value & 0x0F))
            }
            Self::Mbc3 => (0x2000..0x4000)
                .contains(&address)
                .then(|| not_zero(value & 0x7F)),
            // Bank 0 can be selected; 0x3000-0x3FFF holds bit 8 of the bank number
            Self::Mbc5 => match address {
                0x2000..0x3000 => Some(current & 0x100 | value),
                0x3000..0x4000 => Some(current & 0xFF | (value & 1) << 8),
                _ => None,
            },
            // Bank 0 can be selected. Pan Docs gives HuC-1 "at least 6 bits", and does not say
            // what writing 0 does to it or to MBC7, so they are taken as written.
            Self::HuC1 | Self::Camera => {
                (0x2000..0x4000).contains(&address).then_some(value & 0x3F)
            }
            Self::Mbc7 | Self::HuC3 => (0x2000..0x4000).contains(&address).then_some(value & 0x7F),
        }
    }
}

/// The number of ROM banks given by the ROM size byte, if it is a known size.
///
/// Pan Docs lists 0x52-0x54 as unofficial sizes that no known cartridge uses, so they are left
/// out.
pub fn rom_banks(rom_size: u8) -> Option<u64> {
    (rom_size <= 8).then(|| 2 << rom_size)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURE: &[u8] = include_bytes!("../tests/fixtures/test1.gb");

    #[test]
    fn header_fields_cover_the_header() {
        let size: u64 = HEADER_FIELDS
            .iter()
            .map(|(_, field)| match field {
                Field::Byte => 1,
                Field::Bytes(n) | Field::Text(n) => *n,
            })
            .sum();
        assert_eq!(HEADER.start + size, HEADER.end);
    }

    #[test]
    fn checksums_match_the_ones_gbdk_wrote() {
        assert_eq!(header_checksum(FIXTURE), Some(0x53));
        assert_eq!(FIXTURE[HEADER_CHECKSUM], 0x53);
        assert_eq!(global_checksum(FIXTURE), 0x8AC5);
    }

    #[test]
    fn header_checksum_of_a_blank_header() {
        // 25 bytes, each subtracting 1
        assert_eq!(header_checksum(&[0; 0x150]), Some(0xE7));
        assert_eq!(header_checksum(&[0; 0x14C]), None);
    }

    #[test]
    fn cartridge_types_name_their_controller() {
        assert_eq!(Mbc::from_cartridge_type(0x00), Some(Mbc::None));
        assert_eq!(Mbc::from_cartridge_type(0x03), Some(Mbc::Mbc1));
        assert_eq!(Mbc::from_cartridge_type(0x06), Some(Mbc::Mbc2));
        assert_eq!(Mbc::from_cartridge_type(0x10), Some(Mbc::Mbc3));
        assert_eq!(Mbc::from_cartridge_type(0x1B), Some(Mbc::Mbc5));
        assert_eq!(Mbc::from_cartridge_type(0x0B), None); // MMM01
        assert_eq!(Mbc::from_cartridge_type(0x22), Some(Mbc::Mbc7));
        assert_eq!(Mbc::from_cartridge_type(0xFC), Some(Mbc::Camera));
        assert_eq!(Mbc::from_cartridge_type(0xFD), None); // TAMA5
        assert_eq!(Mbc::from_cartridge_type(0xFE), Some(Mbc::HuC3));
        assert_eq!(Mbc::from_cartridge_type(0xFF), Some(Mbc::HuC1));
    }

    #[test]
    fn rom_size_gives_the_bank_count() {
        assert_eq!(rom_banks(0x00), Some(2));
        assert_eq!(rom_banks(0x05), Some(64));
        assert_eq!(rom_banks(0x08), Some(512));
        assert_eq!(rom_banks(0x09), None);
        assert_eq!(rom_banks(0x52), None);
    }

    #[test]
    fn mbc1_selects_five_bits_and_never_bank_zero() {
        assert_eq!(Mbc::Mbc1.select_bank(0x2000, 0x05, 1), Some(5));
        assert_eq!(Mbc::Mbc1.select_bank(0x3FFF, 0x25, 1), Some(5));
        assert_eq!(Mbc::Mbc1.select_bank(0x2000, 0x00, 5), Some(1));
        assert_eq!(Mbc::Mbc1.select_bank(0x1FFF, 0x05, 1), None); // RAM enable
        assert_eq!(Mbc::Mbc1.select_bank(0x4000, 0x01, 1), None); // RAM bank
    }

    #[test]
    fn large_mbc1_selects_upper_bits_at_0x4000() {
        let mbc = Mbc::LargeMbc1;
        assert_eq!(mbc.select_bank(0x4000, 0x01, 0x02), Some(0x22));
        assert_eq!(mbc.select_bank(0x5FFF, 0x07, 0x02), Some(0x62));
        assert_eq!(mbc.select_bank(0x2000, 0x05, 0x41), Some(0x45));
        assert_eq!(mbc.select_bank(0x2000, 0x00, 0x41), Some(0x41));
        assert_eq!(mbc.select_bank(0x2000, 0x20, 0x01), Some(0x01));
        assert_eq!(mbc.select_bank(0x6000, 0x01, 0x01), None); // mode
    }

    #[test]
    fn mbc2_uses_address_bit_8() {
        assert_eq!(Mbc::Mbc2.select_bank(0x2100, 0x03, 1), Some(3));
        assert_eq!(Mbc::Mbc2.select_bank(0x0100, 0x13, 1), Some(3));
        assert_eq!(Mbc::Mbc2.select_bank(0x2100, 0x00, 3), Some(1));
        assert_eq!(Mbc::Mbc2.select_bank(0x2000, 0x03, 1), None); // RAM enable
    }

    #[test]
    fn mbc3_selects_seven_bits_and_never_bank_zero() {
        assert_eq!(Mbc::Mbc3.select_bank(0x2000, 0x7F, 1), Some(0x7F));
        assert_eq!(Mbc::Mbc3.select_bank(0x2000, 0x80, 1), Some(1));
    }

    #[test]
    fn huc1_and_camera_select_six_bits_including_bank_zero() {
        for mbc in [Mbc::HuC1, Mbc::Camera] {
            assert_eq!(mbc.select_bank(0x2000, 0x3F, 1), Some(0x3F));
            assert_eq!(mbc.select_bank(0x3FFF, 0x41, 1), Some(1));
            assert_eq!(mbc.select_bank(0x2000, 0x00, 5), Some(0));
            assert_eq!(mbc.select_bank(0x4000, 0x01, 1), None); // RAM bank
        }
    }

    #[test]
    fn mbc7_and_huc3_select_seven_bits_including_bank_zero() {
        for mbc in [Mbc::Mbc7, Mbc::HuC3] {
            assert_eq!(mbc.select_bank(0x2000, 0x7F, 1), Some(0x7F));
            assert_eq!(mbc.select_bank(0x3FFF, 0x81, 1), Some(1));
            assert_eq!(mbc.select_bank(0x2000, 0x00, 5), Some(0));
            assert_eq!(mbc.select_bank(0x4000, 0x01, 1), None);
        }
    }

    #[test]
    fn mbc5_selects_nine_bits_including_bank_zero() {
        assert_eq!(Mbc::Mbc5.select_bank(0x2000, 0x00, 1), Some(0));
        assert_eq!(Mbc::Mbc5.select_bank(0x2000, 0x42, 0x100), Some(0x142));
        assert_eq!(Mbc::Mbc5.select_bank(0x3000, 0x01, 0x42), Some(0x142));
        assert_eq!(Mbc::Mbc5.select_bank(0x3000, 0x00, 0x142), Some(0x42));
        assert_eq!(Mbc::Mbc5.select_bank(0x4000, 0x01, 1), None);
    }

    #[test]
    fn rom_only_cartridges_have_no_bank_register() {
        assert_eq!(Mbc::None.select_bank(0x2000, 0x02, 1), None);
    }
}
