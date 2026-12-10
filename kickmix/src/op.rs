use std::borrow::Cow;
use std::slice;

use crate::{BitId, QubitId};

const HAS_1Q: u8 = 0x10;
const HAS_2Q: u8 = 0x20;
const HAS_3Q: u8 = 0x30;
const HAS_BIT_TARGET: u8 = 0x40;
const HAS_CONDITION: u8 = 0x80;

macro_rules! op_kinds {
    ($($(#[$doc:meta])* $variant:ident = $byte:literal, $name:literal;)*) => {
        /// The type of an operation.
        ///
        /// The discriminants are kickmix's own byte values. A variant ending in
        /// `If` is the conditional form of the one without: it carries a
        /// condition bit and acts only on the shots where that bit is 1.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        #[repr(u8)]
        pub enum OpKind {
            $($(#[$doc])* $variant = $byte,)*
        }

        impl OpKind {
            /// Every operation type.
            pub const ALL: [OpKind; 39] = [$(OpKind::$variant,)*];

            /// The operation type with this byte value, if there is one.
            pub fn from_u8(byte: u8) -> Option<Self> {
                match byte {
                    $($byte => Some(Self::$variant),)*
                    _ => None,
                }
            }

            /// The name kickmix uses, such as `CCX` or `Z_POW_IF`.
            pub fn name(self) -> &'static str {
                match self {
                    $(Self::$variant => $name,)*
                }
            }
        }
    };
}

op_kinds! {
    /// Flips the global phase.
    Neg = 0x00, "NEG";
    /// Removes the top condition from the condition stack.
    PopCondition = 0x01, "POP_CONDITION";
    /// Carries text for tools. No effect on the circuit.
    InfoTag = 0x06, "INFO_TAG";
    /// Asks the simulator to print debugging information.
    DebugPrintEmpty = 0x07, "DEBUG_PRINT_EMPTY";
    /// Flips the phase if the qubit is 1.
    Z = 0x10, "Z";
    /// Flips the qubit.
    X = 0x11, "X";
    /// Resets the qubit to 0, randomizing the phase if it was 1.
    R = 0x12, "R";
    /// Phases the qubit by an arbitrary angle.
    ZPow = 0x13, "Z_POW";
    /// Asks the simulator to print debugging information about a qubit.
    DebugPrintQ = 0x17, "DEBUG_PRINT_Q";
    /// Flips the phase if both qubits are 1.
    Cz = 0x20, "CZ";
    /// Flips the second qubit if the first is 1.
    Cx = 0x21, "CX";
    /// Exchanges two qubits.
    Swap = 0x22, "SWAP";
    /// Flips the phase if all three qubits are 1.
    Ccz = 0x30, "CCZ";
    /// Flips the third qubit if the first two are 1.
    Ccx = 0x31, "CCX";
    /// Exchanges the second and third qubits if the first is 1.
    Cswap = 0x32, "CSWAP";
    /// Stores 0 into a bit.
    BitStore0 = 0x40, "BIT_STORE0";
    /// Stores 1 into a bit.
    BitStore1 = 0x41, "BIT_STORE1";
    /// Inverts a bit.
    BitInvert = 0x42, "BIT_INVERT";
    /// Asks the simulator to print debugging information about a bit.
    DebugPrintC = 0x47, "DEBUG_PRINT_C";
    /// Applies a Hadamard to the qubit, measures it into a bit and resets it.
    Hmr = 0x50, "HMR";
    /// Conditional [`Neg`](Self::Neg).
    NegIf = 0x80, "NEG_IF";
    /// Pushes a condition bit onto the condition stack.
    PushCondition = 0x81, "PUSH_CONDITION";
    /// Conditional [`DebugPrintEmpty`](Self::DebugPrintEmpty).
    DebugPrintEmptyIf = 0x87, "DEBUG_PRINT_EMPTY_IF";
    /// Conditional [`Z`](Self::Z).
    ZIf = 0x90, "Z_IF";
    /// Conditional [`X`](Self::X).
    XIf = 0x91, "X_IF";
    /// Conditional [`R`](Self::R).
    RIf = 0x92, "R_IF";
    /// Conditional [`ZPow`](Self::ZPow).
    ZPowIf = 0x93, "Z_POW_IF";
    /// Conditional [`DebugPrintQ`](Self::DebugPrintQ).
    DebugPrintQIf = 0x97, "DEBUG_PRINT_Q_IF";
    /// Conditional [`Cz`](Self::Cz).
    CzIf = 0xA0, "CZ_IF";
    /// Conditional [`Cx`](Self::Cx).
    CxIf = 0xA1, "CX_IF";
    /// Conditional [`Swap`](Self::Swap).
    SwapIf = 0xA2, "SWAP_IF";
    /// Conditional [`Ccz`](Self::Ccz).
    CczIf = 0xB0, "CCZ_IF";
    /// Conditional [`Ccx`](Self::Ccx).
    CcxIf = 0xB1, "CCX_IF";
    /// Conditional [`Cswap`](Self::Cswap).
    CswapIf = 0xB2, "CSWAP_IF";
    /// Conditional [`BitStore0`](Self::BitStore0).
    BitStore0If = 0xC0, "BIT_STORE0_IF";
    /// Conditional [`BitStore1`](Self::BitStore1).
    BitStore1If = 0xC1, "BIT_STORE1_IF";
    /// Conditional [`BitInvert`](Self::BitInvert).
    BitInvertIf = 0xC2, "BIT_INVERT_IF";
    /// Conditional [`DebugPrintC`](Self::DebugPrintC).
    DebugPrintCIf = 0xC7, "DEBUG_PRINT_C_IF";
    /// Conditional [`Hmr`](Self::Hmr).
    HmrIf = 0xD0, "HMR_IF";
}

/// An angle as a fraction of a turn, exact to 2⁻¹²⁸.
///
/// Angles add modulo a whole turn. This is the type of a `Z_POW` operation's
/// angle and of a shot's phase.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Angle(u128);

impl Angle {
    /// No rotation.
    pub const ZERO: Angle = Angle(0);
    /// Half a turn: a phase of −1.
    pub const HALF_TURN: Angle = Angle(1 << 127);

    /// The angle that is `bits / 2¹²⁸` of a turn.
    pub const fn from_bits(bits: u128) -> Self {
        Self(bits)
    }

    /// The angle as a multiple of 2⁻¹²⁸ turns.
    pub const fn to_bits(self) -> u128 {
        self.0
    }

    /// The angle in half turns, in `[0, 2)`, rounded to an `f64`.
    pub fn as_half_turns_f64(self) -> f64 {
        self.0 as f64 / 2f64.powi(127)
    }

    /// The level of the Clifford hierarchy that phasing a qubit by this angle
    /// belongs to: 0 for no rotation, 1 for `Z`, 2 for `S`, 3 for `T`, up to 128.
    pub fn clifford_hierarchy_level(self) -> u32 {
        if self.0 == 0 {
            0
        } else {
            128 - self.0.trailing_zeros()
        }
    }
}

/// One operation of a circuit.
///
/// Fields an operation type does not use are `None`, or zero for `angle`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Op<'a> {
    /// The operation's type.
    pub kind: OpKind,
    /// The angle of a `Z_POW`.
    pub angle: Angle,
    /// The first control of a three-qubit operation.
    pub control2: Option<QubitId>,
    /// The control of a two-qubit operation, or the second control of a three-qubit one.
    pub control1: Option<QubitId>,
    /// The qubit the operation acts on.
    pub target: Option<QubitId>,
    /// The bit the operation writes.
    pub bit_target: Option<BitId>,
    /// The bit the operation is conditioned on.
    pub condition: Option<BitId>,
    /// The text of an `INFO_TAG`.
    pub info_tag: Cow<'a, str>,
}

/// An iterator over the operations of a circuit, from [`Circuit::ops`](crate::Circuit::ops).
#[derive(Debug, Clone)]
pub struct Ops<'a> {
    pub(crate) kinds: slice::Iter<'a, u8>,
    pub(crate) qqq0: slice::Iter<'a, u32>,
    pub(crate) qqq1: slice::Iter<'a, u32>,
    pub(crate) qqq2: slice::Iter<'a, u32>,
    pub(crate) qq0: slice::Iter<'a, u32>,
    pub(crate) qq1: slice::Iter<'a, u32>,
    pub(crate) q0: slice::Iter<'a, u32>,
    pub(crate) conditions: slice::Iter<'a, u32>,
    pub(crate) bit_targets: slice::Iter<'a, u32>,
    pub(crate) angles: slice::ChunksExact<'a, u64>,
    pub(crate) info_tag_ends: slice::Iter<'a, u64>,
    pub(crate) info_tag_chars: &'a [u8],
    pub(crate) info_tag_start: usize,
}

impl<'a> Iterator for Ops<'a> {
    type Item = Op<'a>;

    // A port of upstream's `Circuit::iter_ops`. Every read is checked, so data
    // that broke upstream's invariants would end the iteration, not read out of
    // bounds.
    fn next(&mut self) -> Option<Op<'a>> {
        let byte = *self.kinds.next()?;
        let kind = OpKind::from_u8(byte)?;
        let mut op = Op {
            kind,
            angle: Angle::ZERO,
            control2: None,
            control1: None,
            target: None,
            bit_target: None,
            condition: None,
            info_tag: Cow::Borrowed(""),
        };
        match byte & HAS_3Q {
            HAS_3Q => {
                op.control2 = Some(QubitId(*self.qqq0.next()?));
                op.control1 = Some(QubitId(*self.qqq1.next()?));
                op.target = Some(QubitId(*self.qqq2.next()?));
            }
            HAS_2Q => {
                op.control1 = Some(QubitId(*self.qq0.next()?));
                op.target = Some(QubitId(*self.qq1.next()?));
            }
            HAS_1Q => op.target = Some(QubitId(*self.q0.next()?)),
            _ => {}
        }
        if byte & HAS_CONDITION != 0 {
            op.condition = Some(BitId(*self.conditions.next()?));
        }
        if byte & HAS_BIT_TARGET != 0 {
            op.bit_target = Some(BitId(*self.bit_targets.next()?));
        }
        match kind {
            OpKind::ZPow | OpKind::ZPowIf => op.angle = angle_from_words(self.angles.next()?),
            OpKind::InfoTag => {
                let end = usize::try_from(*self.info_tag_ends.next()?).ok()?;
                let text = self.info_tag_chars.get(self.info_tag_start..end)?;
                self.info_tag_start = end;
                op.info_tag = String::from_utf8_lossy(text);
            }
            _ => {}
        }
        Some(op)
    }
}

/// `words` is the low then the high word of an angle.
pub(crate) fn angle_from_words(words: &[u64]) -> Angle {
    Angle(u128::from(words[1]) << 64 | u128::from(words[0]))
}
