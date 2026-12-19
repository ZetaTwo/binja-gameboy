//! The cartridge header and the bank controllers (MBCs) it names, as described by Pan Docs.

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
    Mbc2,
    Mbc3,
    Mbc5,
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
            // MMM01, MBC6, MBC7, HuC1, HuC3, the camera and TAMA5
            _ => None,
        }
    }

    /// The ROM bank selected by writing `value` to `address`, given the `current` bank.
    /// `None` if the write does not select a ROM bank.
    ///
    /// The MBC1 bits written to 0x4000-0x5FFF, which select banks 0x20 and above on 1 MiB
    /// cartridges, are not modelled.
    pub fn select_bank(self, address: u64, value: u8, current: u64) -> Option<u64> {
        let value = u64::from(value);
        // Most controllers turn bank 0 into bank 1, as bank 0 is always mapped at 0x0000
        let not_zero = |bank| if bank == 0 { 1 } else { bank };
        match self {
            Self::None => None,
            Self::Mbc1 => (0x2000..0x4000)
                .contains(&address)
                .then(|| not_zero(value & 0x1F)),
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

    #[test]
    fn cartridge_types_name_their_controller() {
        assert_eq!(Mbc::from_cartridge_type(0x00), Some(Mbc::None));
        assert_eq!(Mbc::from_cartridge_type(0x03), Some(Mbc::Mbc1));
        assert_eq!(Mbc::from_cartridge_type(0x06), Some(Mbc::Mbc2));
        assert_eq!(Mbc::from_cartridge_type(0x10), Some(Mbc::Mbc3));
        assert_eq!(Mbc::from_cartridge_type(0x1B), Some(Mbc::Mbc5));
        assert_eq!(Mbc::from_cartridge_type(0x0B), None); // MMM01
        assert_eq!(Mbc::from_cartridge_type(0xFF), None); // HuC1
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
