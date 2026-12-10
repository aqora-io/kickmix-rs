use std::fmt;
use std::str::FromStr;

use kickmix_sys::cxx::{self, CxxString, UniquePtr};
use kickmix_sys::ffi;

use crate::{OpStats, Ops, QubitOrBit, Result};

/// A named, ordered list of qubits and bits.
///
/// Registers are how a circuit says which of its qubits are inputs and outputs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Register {
    /// The register's name, empty if the circuit gives it none.
    pub name: String,
    /// The register's elements. Element `i` is bit `i` of the register's value.
    pub contents: Vec<QubitOrBit>,
}

/// A validated kickmix circuit.
///
/// A circuit is immutable. It is read from `.kmx` text or `.kmb` bytes, and
/// every way of making one validates it.
pub struct Circuit {
    inner: UniquePtr<ffi::Circuit>,
}

// SAFETY: a `kickmix::Circuit` owns its arrays, has no interior mutability and
// no lazily computed state, and the global tables its methods read are fixed
// before `main`.
unsafe impl Send for Circuit {}
// SAFETY: as above; `&Circuit` only reaches `const` methods.
unsafe impl Sync for Circuit {}

impl Circuit {
    /// Parses `.kmx` text.
    pub fn from_kmx(text: &str) -> Result<Self> {
        Ok(Self {
            inner: ffi::circuit_from_kmx(text)?,
        })
    }

    /// Parses `.kmb` bytes.
    pub fn from_kmb(bytes: &[u8]) -> Result<Self> {
        Ok(Self {
            inner: ffi::circuit_from_kmb(bytes)?,
        })
    }

    /// Parses `.kmb` bytes or `.kmx` text, told apart by how the input starts.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        Ok(Self {
            inner: ffi::circuit_from_bytes(bytes)?,
        })
    }

    pub(crate) fn as_ffi(&self) -> &ffi::Circuit {
        &self.inner
    }

    /// The circuit as `.kmx` text.
    pub fn to_kmx(&self) -> String {
        text(ffi::circuit_to_kmx(&self.inner)).expect("kickmix could not write the circuit as text")
    }

    /// The circuit as `.kmb` bytes.
    pub fn to_kmb(&self) -> Result<Vec<u8>> {
        Ok(ffi::circuit_to_kmb(&self.inner)?.as_bytes().to_vec())
    }

    /// One more than the largest qubit index the circuit uses.
    pub fn num_qubits(&self) -> usize {
        ffi::circuit_num_qubits(&self.inner)
    }

    /// One more than the largest bit index the circuit uses.
    pub fn num_bits(&self) -> usize {
        ffi::circuit_num_bits(&self.inner)
    }

    /// The number of operations.
    pub fn len(&self) -> usize {
        ffi::circuit_num_ops(&self.inner)
    }

    /// Whether the circuit has no operations.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The circuit's registers, in order: `registers()[k]` is `RegisterId(k)`.
    pub fn registers(&self) -> Vec<Register> {
        (0..ffi::circuit_num_registers(&self.inner))
            .map(|index| {
                let name = ffi::circuit_register_name(&self.inner, index);
                let contents = ffi::circuit_register_contents(&self.inner, index);
                Register {
                    name: String::from_utf8_lossy(name.expect("index is in range")).into_owned(),
                    contents: contents
                        .expect("index is in range")
                        .iter()
                        .map(|&tagged| QubitOrBit::from_tagged(tagged))
                        .collect(),
                }
            })
            .collect()
    }

    /// The operations, in order.
    pub fn ops(&self) -> Ops<'_> {
        let circuit = &*self.inner;
        Ops {
            kinds: ffi::circuit_op_types(circuit).iter(),
            qqq0: ffi::circuit_qqq0(circuit).iter(),
            qqq1: ffi::circuit_qqq1(circuit).iter(),
            qqq2: ffi::circuit_qqq2(circuit).iter(),
            qq0: ffi::circuit_qq0(circuit).iter(),
            qq1: ffi::circuit_qq1(circuit).iter(),
            q0: ffi::circuit_q0(circuit).iter(),
            conditions: ffi::circuit_bc(circuit).iter(),
            bit_targets: ffi::circuit_b0(circuit).iter(),
            angles: ffi::circuit_angle_words(circuit).chunks_exact(2),
            info_tag_ends: ffi::circuit_info_tag_end_offsets(circuit).iter(),
            info_tag_chars: ffi::circuit_info_tag_chars(circuit),
            info_tag_start: 0,
        }
    }

    /// How many operations of each type the circuit contains.
    ///
    /// This counts the operations as written. A conditional operation runs on
    /// some shots only; [`Simulator::add_executed`](crate::Simulator::add_executed)
    /// counts what ran.
    pub fn stats(&self) -> OpStats {
        OpStats::of_circuit(
            ffi::circuit_op_types(&self.inner),
            ffi::circuit_angle_words(&self.inner),
        )
    }

    /// The reaction depth of the circuit, assuming it is powered by CCZ states.
    pub fn reaction_depth(&self) -> Result<usize> {
        Ok(self.inner.reaction_depth()?)
    }

    /// The deepest nesting of `PUSH_CONDITION`.
    pub fn max_condition_depth(&self) -> usize {
        self.inner.compute_max_condition_depth()
    }

    /// A rough count of the CCZ states the circuit needs: one per three-qubit
    /// operation and half of one per `Z_POW`.
    pub fn ccz_state_weight_estimate(&self) -> usize {
        self.inner.estimate_ccz_state_weight()
    }

    /// A diagram of the circuit in ASCII.
    pub fn text_diagram(&self) -> Result<String> {
        text(ffi::circuit_text_diagram(&self.inner))
    }

    /// A diagram of the circuit as an SVG image.
    pub fn svg_diagram(&self) -> Result<String> {
        text(ffi::circuit_svg_diagram(&self.inner))
    }

    /// A diagram of the circuit as an HTML page.
    pub fn html_diagram(&self) -> Result<String> {
        text(ffi::circuit_html_diagram(&self.inner))
    }

    /// A flame chart of the circuit's qubits and operations as an SVG image.
    pub fn flame_chart_svg(&self) -> Result<String> {
        text(ffi::circuit_flame_chart_svg(&self.inner))
    }
}

/// kickmix does not promise UTF-8: a `.kmb` file can carry any bytes in a name
/// or a tag. Other bytes become U+FFFD.
fn text(result: Result<UniquePtr<CxxString>, cxx::Exception>) -> Result<String> {
    Ok(result?.to_string_lossy().into_owned())
}

impl Clone for Circuit {
    fn clone(&self) -> Self {
        Self {
            inner: ffi::circuit_clone(&self.inner).expect("kickmix could not copy the circuit"),
        }
    }
}

impl PartialEq for Circuit {
    fn eq(&self, other: &Self) -> bool {
        ffi::circuit_eq(&self.inner, &other.inner)
    }
}

impl fmt::Debug for Circuit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Circuit")
            .field("num_qubits", &self.num_qubits())
            .field("num_bits", &self.num_bits())
            .field("len", &self.len())
            .field("registers", &self.registers())
            .finish()
    }
}

/// Writes the circuit as `.kmx` text.
impl fmt::Display for Circuit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_kmx())
    }
}

/// Parses `.kmx` text.
impl FromStr for Circuit {
    type Err = crate::Error;

    fn from_str(text: &str) -> Result<Self> {
        Self::from_kmx(text)
    }
}
