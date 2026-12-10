#![doc = include_str!("../README.md")]
#![warn(missing_docs)]

pub use cxx;

/// The upstream tag the bundled C++ source was copied from.
pub const UPSTREAM_TAG: &str = env!("KICKMIX_UPSTREAM_TAG");
/// The upstream commit the bundled C++ source was copied from.
pub const UPSTREAM_COMMIT: &str = env!("KICKMIX_UPSTREAM_COMMIT");

/// The bridge to kickmix and to this crate's C++ shim.
///
/// Every function checks its shot, register and id arguments and reports a
/// bad one as an error, so none of them is `unsafe` to call.
#[allow(missing_docs)]
#[cxx::bridge(namespace = "kickmix_rs")]
pub mod ffi {
    /// One bit per shot of a batch: bit `s % 64` of `w[s / 64]` is shot `s`.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    struct ShotWord {
        w: [u64; 4],
    }

    /// An angle as a fraction `(w1 * 2^64 + w0) / 2^128` of a turn.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    struct Angle128 {
        w0: u64,
        w1: u64,
    }

    unsafe extern "C++" {
        include!("kickmix-sys/src/shim.h");

        /// A validated kickmix circuit.
        #[namespace = "kickmix"]
        type Circuit;

        fn circuit_from_kmx(text: &str) -> Result<UniquePtr<Circuit>>;
        fn circuit_from_kmb(data: &[u8]) -> Result<UniquePtr<Circuit>>;
        fn circuit_from_bytes(data: &[u8]) -> Result<UniquePtr<Circuit>>;
        fn circuit_clone(circuit: &Circuit) -> Result<UniquePtr<Circuit>>;
        fn circuit_eq(a: &Circuit, b: &Circuit) -> bool;

        fn circuit_to_kmx(circuit: &Circuit) -> Result<UniquePtr<CxxString>>;
        fn circuit_to_kmb(circuit: &Circuit) -> Result<UniquePtr<CxxString>>;
        fn circuit_text_diagram(circuit: &Circuit) -> Result<UniquePtr<CxxString>>;
        fn circuit_svg_diagram(circuit: &Circuit) -> Result<UniquePtr<CxxString>>;
        fn circuit_html_diagram(circuit: &Circuit) -> Result<UniquePtr<CxxString>>;
        fn circuit_flame_chart_svg(circuit: &Circuit) -> Result<UniquePtr<CxxString>>;

        fn circuit_num_qubits(circuit: &Circuit) -> usize;
        fn circuit_num_bits(circuit: &Circuit) -> usize;
        fn circuit_num_ops(circuit: &Circuit) -> usize;
        fn circuit_num_registers(circuit: &Circuit) -> usize;
        fn circuit_register_name(circuit: &Circuit, index: usize) -> Result<&[u8]>;
        /// Tagged ids: `0x40000000 | id` for a qubit, `0x20000000 | id` for a bit.
        fn circuit_register_contents(circuit: &Circuit, index: usize) -> Result<&[u32]>;

        fn circuit_op_types(circuit: &Circuit) -> &[u8];
        fn circuit_qqq0(circuit: &Circuit) -> &[u32];
        fn circuit_qqq1(circuit: &Circuit) -> &[u32];
        fn circuit_qqq2(circuit: &Circuit) -> &[u32];
        fn circuit_qq0(circuit: &Circuit) -> &[u32];
        fn circuit_qq1(circuit: &Circuit) -> &[u32];
        fn circuit_q0(circuit: &Circuit) -> &[u32];
        fn circuit_bc(circuit: &Circuit) -> &[u32];
        fn circuit_b0(circuit: &Circuit) -> &[u32];
        /// Two words per angle, low then high.
        fn circuit_angle_words(circuit: &Circuit) -> &[u64];
        fn circuit_info_tag_end_offsets(circuit: &Circuit) -> &[u64];
        fn circuit_info_tag_chars(circuit: &Circuit) -> &[u8];

        fn estimate_ccz_state_weight(self: &Circuit) -> usize;
        fn reaction_depth(self: &Circuit) -> Result<usize>;
        fn compute_max_condition_depth(self: &Circuit) -> usize;

        /// Whether the 256-bit word was compiled with AVX instead of the portable fallback.
        fn b256_is_avx() -> bool;

        /// A batch of 256 shots.
        type Simulator;

        fn simulator_new(seed: u64, counting: bool) -> Result<UniquePtr<Simulator>>;
        fn configure_for(self: Pin<&mut Simulator>, circuit: &Circuit) -> Result<()>;
        fn clear_for_shot(self: Pin<&mut Simulator>);
        fn apply(self: Pin<&mut Simulator>, circuit: &Circuit) -> Result<()>;
        fn reseed(self: Pin<&mut Simulator>, seed: u64);

        fn read_qubit(self: &Simulator, qubit: u32, shot: usize) -> Result<bool>;
        fn read_bit(self: &Simulator, bit: u32, shot: usize) -> Result<bool>;
        fn write_qubit(
            self: Pin<&mut Simulator>,
            qubit: u32,
            shot: usize,
            value: bool,
        ) -> Result<()>;
        fn write_bit(self: Pin<&mut Simulator>, bit: u32, shot: usize, value: bool) -> Result<()>;

        fn register_len(self: &Simulator, reg: usize) -> Result<usize>;
        fn read_register_into(
            self: &Simulator,
            reg: usize,
            shot: usize,
            out: &mut [u64],
        ) -> Result<()>;
        fn write_register(
            self: Pin<&mut Simulator>,
            reg: usize,
            shot: usize,
            value: &[u64],
        ) -> Result<()>;

        fn qubit_shots(self: &Simulator, qubit: u32) -> Result<ShotWord>;
        fn bit_shots(self: &Simulator, bit: u32) -> Result<ShotWord>;
        fn or_qubit_shots(self: &Simulator, qubits: &[u32]) -> Result<ShotWord>;
        fn set_qubit_shots(self: Pin<&mut Simulator>, qubit: u32, shots: ShotWord) -> Result<()>;
        fn set_bit_shots(self: Pin<&mut Simulator>, bit: u32, shots: ShotWord) -> Result<()>;

        fn phase(self: &Simulator, shot: usize) -> Result<Angle128>;

        fn clear_executed(self: Pin<&mut Simulator>);
        /// Adds to `ops` (256 entries, by operation byte) and `z_pow_levels` (129 entries).
        fn add_executed(
            self: &Simulator,
            shots: usize,
            ops: &mut [u64],
            z_pow_levels: &mut [u64],
        ) -> Result<()>;
    }
}
