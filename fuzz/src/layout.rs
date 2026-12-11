use std::ops::Range;

/// An element of a register: a qubit or a classical bit, by its index in the
/// circuit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Element {
    /// The qubit with this index.
    Qubit(u32),
    /// The classical bit with this index.
    Bit(u32),
}

/// A register as a verifier sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegisterInfo {
    /// The register's name. A register the circuit leaves unnamed is called
    /// `r<k>`, `k` being its index.
    pub name: String,
    /// Its elements, least significant first: element `i` is bit `i` of the
    /// register's value.
    pub elements: Vec<Element>,
}

impl RegisterInfo {
    /// The number of qubits and bits in the register.
    pub fn bits(&self) -> u32 {
        // Element ids are 32 bits and distinct.
        self.elements.len() as u32
    }

    /// Whether every element is a qubit.
    pub fn holds_qubits(&self) -> bool {
        (self.elements.iter()).all(|element| matches!(element, Element::Qubit(_)))
    }

    /// Whether every element is a classical bit.
    pub fn holds_bits(&self) -> bool {
        (self.elements.iter()).all(|element| matches!(element, Element::Bit(_)))
    }
}

/// Where each register sits in the words of one shot, when a shot's registers
/// are laid out one after the other.
///
/// A register of `bits` bits takes `ceil(bits / 64)` little-endian words; its
/// bit `i` is element `i` of its contents. A verifier that keeps whole shots,
/// such as one that writes every register of a shot and reads them back,
/// can use this layout for them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layout {
    /// Register `k` takes words `ends[k]..ends[k + 1]` of a shot.
    ends: Vec<usize>,
}

impl Layout {
    /// The layout for these registers, in this order.
    pub fn new(registers: &[RegisterInfo]) -> Self {
        let mut ends = vec![0];
        let mut end = 0;
        for register in registers {
            end += (register.bits() as usize).div_ceil(64);
            ends.push(end);
        }
        Self { ends }
    }

    /// The number of words one shot takes.
    pub fn words_per_shot(&self) -> usize {
        self.ends[self.ends.len() - 1]
    }

    /// The words of register `index` inside one shot.
    ///
    /// # Panics
    ///
    /// If there is no register `index`.
    pub fn register_words(&self, index: usize) -> Range<usize> {
        self.ends[index]..self.ends[index + 1]
    }
}
