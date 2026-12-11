use std::ops::Range;

/// A register as a verifier sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegisterInfo {
    /// The register's name. A register the circuit leaves unnamed is called
    /// `r<k>`, `k` being its index.
    pub name: String,
    /// The number of qubits and bits in the register.
    pub bits: u32,
    /// Which of its elements are qubits rather than classical bits, laid out
    /// as a value of the register is: bit `i` of these little-endian words is
    /// element `i`.
    pub qubits: Vec<u64>,
}

/// Where each register sits in the `inputs` and `outputs` buffers of a
/// [`Verifier`](crate::Verifier).
///
/// The buffers of a batch are laid out as follows:
///
/// | Buffer | Length in `u64` | Content |
/// |---|---|---|
/// | `inputs`, `outputs` | `shots × words_per_shot` | Shot by shot. Within a shot, the registers in circuit order. A register of `bits` bits takes `ceil(bits / 64)` little-endian words; its bit `i` is element `i` of its contents. |
/// | `phases` | `shots × 2` | Per shot, the low then the high word of the phase, as [`Angle::to_bits`](kickmix::Angle::to_bits): a 128-bit fraction of a turn. |
/// | `failed` | 4 | Bit `s % 64` of word `s / 64` is shot `s` of the batch. |
///
/// This layout is part of the crate's public interface: a verifier that lives
/// behind another boundary can mirror it word for word.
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
            end += (register.bits as usize).div_ceil(64);
            ends.push(end);
        }
        Self { ends }
    }

    /// The number of words one shot takes in `inputs` and in `outputs`.
    pub fn words_per_shot(&self) -> usize {
        self.ends[self.ends.len() - 1]
    }

    /// The words of register `index` inside one shot.
    ///
    /// Shot `s` of a buffer is `buffer[s * words_per_shot..][..words_per_shot]`,
    /// and this range indexes into that.
    ///
    /// # Panics
    ///
    /// If there is no register `index`.
    pub fn register_words(&self, index: usize) -> Range<usize> {
        self.ends[index]..self.ends[index + 1]
    }
}
