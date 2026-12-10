#![doc = include_str!("../README.md")]
#![warn(missing_docs)]

mod error;
mod layout;
mod report;

use std::collections::HashSet;
use std::ops::ControlFlow;

use kickmix::{Angle, Circuit, OpStats, QubitId, QubitOrBit, Register, RegisterId, Simulator};
use sha2::{Digest, Sha256};

pub use error::FuzzError;
pub use layout::{Layout, RegisterInfo};
pub use report::{FailedShot, FuzzReport, Progress};

const BATCH: usize = Simulator::BATCH_SIZE;

/// A verifier's answer to the circuit's registers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Setup {
    /// The verifier can check this circuit.
    Accepted,
    /// The registers don't fit the task, with the reason. Nothing is run.
    Rejected(String),
}

/// The error a [`Verifier`] returns when it cannot do its job. A circuit that
/// is wrong is not an error: it is flagged in `check`.
pub type VerifierError = Box<dyn std::error::Error + Send + Sync>;

/// A task a circuit is checked against: it picks the inputs and judges the
/// outputs.
///
/// [`fuzz`] calls `configure` once, then `sample` and `check` for each batch,
/// in shot order, so a verifier may keep state between its `sample` and its
/// `check`. The buffers are described by [`Layout`].
///
/// For a run to be repeatable and splittable, a verifier must be a function of
/// its arguments and of state it built from earlier calls in the same run, and
/// the inputs of a shot must depend on the seed and the shot's number only.
pub trait Verifier {
    /// Called once, before any batch, with the circuit's registers and the
    /// run's `params`.
    fn configure(
        &mut self,
        registers: &[RegisterInfo],
        params: &str,
    ) -> Result<Setup, VerifierError>;

    /// Writes the inputs of `shots` shots, the first of them numbered
    /// `first_shot`. `inputs` arrives zeroed.
    ///
    /// Bits above a register's width are cleared before the shot runs, and
    /// `check` sees them cleared.
    fn sample(
        &mut self,
        seed: &[u8; 32],
        first_shot: u64,
        shots: usize,
        inputs: &mut [u64],
    ) -> Result<(), VerifierError>;

    /// Judges the batch `sample` was just called for: sets bit `s` of `failed`
    /// for each failing shot `s`. `failed` arrives zeroed.
    fn check(
        &mut self,
        shots: usize,
        inputs: &[u64],
        outputs: &[u64],
        phases: &[u64],
        failed: &mut [u64; 4],
    ) -> Result<(), VerifierError>;
}

/// What to run.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FuzzOptions {
    /// The seed of the verifier's inputs and of the simulator's measurements.
    pub seed: [u8; 32],
    /// The number of the first shot. Must be a multiple of 256.
    pub first_shot: u64,
    /// The number of shots.
    pub shots: u64,
    /// Passed to [`Verifier::configure`] untouched.
    pub params: String,
    /// Whether to count the operations each shot executes. Several times slower.
    pub count_operations: bool,
    /// Stop after the batch in which the failures exceed this.
    pub max_failures: Option<u64>,
    /// How many failing shots to keep in detail.
    pub max_reported: usize,
}

/// Runs `circuit` on inputs chosen by `verifier` and reports the shots that fail.
///
/// The circuit's registers are the interface: the verifier writes them before
/// a shot and reads them after. A shot fails if the verifier flags it, or if a
/// qubit that is in no register (scratch) does not end at zero. Scratch qubits
/// start at zero. Classical bits in no register are ignored.
///
/// `progress` is called after every batch of up to 256 shots, and stops the run
/// by returning [`ControlFlow::Break`].
///
/// # Determinism
///
/// A report depends on the circuit, the verifier, the options and the build
/// ([`kickmix::build_info`]), and on nothing else. A shot's result depends only
/// on its number: split a range of shots at any multiple of 256, add the
/// reports, and every count equals the single run's.
///
/// # Errors
///
/// - [`FuzzError::Options`] if `first_shot` is not a multiple of 256 or the
///   range of shots overflows.
/// - [`FuzzError::Circuit`] if a qubit or bit appears twice in the registers.
/// - [`FuzzError::Verifier`] if the verifier returns an error.
/// - [`FuzzError::Simulator`] if kickmix fails.
pub fn fuzz(
    circuit: &Circuit,
    verifier: &mut dyn Verifier,
    options: &FuzzOptions,
    progress: &mut dyn FnMut(&Progress) -> ControlFlow<()>,
) -> Result<FuzzReport, FuzzError> {
    if options.first_shot % BATCH as u64 != 0 {
        return Err(FuzzError::Options(
            "first_shot must be a multiple of 256".to_owned(),
        ));
    }
    let end = options
        .first_shot
        .checked_add(options.shots)
        .ok_or_else(|| FuzzError::Options("first_shot + shots overflows".to_owned()))?;

    let registers = circuit.registers();
    let infos = register_infos(&registers)?;
    let setup = verifier
        .configure(&infos, &options.params)
        .map_err(FuzzError::Verifier)?;
    if let Setup::Rejected(reason) = setup {
        return Ok(FuzzReport {
            rejected: Some(reason),
            ..FuzzReport::default()
        });
    }

    let layout = Layout::new(&infos);
    let words = layout.words_per_shot();
    let scratch = scratch_qubits(circuit, &registers);
    let mut sim = if options.count_operations {
        Simulator::with_counting(0)
    } else {
        Simulator::new(0)
    };
    sim.configure_for(circuit)?;

    let mut inputs = vec![0; BATCH * words];
    let mut outputs = vec![0; BATCH * words];
    let mut phases = [0; BATCH * 2];
    let mut report = FuzzReport {
        executed: options.count_operations.then(OpStats::default),
        ..FuzzReport::default()
    };

    let mut first_shot = options.first_shot;
    while first_shot < end {
        let shots = (end - first_shot).min(BATCH as u64) as usize;
        let inputs = &mut inputs[..shots * words];
        let outputs = &mut outputs[..shots * words];
        let phases = &mut phases[..shots * 2];

        sim.reseed(batch_seed(&options.seed, first_shot));
        sim.clear_for_shot();

        inputs.fill(0);
        verifier
            .sample(&options.seed, first_shot, shots, inputs)
            .map_err(FuzzError::Verifier)?;
        for shot in 0..shots {
            let shot_inputs = &mut inputs[shot * words..][..words];
            for (index, info) in infos.iter().enumerate() {
                let value = &mut shot_inputs[layout.register_words(index)];
                if info.bits % 64 != 0 {
                    value[value.len() - 1] &= (1 << (info.bits % 64)) - 1;
                }
                sim.write_register(RegisterId(index as u32), shot, value)?;
            }
        }

        sim.clear_executed();
        sim.apply(circuit)?;

        for shot in 0..shots {
            let shot_outputs = &mut outputs[shot * words..][..words];
            for index in 0..infos.len() {
                let value = &mut shot_outputs[layout.register_words(index)];
                sim.read_register_into(RegisterId(index as u32), shot, value)?;
            }
            let phase = sim.phase(shot)?.to_bits();
            phases[shot * 2] = phase as u64;
            phases[shot * 2 + 1] = (phase >> 64) as u64;
        }
        let dirty = sim.or_qubit_shots(&scratch)?;

        let mut flagged = [0; 4];
        verifier
            .check(shots, inputs, outputs, phases, &mut flagged)
            .map_err(FuzzError::Verifier)?;

        for shot in 0..shots {
            let by_verifier = flagged[shot / 64] >> (shot % 64) & 1 == 1;
            let scratch_not_zero = dirty[shot / 64] >> (shot % 64) & 1 == 1;
            if !by_verifier && !scratch_not_zero {
                continue;
            }
            report.failed_shots += 1;
            report.verifier_failures += u64::from(by_verifier);
            report.scratch_failures += u64::from(scratch_not_zero);
            if report.failures.len() < options.max_reported {
                report.failures.push(FailedShot {
                    shot: first_shot + shot as u64,
                    inputs: inputs[shot * words..][..words].to_vec(),
                    outputs: outputs[shot * words..][..words].to_vec(),
                    phase: Angle::from_bits(
                        u128::from(phases[shot * 2 + 1]) << 64 | u128::from(phases[shot * 2]),
                    ),
                    by_verifier,
                    scratch_not_zero,
                });
            }
        }
        if let Some(executed) = &mut report.executed {
            sim.add_executed(shots, executed)?;
        }
        report.shots += shots as u64;
        first_shot += shots as u64;

        let stop = progress(&Progress {
            shots: report.shots,
            failed_shots: report.failed_shots,
        });
        if stop.is_break()
            || options
                .max_failures
                .is_some_and(|max| report.failed_shots > max)
        {
            break;
        }
    }
    report.stopped_early = report.shots < options.shots;
    Ok(report)
}

/// The registers as the verifier sees them. An element that appears twice
/// would be written twice, so it is refused.
fn register_infos(registers: &[Register]) -> Result<Vec<RegisterInfo>, FuzzError> {
    let mut seen = HashSet::new();
    let mut infos = Vec::with_capacity(registers.len());
    for (index, register) in registers.iter().enumerate() {
        for element in &register.contents {
            if !seen.insert(element) {
                let element = match element {
                    QubitOrBit::Qubit(qubit) => format!("q{}", qubit.0),
                    QubitOrBit::Bit(bit) => format!("b{}", bit.0),
                };
                return Err(FuzzError::Circuit(format!(
                    "{element} appears more than once in the registers"
                )));
            }
        }
        infos.push(RegisterInfo {
            name: if register.name.is_empty() {
                format!("r{index}")
            } else {
                register.name.clone()
            },
            // The elements are distinct ids below 2^29, so there are fewer than 2^30.
            bits: register.contents.len() as u32,
        });
    }
    Ok(infos)
}

/// The qubits that are in no register.
fn scratch_qubits(circuit: &Circuit, registers: &[Register]) -> Vec<QubitId> {
    let mut in_register = vec![false; circuit.num_qubits()];
    for element in registers.iter().flat_map(|register| &register.contents) {
        if let QubitOrBit::Qubit(qubit) = element {
            if let Some(used) = in_register.get_mut(qubit.0 as usize) {
                *used = true;
            }
        }
    }
    (0..)
        .map(QubitId)
        .zip(in_register)
        .filter(|(_, used)| !used)
        .map(|(qubit, _)| qubit)
        .collect()
}

/// The simulator's seed for the batch that starts at `first_shot`.
fn batch_seed(seed: &[u8; 32], first_shot: u64) -> u64 {
    let digest = Sha256::new()
        .chain_update(b"kickmix-fuzz/v1/sim")
        .chain_update(seed)
        .chain_update(first_shot.to_le_bytes())
        .finalize();
    u64::from_le_bytes(
        digest[..8]
            .try_into()
            .expect("a SHA-256 digest has 32 bytes"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Values from Python's `hashlib`.
    #[test]
    fn batch_seed_is_pinned() {
        assert_eq!(batch_seed(&[0; 32], 0), 0x7bee_b901_bc4d_88b1);
        let seed: [u8; 32] = std::array::from_fn(|i| i as u8);
        assert_eq!(batch_seed(&seed, 512), 0xa3e0_aa07_8c1f_03fe);
    }
}
