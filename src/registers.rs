//! Registers, flags, flag write types and intrinsics of the LR35902.

use std::borrow::Cow;
use std::collections::HashMap;

use binaryninja::architecture::{
    self, FlagClassId, FlagCondition, FlagGroupId, FlagId, FlagRole, FlagWriteId,
    ImplicitRegisterExtend, IntrinsicId, RegisterId,
};
use binaryninja::confidence::Conf;
use binaryninja::low_level_il::LowLevelILRegisterKind;
use binaryninja::rc::Ref;
use binaryninja::types::{NameAndType, Type};

// AF is not modelled as a register: A is standalone and the flags are LLIL flags.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Register {
    A,
    BC,
    DE,
    HL,
    SP,
    PC,
    B,
    C,
    D,
    E,
    H,
    L,
}

impl Register {
    pub const ALL: [Register; 12] = [
        Self::A,
        Self::BC,
        Self::DE,
        Self::HL,
        Self::SP,
        Self::PC,
        Self::B,
        Self::C,
        Self::D,
        Self::E,
        Self::H,
        Self::L,
    ];

    pub const FULL_WIDTH: [Register; 6] =
        [Self::A, Self::BC, Self::DE, Self::HL, Self::SP, Self::PC];

    /// The register's name, as Binary Ninja shows it.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::A => "A",
            Self::BC => "BC",
            Self::DE => "DE",
            Self::HL => "HL",
            Self::SP => "SP",
            Self::PC => "PC",
            Self::B => "B",
            Self::C => "C",
            Self::D => "D",
            Self::E => "E",
            Self::H => "H",
            Self::L => "L",
        }
    }
}

impl architecture::Register for Register {
    type InfoType = Self;

    fn name(&self) -> Cow<'_, str> {
        self.as_str().into()
    }

    fn info(&self) -> Self::InfoType {
        *self
    }

    fn id(&self) -> RegisterId {
        RegisterId(*self as u32)
    }
}

impl architecture::RegisterInfo for Register {
    type RegType = Self;

    fn parent(&self) -> Option<Self::RegType> {
        match self {
            Self::B | Self::C => Some(Self::BC),
            Self::D | Self::E => Some(Self::DE),
            Self::H | Self::L => Some(Self::HL),
            _ => None,
        }
    }

    fn size(&self) -> usize {
        match self {
            Self::BC | Self::DE | Self::HL | Self::SP | Self::PC => 2,
            _ => 1,
        }
    }

    fn offset(&self) -> usize {
        match self {
            Self::B | Self::D | Self::H => 1,
            _ => 0,
        }
    }

    fn implicit_extend(&self) -> ImplicitRegisterExtend {
        ImplicitRegisterExtend::NoExtend
    }
}

impl TryFrom<RegisterId> for Register {
    type Error = ();

    fn try_from(id: RegisterId) -> Result<Self, ()> {
        Self::ALL.get(id.0 as usize).copied().ok_or(())
    }
}

impl From<Register> for LowLevelILRegisterKind<Register> {
    fn from(register: Register) -> Self {
        LowLevelILRegisterKind::Arch(register)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Flag {
    Z,
    N,
    H,
    C,
    I,
}

impl Flag {
    pub const ALL: [Flag; 5] = [Self::Z, Self::N, Self::H, Self::C, Self::I];
}

impl architecture::Flag for Flag {
    type FlagClass = FlagClass;

    fn name(&self) -> Cow<'_, str> {
        match self {
            Self::Z => "z",
            Self::N => "n",
            Self::H => "h",
            Self::C => "c",
            Self::I => "i",
        }
        .into()
    }

    fn role(&self, _class: Option<Self::FlagClass>) -> FlagRole {
        match self {
            Self::Z => FlagRole::ZeroFlagRole,
            Self::H => FlagRole::HalfCarryFlagRole,
            Self::C => FlagRole::CarryFlagRole,
            Self::N | Self::I => FlagRole::SpecialFlagRole,
        }
    }

    fn id(&self) -> FlagId {
        FlagId(*self as u32)
    }
}

impl TryFrom<FlagId> for Flag {
    type Error = ();

    fn try_from(id: FlagId) -> Result<Self, ()> {
        Self::ALL.get(id.0 as usize).copied().ok_or(())
    }
}

pub fn flags_required_for_condition(condition: FlagCondition) -> Vec<Flag> {
    match condition {
        FlagCondition::LLFC_E | FlagCondition::LLFC_NE => vec![Flag::Z],
        FlagCondition::LLFC_ULT | FlagCondition::LLFC_UGE => vec![Flag::C],
        _ => vec![],
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FlagWrite {
    All,
    Znh,
    Nhc,
}

impl FlagWrite {
    pub const ALL: [FlagWrite; 3] = [Self::All, Self::Znh, Self::Nhc];
}

impl architecture::FlagWrite for FlagWrite {
    type FlagType = Flag;
    type FlagClass = FlagClass;

    fn name(&self) -> Cow<'_, str> {
        match self {
            Self::All => "*",
            Self::Znh => "znh",
            Self::Nhc => "nhc",
        }
        .into()
    }

    fn class(&self) -> Option<Self::FlagClass> {
        None
    }

    // Flag write id 0 means "no flags written", so ids start at 1.
    fn id(&self) -> FlagWriteId {
        FlagWriteId(*self as u32 + 1)
    }

    fn flags_written(&self) -> Vec<Self::FlagType> {
        match self {
            Self::All => vec![Flag::Z, Flag::N, Flag::H, Flag::C],
            Self::Znh => vec![Flag::Z, Flag::N, Flag::H],
            Self::Nhc => vec![Flag::N, Flag::H, Flag::C],
        }
    }
}

impl TryFrom<FlagWriteId> for FlagWrite {
    type Error = ();

    fn try_from(id: FlagWriteId) -> Result<Self, ()> {
        let index = id.0.checked_sub(1).ok_or(())?;
        Self::ALL.get(index as usize).copied().ok_or(())
    }
}

/// The architecture has no semantic flag classes; this type is never instantiated.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FlagClass {}

impl architecture::FlagClass for FlagClass {
    fn name(&self) -> Cow<'_, str> {
        match *self {}
    }

    fn id(&self) -> FlagClassId {
        match *self {}
    }
}

/// The architecture has no semantic flag groups; this type is never instantiated.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FlagGroup {}

impl architecture::FlagGroup for FlagGroup {
    type FlagType = Flag;
    type FlagClass = FlagClass;

    fn name(&self) -> Cow<'_, str> {
        match *self {}
    }

    fn id(&self) -> FlagGroupId {
        match *self {}
    }

    fn flags_required(&self) -> Vec<Self::FlagType> {
        match *self {}
    }

    fn flag_conditions(&self) -> HashMap<Self::FlagClass, FlagCondition> {
        match *self {}
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Intrinsic {
    Ei,
    Di,
    Stop,
    Halt,
}

impl Intrinsic {
    pub const ALL: [Intrinsic; 4] = [Self::Ei, Self::Di, Self::Stop, Self::Halt];
}

impl architecture::Intrinsic for Intrinsic {
    fn name(&self) -> Cow<'_, str> {
        match self {
            Self::Ei => "ei",
            Self::Di => "di",
            Self::Stop => "stop",
            Self::Halt => "halt",
        }
        .into()
    }

    fn id(&self) -> IntrinsicId {
        IntrinsicId(*self as u32)
    }

    fn inputs(&self) -> Vec<NameAndType> {
        Vec::new()
    }

    fn outputs(&self) -> Vec<Conf<Ref<Type>>> {
        Vec::new()
    }
}

impl TryFrom<IntrinsicId> for Intrinsic {
    type Error = ();

    fn try_from(id: IntrinsicId) -> Result<Self, ()> {
        Self::ALL.get(id.0 as usize).copied().ok_or(())
    }
}
