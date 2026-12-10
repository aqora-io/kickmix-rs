use kickmix::{Angle, OpStats};

/// How far a run has got, given to the progress callback after every batch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Progress {
    /// The shots run so far in this call.
    pub shots: u64,
    /// The shots that failed so far in this call.
    pub failed_shots: u64,
}

/// What [`fuzz`](crate::fuzz) found.
///
/// The report is counts. Confidence bounds and scores are the caller's.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FuzzReport {
    /// The verifier's reason for refusing the circuit's registers. When set,
    /// nothing ran.
    pub rejected: Option<String>,
    /// The shots run.
    pub shots: u64,
    /// The shots that failed, for either reason.
    pub failed_shots: u64,
    /// The shots the verifier flagged.
    pub verifier_failures: u64,
    /// The shots that left a scratch qubit at 1.
    pub scratch_failures: u64,
    /// The first failing shots in detail, up to `max_reported`.
    pub failures: Vec<FailedShot>,
    /// Whether the run stopped before the last shot asked for.
    pub stopped_early: bool,
    /// The operations executed, summed over the shots run. `None` unless
    /// `count_operations` was set.
    pub executed: Option<OpStats>,
}

/// One failing shot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FailedShot {
    /// The shot's number.
    pub shot: u64,
    /// The shot's words of `inputs`.
    pub inputs: Vec<u64>,
    /// The shot's words of `outputs`.
    pub outputs: Vec<u64>,
    /// The phase the shot ended with.
    pub phase: Angle,
    /// Whether the verifier flagged the shot.
    pub by_verifier: bool,
    /// Whether a scratch qubit was left at 1.
    pub scratch_not_zero: bool,
}
