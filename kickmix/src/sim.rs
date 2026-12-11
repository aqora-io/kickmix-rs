use std::pin::Pin;
use std::slice;

use kickmix_sys::cxx::UniquePtr;
use kickmix_sys::ffi;

use crate::{Angle, BitId, Circuit, OpStats, QubitId, RegisterId, Result};

/// Runs circuits on 256 shots at a time.
///
/// Each shot has its own value for every qubit and bit, and its own phase. A
/// simulator keeps that state between calls, so the usual round is:
/// [`configure_for`](Self::configure_for) once, then for every batch
/// [`clear_for_shot`](Self::clear_for_shot), write the inputs,
/// [`apply`](Self::apply), read the outputs.
///
/// Measurements (`HMR`) and resets (`R`) draw from a random stream fixed by the
/// seed. The stream is repeatable for one build of this crate, and differs from
/// the Python package's (see [`build_info`](crate::build_info)).
///
/// Qubits and bits the state does not hold yet read as 0, and writing one
/// grows the state. `DEBUG_PRINT` operations do nothing.
pub struct Simulator {
    inner: UniquePtr<ffi::Simulator>,
}

// SAFETY: the C++ simulator owns all of its state and shares none.
unsafe impl Send for Simulator {}

impl Simulator {
    /// The number of shots a simulator runs at once.
    pub const BATCH_SIZE: usize = 256;

    /// A simulator with no qubits or bits yet.
    pub fn new(seed: u64) -> Self {
        Self::build(seed, false)
    }

    /// A simulator that also counts the operations each shot executes, for
    /// [`add_executed`](Self::add_executed). An operation that runs in every
    /// shot of the batch is counted with one addition; one that runs in only
    /// some, under a condition, costs about as much again to count as to run.
    pub fn with_counting(seed: u64) -> Self {
        Self::build(seed, true)
    }

    fn build(seed: u64, counting: bool) -> Self {
        Self {
            inner: ffi::simulator_new(seed, counting)
                .expect("kickmix could not allocate a simulator"),
        }
    }

    fn pin(&mut self) -> Pin<&mut ffi::Simulator> {
        self.inner.pin_mut()
    }

    /// Adopts the circuit's registers, makes room for its qubits and bits, and
    /// clears the state as [`clear_for_shot`](Self::clear_for_shot) does.
    pub fn configure_for(&mut self, circuit: &Circuit) -> Result<()> {
        Ok(self.pin().configure_for(circuit.as_ffi())?)
    }

    /// Zeroes every qubit, bit and phase and empties the condition stack.
    ///
    /// The executed-operation counters and the random stream are left alone.
    pub fn clear_for_shot(&mut self) {
        self.pin().clear_for_shot();
    }

    /// Runs the circuit on the current state of all 256 shots.
    pub fn apply(&mut self, circuit: &Circuit) -> Result<()> {
        Ok(self.pin().apply(circuit.as_ffi())?)
    }

    /// Restarts the random stream, as if the simulator were freshly built with `seed`.
    pub fn reseed(&mut self, seed: u64) {
        self.pin().reseed(seed);
    }

    /// The value of a register in one shot, as little-endian words: bit `i` of
    /// the value is element `i` of the register.
    pub fn read_register(&self, register: RegisterId, shot: usize) -> Result<Vec<u64>> {
        let bits = self.inner.register_len(register.0 as usize)?;
        let mut value = vec![0; bits.div_ceil(64)];
        self.read_register_into(register, shot, &mut value)?;
        Ok(value)
    }

    /// [`read_register`](Self::read_register) into a buffer of exactly
    /// `ceil(bits / 64)` words, without allocating.
    pub fn read_register_into(
        &self,
        register: RegisterId,
        shot: usize,
        out: &mut [u64],
    ) -> Result<()> {
        Ok(self
            .inner
            .read_register_into(register.0 as usize, shot, out)?)
    }

    /// Sets a register in one shot from little-endian words.
    ///
    /// `value` must hold exactly `ceil(bits / 64)` words with no bit set above
    /// the register's width.
    pub fn write_register(
        &mut self,
        register: RegisterId,
        shot: usize,
        value: &[u64],
    ) -> Result<()> {
        Ok(self
            .pin()
            .write_register(register.0 as usize, shot, value)?)
    }

    /// The value of a qubit in one shot.
    pub fn read_qubit(&self, qubit: QubitId, shot: usize) -> Result<bool> {
        Ok(self.inner.read_qubit(qubit.0, shot)?)
    }

    /// Sets a qubit in one shot.
    pub fn write_qubit(&mut self, qubit: QubitId, shot: usize, value: bool) -> Result<()> {
        Ok(self.pin().write_qubit(qubit.0, shot, value)?)
    }

    /// The value of a bit in one shot.
    pub fn read_bit(&self, bit: BitId, shot: usize) -> Result<bool> {
        Ok(self.inner.read_bit(bit.0, shot)?)
    }

    /// Sets a bit in one shot.
    pub fn write_bit(&mut self, bit: BitId, shot: usize, value: bool) -> Result<()> {
        Ok(self.pin().write_bit(bit.0, shot, value)?)
    }

    /// A qubit's value in every shot: bit `s % 64` of word `s / 64` is shot `s`.
    pub fn qubit_shots(&self, qubit: QubitId) -> Result<[u64; 4]> {
        Ok(self.inner.qubit_shots(qubit.0)?.w)
    }

    /// Sets a qubit in every shot, in the layout of [`qubit_shots`](Self::qubit_shots).
    pub fn set_qubit_shots(&mut self, qubit: QubitId, shots: [u64; 4]) -> Result<()> {
        Ok(self
            .pin()
            .set_qubit_shots(qubit.0, ffi::ShotWord { w: shots })?)
    }

    /// A bit's value in every shot, in the layout of [`qubit_shots`](Self::qubit_shots).
    pub fn bit_shots(&self, bit: BitId) -> Result<[u64; 4]> {
        Ok(self.inner.bit_shots(bit.0)?.w)
    }

    /// Sets a bit in every shot, in the layout of [`qubit_shots`](Self::qubit_shots).
    pub fn set_bit_shots(&mut self, bit: BitId, shots: [u64; 4]) -> Result<()> {
        Ok(self
            .pin()
            .set_bit_shots(bit.0, ffi::ShotWord { w: shots })?)
    }

    /// The OR of the given qubits, one bit per shot, in the layout of
    /// [`qubit_shots`](Self::qubit_shots).
    ///
    /// A set bit marks a shot where at least one of the qubits is 1.
    pub fn or_qubit_shots(&self, qubits: &[QubitId]) -> Result<[u64; 4]> {
        // SAFETY: `QubitId` is `repr(transparent)` over `u32`.
        let ids = unsafe { slice::from_raw_parts(qubits.as_ptr().cast::<u32>(), qubits.len()) };
        Ok(self.inner.or_qubit_shots(ids)?.w)
    }

    /// The phase one shot has accumulated.
    pub fn phase(&self, shot: usize) -> Result<Angle> {
        let angle = self.inner.phase(shot)?;
        Ok(Angle::from_bits(
            u128::from(angle.w1) << 64 | u128::from(angle.w0),
        ))
    }

    /// Zeroes the executed-operation counters. Does nothing without counting.
    pub fn clear_executed(&mut self) {
        self.pin().clear_executed();
    }

    /// Adds to `into` what shots `0..shots` executed since the counters were
    /// last cleared.
    ///
    /// An operation counts for a shot when its conditions held in that shot;
    /// `PUSH_CONDITION`, `POP_CONDITION` and `INFO_TAG` count for every shot.
    /// The counters keep adding up across [`apply`](Self::apply) calls, and
    /// `apply` fails rather than let them overflow, after about 10¹¹
    /// operations without a [`clear_executed`](Self::clear_executed).
    ///
    /// Fails if the simulator was not built by
    /// [`with_counting`](Self::with_counting), or if `shots` is above 256.
    pub fn add_executed(&self, shots: usize, into: &mut OpStats) -> Result<()> {
        let (ops, z_pow_levels) = into.counts_mut();
        Ok(self.inner.add_executed(shots, ops, z_pow_levels)?)
    }
}
