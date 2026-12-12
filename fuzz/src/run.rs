use std::collections::HashSet;
use std::ops::ControlFlow;

use kickmix::{Circuit, OpStats, QubitId, QubitOrBit, Register, RegisterId, Simulator};
use sha2::{Digest, Sha256};

use crate::{
    BATCH, Batch, CircuitSummary, Element, FailedShot, FuzzError, FuzzReport, Layout,
    OperationCounts, Plan, Progress, RegisterInfo, Setup, Totals, Verdict, Verifier, VerifierError,
};

const _: () = assert!(BATCH == Simulator::BATCH_SIZE);

/// What to run.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FuzzOptions {
    /// The seed of the verifier's inputs and of the simulator's measurements.
    pub seed: [u8; 32],
    /// The number of the first shot. Must be a multiple of 256.
    pub first_shot: u64,
    /// The number of shots, `None` for the rest of the verifier's plan. A run
    /// never goes past the plan.
    pub shots: Option<u64>,
    /// Passed to [`Verifier::configure`] untouched.
    pub data: Option<Vec<u8>>,
    /// Passed to [`Verifier::configure`] untouched.
    pub params: String,
    /// Whether to count the operations each shot executes, as the plan may
    /// also ask. Slower by about as much as the conditional operations take to
    /// run.
    pub count_operations: bool,
    /// Stop after the batch in which the failures exceed this.
    pub max_failures: Option<u64>,
    /// How many failing shots to keep in detail.
    pub max_reported: usize,
}

/// Checks `circuits` against `verifier`, a batch of 256 shots at a time, and
/// reports the shots that fail and the verifier's tally of them.
///
/// The verifier runs the circuits on each batch: it writes the registers of
/// the first circuit, applies any of the circuits, reads the registers and
/// phases, and judges every shot. The simulator holds the first circuit's
/// registers throughout. A shot fails if the verifier fails it, or if a
/// qubit in none of those registers (scratch) is not zero after one of the
/// circuits.
///
/// `progress` is called after every batch, and stops the run by returning
/// [`ControlFlow::Break`].
///
/// # Determinism
///
/// A report depends on the circuits, the verifier, the options and the build
/// ([`kickmix::build_info`]), and on nothing else. A shot's result depends
/// only on its number: split a range of shots at any multiple of 256, and
/// the reports add up to the single run's, their tallies merging to its
/// tally.
///
/// # Errors
///
/// - [`FuzzError::Options`] if there is no circuit, `first_shot` is not a
///   multiple of 256 or is not below the plan's shots, or no number of shots
///   is given or planned.
/// - [`FuzzError::Circuit`] if a qubit or bit appears twice in a circuit's
///   registers.
/// - [`FuzzError::Verifier`] if the verifier returns an error, misuses a
///   batch, or checks a batch without applying a circuit.
/// - [`FuzzError::Simulator`] if kickmix fails.
pub fn fuzz(
    circuits: &[Circuit],
    verifier: &mut dyn Verifier,
    options: &FuzzOptions,
    progress: &mut dyn FnMut(&Progress) -> ControlFlow<()>,
) -> Result<FuzzReport, FuzzError> {
    if options.first_shot % BATCH as u64 != 0 {
        return Err(FuzzError::Options(
            "first_shot must be a multiple of 256".to_owned(),
        ));
    }
    let summaries = summarize(circuits)?;
    let setup = verifier
        .configure(
            &summaries,
            options.data.as_deref(),
            &options.params,
            &options.seed,
        )
        .map_err(FuzzError::Verifier)?;
    let plan = match setup {
        Setup::Accepted(plan) => plan,
        Setup::Rejected(reason) => {
            return Ok(FuzzReport {
                rejected: Some(reason),
                ..FuzzReport::default()
            });
        }
    };
    let end = last_shot(options, &plan)?;

    let infos = &summaries[0].registers;
    let layout = Layout::new(infos);
    let words = layout.words_per_shot();
    let scratch = scratch_qubits(circuits, &circuits[0].registers());
    let counting = options.count_operations || plan.count_executed;
    let mut sim = if counting {
        Simulator::with_counting(0)
    } else {
        Simulator::new(0)
    };
    sim.configure_for(&circuits[0])?;

    let mut before = vec![0; BATCH * words];
    let mut report = FuzzReport {
        plan,
        executed: counting.then(OpStats::default),
        ..FuzzReport::default()
    };

    let mut first_shot = options.first_shot;
    while first_shot < end {
        let shots = (end - first_shot).min(BATCH as u64) as usize;
        sim.reseed(batch_seed(&options.seed, first_shot));
        sim.clear_for_shot();
        before[..shots * words].fill(0);

        let mut batch = SimBatch {
            sim: &mut sim,
            circuits,
            infos,
            layout: &layout,
            scratch: &scratch,
            shots,
            before: &mut before[..shots * words],
            applied: false,
            dirty: [0; 4],
            executed: report.executed.as_mut(),
            error: None,
        };
        let outcome = verifier.check(&mut batch, first_shot, shots);
        let SimBatch {
            applied,
            dirty,
            error,
            ..
        } = batch;
        if let Some(error) = error {
            return Err(error);
        }
        let outcome = outcome.map_err(FuzzError::Verifier)?;
        if !applied {
            return Err(FuzzError::Verifier(
                "`check` applied no circuit".to_owned().into(),
            ));
        }
        let mask = shot_mask(shots);
        if (outcome.failed.iter().zip(mask)).any(|(failed, mask)| failed & !mask != 0) {
            return Err(FuzzError::Verifier(
                format!("`check` failed shots past the {shots} of its batch").into(),
            ));
        }

        let mut reasons = outcome.reasons.into_iter();
        for shot in 0..shots {
            let by_verifier = outcome.failed[shot / 64] >> (shot % 64) & 1 == 1;
            let scratch_not_zero = dirty[shot / 64] >> (shot % 64) & 1 == 1;
            let reason = if by_verifier { reasons.next() } else { None };
            if !by_verifier && !scratch_not_zero {
                continue;
            }
            report.failed_shots += 1;
            report.verifier_failures += u64::from(by_verifier);
            report.scratch_failures += u64::from(scratch_not_zero);
            if report.failures.len() < options.max_reported {
                let mut after = vec![0; words];
                for index in 0..infos.len() {
                    let value = &mut after[layout.register_words(index)];
                    sim.read_register_into(RegisterId(index as u32), shot, value)?;
                }
                report.failures.push(FailedShot {
                    shot: first_shot + shot as u64,
                    before: before[shot * words..][..words].to_vec(),
                    after,
                    phase: sim.phase(shot)?,
                    by_verifier,
                    scratch_not_zero,
                    reason,
                });
            }
        }
        report.shots += shots as u64;
        first_shot += shots as u64;

        let stop = progress(&Progress {
            shots: report.shots,
            failed_shots: report.failed_shots,
            total_shots: end - options.first_shot,
        });
        if stop.is_break()
            || options
                .max_failures
                .is_some_and(|max| report.failed_shots > max)
        {
            break;
        }
    }
    report.stopped_early = report.shots < end - options.first_shot;
    report.tally = verifier.tally().map_err(FuzzError::Verifier)?;
    Ok(report)
}

/// The verdict on a check, from the runs of [`fuzz`] that make it up.
///
/// `verifier` is a fresh instance of the runs' verifier. It is configured as
/// theirs were, merges `tallies`, those of runs over consecutive ranges in
/// shot order, and concludes from the result and `totals`, the runs' totals
/// added up. A single run is concluded the same way, from its tally alone.
///
/// # Errors
///
/// - [`FuzzError::Options`] if there is no circuit or no tally.
/// - [`FuzzError::Circuit`] as for [`fuzz`].
/// - [`FuzzError::Verifier`] if the verifier returns an error, refuses the
///   circuits, or gives a score that is not a finite number.
pub fn conclude(
    circuits: &[Circuit],
    verifier: &mut dyn Verifier,
    data: Option<&[u8]>,
    params: &str,
    seed: &[u8; 32],
    tallies: &[&str],
    totals: &Totals,
) -> Result<Verdict, FuzzError> {
    let summaries = summarize(circuits)?;
    let setup =
        (verifier.configure(&summaries, data, params, seed)).map_err(FuzzError::Verifier)?;
    if let Setup::Rejected(reason) = setup {
        return Err(FuzzError::Verifier(
            format!("refused the circuits it had taken: {reason}").into(),
        ));
    }
    let Some((first, later)) = tallies.split_first() else {
        return Err(FuzzError::Options(
            "there is no tally to conclude from".to_owned(),
        ));
    };
    let mut tally = (*first).to_owned();
    for later in later {
        tally = verifier.merge(&tally, later).map_err(FuzzError::Verifier)?;
    }
    let verdict = verifier
        .conclude(&tally, totals)
        .map_err(FuzzError::Verifier)?;
    if let Some(score) = verdict.score.filter(|score| !score.is_finite()) {
        return Err(FuzzError::Verifier(
            format!("its score, {score}, is not a finite number").into(),
        ));
    }
    Ok(verdict)
}

/// What the verifier of [`fuzz`] is told of `circuits`.
///
/// # Errors
///
/// [`FuzzError::Options`] if there is no circuit, [`FuzzError::Circuit`] if a
/// qubit or bit appears twice in a circuit's registers.
pub fn summarize(circuits: &[Circuit]) -> Result<Vec<CircuitSummary>, FuzzError> {
    if circuits.is_empty() {
        return Err(FuzzError::Options(
            "there is no circuit to check".to_owned(),
        ));
    }
    let summary = |(index, circuit): (usize, &Circuit)| {
        let registers = register_infos(&circuit.registers()).map_err(|message| {
            FuzzError::Circuit(match circuits.len() {
                1 => message,
                _ => format!("circuit {index}: {message}"),
            })
        })?;
        Ok(CircuitSummary {
            registers,
            // Ids are below 2^29.
            num_qubits: circuit.num_qubits() as u32,
            num_bits: circuit.num_bits() as u32,
            operations: OperationCounts::from(&circuit.stats()),
        })
    };
    circuits.iter().enumerate().map(summary).collect()
}

/// The shot a run ends before.
fn last_shot(options: &FuzzOptions, plan: &Plan) -> Result<u64, FuzzError> {
    let first = options.first_shot;
    let left = match plan.shots {
        Some(planned) if first >= planned => {
            return Err(FuzzError::Options(format!(
                "the verifier plans {planned} shots, and the run starts at shot {first}"
            )));
        }
        planned => planned.map(|planned| planned - first),
    };
    let shots = match (options.shots, left) {
        (Some(asked), Some(left)) => asked.min(left),
        (Some(asked), None) => asked,
        (None, Some(left)) => left,
        (None, None) => {
            return Err(FuzzError::Options(
                "the verifier plans no number of shots, so the run must give one".to_owned(),
            ));
        }
    };
    first
        .checked_add(shots)
        .ok_or_else(|| FuzzError::Options("first_shot + shots overflows".to_owned()))
}

/// The registers as the verifier sees them. An element that appears twice
/// would be written twice, so it is refused.
fn register_infos(registers: &[Register]) -> Result<Vec<RegisterInfo>, String> {
    let mut seen = HashSet::new();
    let mut infos = Vec::with_capacity(registers.len());
    for (index, register) in registers.iter().enumerate() {
        let mut elements = Vec::with_capacity(register.contents.len());
        for element in &register.contents {
            let element = match element {
                QubitOrBit::Qubit(qubit) => Element::Qubit(qubit.0),
                QubitOrBit::Bit(bit) => Element::Bit(bit.0),
            };
            if !seen.insert(element) {
                let element = match element {
                    Element::Qubit(qubit) => format!("q{qubit}"),
                    Element::Bit(bit) => format!("b{bit}"),
                };
                return Err(format!("{element} appears more than once in the registers"));
            }
            elements.push(element);
        }
        infos.push(RegisterInfo {
            name: if register.name.is_empty() {
                format!("r{index}")
            } else {
                register.name.clone()
            },
            elements,
        });
    }
    Ok(infos)
}

/// The qubits of any of the circuits that are in none of `registers`.
fn scratch_qubits(circuits: &[Circuit], registers: &[Register]) -> Vec<QubitId> {
    let num_qubits = circuits.iter().map(Circuit::num_qubits).max();
    let mut in_register = vec![false; num_qubits.unwrap_or_default()];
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

/// The bits of the first `shots` shots of a batch.
fn shot_mask(shots: usize) -> [u64; 4] {
    std::array::from_fn(|word| match shots.saturating_sub(word * 64) {
        0 => 0,
        bits @ 1..64 => (1 << bits) - 1,
        _ => u64::MAX,
    })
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

/// One batch of the simulator, as a verifier drives it.
struct SimBatch<'a> {
    sim: &'a mut Simulator,
    circuits: &'a [Circuit],
    /// The registers of the first circuit, which the simulator holds.
    infos: &'a [RegisterInfo],
    layout: &'a Layout,
    scratch: &'a [QubitId],
    shots: usize,
    /// What the registers held when a circuit was first applied, shot by
    /// shot as `layout` lays them out.
    before: &'a mut [u64],
    applied: bool,
    /// The shots in which a scratch qubit was not zero after a circuit.
    dirty: [u64; 4],
    executed: Option<&'a mut OpStats>,
    /// The first error, which ends the run.
    error: Option<FuzzError>,
}

impl SimBatch<'_> {
    /// Ends the batch with `error`, unless an earlier one already did.
    fn fail<T>(&mut self, error: FuzzError) -> Result<T, VerifierError> {
        Err(self.error.get_or_insert(error).to_string().into())
    }

    fn misuse<T>(&mut self, message: String) -> Result<T, VerifierError> {
        self.fail(FuzzError::Verifier(message.into()))
    }

    fn simulated<T>(&mut self, result: kickmix::Result<T>) -> Result<T, VerifierError> {
        result.or_else(|error| self.fail(FuzzError::Simulator(error)))
    }

    /// Fails once the batch has failed.
    fn live(&self) -> Result<(), VerifierError> {
        match &self.error {
            Some(error) => Err(error.to_string().into()),
            None => Ok(()),
        }
    }

    /// The words one shot of `register` takes.
    fn words(&mut self, register: usize) -> Result<usize, VerifierError> {
        self.live()?;
        match self.infos.get(register) {
            Some(info) => Ok((info.bits() as usize).div_ceil(64)),
            None => {
                let registers = self.infos.len();
                self.misuse(format!(
                    "there is no register {register}: there are {registers}"
                ))
            }
        }
    }
}

impl Batch for SimBatch<'_> {
    fn write(&mut self, register: usize, values: &[u64]) -> Result<(), VerifierError> {
        let words = self.words(register)?;
        if values.len() != self.shots * words {
            let (given, shots) = (values.len(), self.shots);
            return self.misuse(format!(
                "{given} words were written to register {register}, which takes {words} in \
                 each of {shots} shots"
            ));
        }
        if words == 0 {
            return Ok(());
        }
        let bits = self.infos[register].bits();
        let above = |value: &[u64]| bits % 64 != 0 && value[words - 1] >> (bits % 64) != 0;
        if values.chunks_exact(words).any(above) {
            return self.misuse(format!(
                "a bit above the {bits} of register {register} was written"
            ));
        }
        let id = RegisterId(register as u32);
        for (shot, value) in values.chunks_exact(words).enumerate() {
            let written = self.sim.write_register(id, shot, value);
            self.simulated(written)?;
        }
        if !self.applied {
            let range = self.layout.register_words(register);
            let per_shot = self.layout.words_per_shot();
            for (shot, value) in values.chunks_exact(words).enumerate() {
                self.before[shot * per_shot..][range.clone()].copy_from_slice(value);
            }
        }
        Ok(())
    }

    fn apply(&mut self, circuit: usize) -> Result<(), VerifierError> {
        self.live()?;
        let circuits = self.circuits;
        let Some(applied) = circuits.get(circuit) else {
            let circuits = self.circuits.len();
            return self.misuse(format!(
                "there is no circuit {circuit}: there are {circuits}"
            ));
        };
        let ran = self.sim.apply(applied);
        self.simulated(ran)?;
        self.applied = true;
        let dirty = self.sim.or_qubit_shots(self.scratch);
        let dirty = self.simulated(dirty)?;
        for (own, dirty) in self.dirty.iter_mut().zip(dirty) {
            *own |= dirty;
        }
        // Drained after every circuit: kickmix caps what its counters hold.
        if let Some(executed) = &mut self.executed {
            let counted = self.sim.add_executed(self.shots, executed);
            self.simulated(counted)?;
            self.sim.clear_executed();
        }
        Ok(())
    }

    fn read(&mut self, register: usize) -> Result<Vec<u64>, VerifierError> {
        let words = self.words(register)?;
        let mut values = vec![0; self.shots * words];
        if words > 0 {
            let id = RegisterId(register as u32);
            for (shot, value) in values.chunks_exact_mut(words).enumerate() {
                let read = self.sim.read_register_into(id, shot, value);
                self.simulated(read)?;
            }
        }
        Ok(values)
    }

    fn phases(&mut self) -> Result<Vec<u128>, VerifierError> {
        self.live()?;
        let mut phases = Vec::with_capacity(self.shots);
        for shot in 0..self.shots {
            let phase = self.sim.phase(shot);
            phases.push(self.simulated(phase)?.to_bits());
        }
        Ok(phases)
    }

    fn clear(&mut self) -> Result<(), VerifierError> {
        self.live()?;
        self.sim.clear_for_shot();
        if !self.applied {
            self.before.fill(0);
        }
        Ok(())
    }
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

    #[test]
    fn masks_the_shots_of_a_batch() {
        assert_eq!(shot_mask(256), [u64::MAX; 4]);
        assert_eq!(shot_mask(0), [0; 4]);
        assert_eq!(shot_mask(65), [u64::MAX, 1, 0, 0]);
        assert_eq!(shot_mask(128), [u64::MAX, u64::MAX, 0, 0]);
    }
}
