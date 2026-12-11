use kickmix::{Angle, OpStats};

use crate::{OperationCounts, Plan, Totals};

/// How far a run has got, given to the progress callback after every batch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Progress {
    /// The shots run so far in this call.
    pub shots: u64,
    /// The shots that failed so far in this call.
    pub failed_shots: u64,
    /// The shots this call sets out to run: those asked for, or fewer where
    /// the verifier's plan ends. A run that stops early runs fewer.
    pub total_shots: u64,
}

/// What [`fuzz`](crate::fuzz) found.
///
/// The report is counts and the verifier's tally. The verdict comes from
/// [`conclude`](crate::conclude).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FuzzReport {
    /// The verifier's reason for refusing the circuits. When set, nothing
    /// ran, and the report holds nothing else.
    pub rejected: Option<String>,
    /// What the verifier asked of the run.
    pub plan: Plan,
    /// The shots run.
    pub shots: u64,
    /// The shots that failed, for either reason.
    pub failed_shots: u64,
    /// The shots the verifier failed.
    pub verifier_failures: u64,
    /// The shots that left a scratch qubit at 1.
    pub scratch_failures: u64,
    /// The first failing shots in detail, up to `max_reported`.
    pub failures: Vec<FailedShot>,
    /// Whether the run stopped before the last shot it set out to run.
    pub stopped_early: bool,
    /// The operations executed, summed over the shots run. `None` unless the
    /// run or the plan asked to count them.
    pub executed: Option<OpStats>,
    /// The verifier's tally of the shots run.
    pub tally: String,
}

impl FuzzReport {
    /// What the shots came to, as [`conclude`](crate::conclude) takes it.
    pub fn totals(&self) -> Totals {
        Totals {
            shots: self.shots,
            failed_shots: self.failed_shots,
            verifier_failures: self.verifier_failures,
            scratch_failures: self.scratch_failures,
            executed: self.executed.as_ref().map(OperationCounts::from),
        }
    }
}

/// One failing shot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FailedShot {
    /// The shot's number.
    pub shot: u64,
    /// The registers of the first circuit, laid out as [`Layout`](crate::Layout)
    /// says, as they were when the batch first applied a circuit.
    pub before: Vec<u64>,
    /// The registers, as they were when the verifier's `check` returned.
    pub after: Vec<u64>,
    /// The phase, as it was when `check` returned.
    pub phase: Angle,
    /// Whether the verifier failed the shot.
    pub by_verifier: bool,
    /// Whether a scratch qubit was left at 1 after one of the circuits.
    pub scratch_not_zero: bool,
    /// Why the verifier failed it, if it said.
    pub reason: Option<String>,
}
