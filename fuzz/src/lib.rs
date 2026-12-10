#![cfg_attr(feature = "sim", doc = include_str!("../README.md"))]
#![cfg_attr(
    not(feature = "sim"),
    doc = "The verifier interface of kickmix-fuzz, without the fuzz loop."
)]
#![warn(missing_docs)]

#[cfg(feature = "sim")]
mod error;
mod layout;
#[cfg(feature = "sim")]
mod report;
#[cfg(feature = "sim")]
mod run;

#[cfg(feature = "sim")]
pub use error::FuzzError;
pub use layout::{Layout, RegisterInfo};
#[cfg(feature = "sim")]
pub use report::{FailedShot, FuzzReport, Progress};
#[cfg(feature = "sim")]
pub use run::{FuzzOptions, fuzz};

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
