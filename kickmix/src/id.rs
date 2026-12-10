const TAG_MASK: u32 = 0xE000_0000;
const QUBIT_TAG: u32 = 0x4000_0000;

/// A qubit's index in a circuit: `q3` in `.kmx` text is `QubitId(3)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(transparent)]
pub struct QubitId(pub u32);

/// A classical bit's index in a circuit: `b3` in `.kmx` text is `BitId(3)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(transparent)]
pub struct BitId(pub u32);

/// A register's index in a circuit: `r3` in `.kmx` text is `RegisterId(3)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(transparent)]
pub struct RegisterId(pub u32);

/// One element of a register.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum QubitOrBit {
    /// A qubit.
    Qubit(QubitId),
    /// A classical bit.
    Bit(BitId),
}

impl QubitOrBit {
    /// Decodes kickmix's tagged id: the top three bits say which kind it is.
    pub(crate) fn from_tagged(tagged: u32) -> Self {
        let id = tagged & !TAG_MASK;
        if tagged & TAG_MASK == QUBIT_TAG {
            Self::Qubit(QubitId(id))
        } else {
            Self::Bit(BitId(id))
        }
    }
}
