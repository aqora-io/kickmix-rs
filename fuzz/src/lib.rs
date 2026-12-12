#![cfg_attr(feature = "sim", doc = include_str!("../README.md"))]
#![cfg_attr(
    not(feature = "sim"),
    doc = "The verifier interface of kickmix-fuzz, without the fuzz loop."
)]
#![warn(missing_docs)]

mod counts;
#[cfg(feature = "sim")]
mod error;
mod layout;
#[cfg(feature = "sim")]
mod report;
#[cfg(feature = "sim")]
mod run;

pub use counts::{OperationCount, OperationCounts};
#[cfg(feature = "sim")]
pub use error::FuzzError;
pub use layout::{Element, Layout, RegisterInfo};
#[cfg(feature = "sim")]
pub use report::{FailedShot, FuzzReport, Progress};
#[cfg(feature = "sim")]
pub use run::{FuzzOptions, conclude, fuzz, summarize};

/// The most shots a [`Batch`] runs together. Runs are split into batches of
/// this many shots, the first numbered a multiple of it.
pub const BATCH: usize = 256;

/// What a verifier is told of a circuit it checks.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CircuitSummary {
    /// The registers, in the circuit's order.
    pub registers: Vec<RegisterInfo>,
    /// The number of qubits, one more than the highest qubit id.
    pub num_qubits: u32,
    /// The number of classical bits, one more than the highest bit id.
    pub num_bits: u32,
    /// The operations of the circuit as written.
    pub operations: OperationCounts,
}

/// What a verifier asks of a run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Plan {
    /// The number of shots of the whole check, from shot 0, if it has one. A
    /// run asked for more stops there, and runs over consecutive ranges that
    /// cover it make up the check.
    pub shots: Option<u64>,
    /// Whether [`Verifier::conclude`] needs the operations the shots executed,
    /// which slows the simulation.
    pub count_executed: bool,
}

/// A verifier's answer to the circuits it is given.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Setup {
    /// The verifier can check these circuits, so.
    Accepted(Plan),
    /// They don't fit the task, for this reason. Nothing is run.
    Rejected(String),
}

/// A verifier's judgement of one batch.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Outcome {
    /// Bit `s % 64` of word `s / 64` is set when shot `s` of the batch failed.
    pub failed: [u64; 4],
    /// Why, for the first shots `failed` flags, in their order: as many as the
    /// verifier cares to say, which may be none.
    pub reasons: Vec<String>,
}

/// What the shots of a check came to, as [`Verifier::conclude`] is told.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Totals {
    /// The shots run.
    pub shots: u64,
    /// The shots that failed, for either reason.
    pub failed_shots: u64,
    /// The shots the verifier failed.
    pub verifier_failures: u64,
    /// The shots that left a scratch qubit at 1.
    pub scratch_failures: u64,
    /// The operations the shots executed, summed over them, if they were
    /// counted.
    pub executed: Option<OperationCounts>,
}

impl Totals {
    /// Adds the totals of another range of shots of the same check. The
    /// executed operations stay only if both counted them.
    pub fn add(&mut self, other: &Totals) {
        self.shots += other.shots;
        self.failed_shots += other.failed_shots;
        self.verifier_failures += other.verifier_failures;
        self.scratch_failures += other.scratch_failures;
        self.executed = match (self.executed.take(), &other.executed) {
            (Some(mut executed), Some(other)) => {
                executed += other;
                Some(executed)
            }
            _ => None,
        };
    }
}

/// How a check came out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// The circuit does the task.
    Passed,
    /// It does not.
    Failed,
    /// The shots run do not settle it, such as those of part of a check.
    Undecided,
}

/// A verifier's conclusion about a check.
#[derive(Debug, Clone, PartialEq)]
pub struct Verdict {
    /// Whether the circuit passed.
    pub status: Status,
    /// The circuit's score on the task, if the task has one.
    pub score: Option<f64>,
    /// One line for people: why it failed, or what it scored.
    pub message: Option<String>,
    /// What the verifier found, as JSON, for people and programs.
    pub summary: String,
}

/// The error a [`Verifier`] returns when it cannot do its job, or a
/// [`Batch`] when it is misused. A circuit that is wrong is not an error: it
/// fails shots.
pub type VerifierError = Box<dyn std::error::Error + Send + Sync>;

/// The shots of one batch, which a verifier runs the circuits on.
///
/// Every shot has its own value of every qubit and bit and its own phase; all
/// start at zero. Registers are those of the check's first circuit, by
/// index. A register's `values` hold the shots one after the other, each in
/// `ceil(bits / 64)` little-endian words: bit `i` of a shot's value is element
/// `i` of the register. A phase is a fraction of a turn times 2¹²⁸.
///
/// A misuse, such as a register that does not exist or values of the wrong
/// length, is an error, and fails the run.
pub trait Batch {
    /// Sets a register in every shot. No bit may be set above its width.
    fn write(&mut self, register: usize, values: &[u64]) -> Result<(), VerifierError>;

    /// Runs circuit `circuit` of the check on every shot.
    ///
    /// Afterwards every scratch qubit, a qubit in none of the registers, must
    /// be zero: a shot where one isn't fails.
    fn apply(&mut self, circuit: usize) -> Result<(), VerifierError>;

    /// A register's value in every shot.
    fn read(&mut self, register: usize) -> Result<Vec<u64>, VerifierError>;

    /// Every shot's phase.
    fn phases(&mut self) -> Result<Vec<u128>, VerifierError>;

    /// Sets every qubit, bit and phase of every shot to zero.
    fn clear(&mut self) -> Result<(), VerifierError>;
}

/// A task circuits are checked against: it runs them on inputs of its
/// choosing, judges each shot, and concludes from all of them.
///
/// [`fuzz`] calls `configure` once, then `check` for each batch in shot
/// order, then `tally`. [`conclude`] calls `configure` on another instance,
/// then `merge` over the tallies of consecutive runs, then `conclude`.
///
/// For runs to repeat and split, `check`'s answer for a shot may depend on
/// the shot's number, the seed, the circuits, the data and the params, and on
/// nothing else. What depends on several shots goes in the tally: a fold over the
/// batches in shot order, which `merge` continues from the tallies of two
/// consecutive ranges, and which must not depend on where a range was split.
pub trait Verifier {
    /// Reads what the circuits are, the run's `data`, if it has any, and its
    /// `params`. The seed is the run's, for the inputs the verifier draws.
    fn configure(
        &mut self,
        circuits: &[CircuitSummary],
        data: Option<&[u8]>,
        params: &str,
        seed: &[u8; 32],
    ) -> Result<Setup, VerifierError>;

    /// Runs and judges the `shots` shots of `batch`, the first of them
    /// numbered `first_shot`. It must apply a circuit.
    fn check(
        &mut self,
        batch: &mut dyn Batch,
        first_shot: u64,
        shots: usize,
    ) -> Result<Outcome, VerifierError>;

    /// What the batches so far came to, as JSON.
    fn tally(&mut self) -> Result<String, VerifierError>;

    /// The tally of two consecutive ranges of shots, the earlier first.
    fn merge(&mut self, earlier: &str, later: &str) -> Result<String, VerifierError>;

    /// The verdict on a check whose shots came to `tally` and `totals`.
    fn conclude(&mut self, tally: &str, totals: &Totals) -> Result<Verdict, VerifierError>;
}
