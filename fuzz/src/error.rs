use std::error::Error;
use std::fmt;

use crate::VerifierError;

/// Why [`fuzz`](crate::fuzz) could not produce a report.
///
/// The variants tell apart whose fault it was: the circuit's
/// ([`Circuit`](Self::Circuit), [`Simulator`](Self::Simulator)), the caller's
/// ([`Options`](Self::Options)) or the verifier's ([`Verifier`](Self::Verifier)).
#[derive(Debug)]
pub enum FuzzError {
    /// The circuit's registers can't be fuzzed.
    Circuit(String),
    /// kickmix failed on the circuit.
    Simulator(kickmix::Error),
    /// The options are invalid.
    Options(String),
    /// The verifier returned an error.
    Verifier(VerifierError),
}

impl fmt::Display for FuzzError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Circuit(message) => write!(f, "the circuit can't be fuzzed: {message}"),
            Self::Simulator(error) => write!(f, "the simulator failed: {error}"),
            Self::Options(message) => write!(f, "invalid options: {message}"),
            Self::Verifier(error) => write!(f, "the verifier failed: {error}"),
        }
    }
}

impl Error for FuzzError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Simulator(error) => Some(error),
            Self::Verifier(error) => Some(&**error),
            Self::Circuit(_) | Self::Options(_) => None,
        }
    }
}

impl From<kickmix::Error> for FuzzError {
    fn from(error: kickmix::Error) -> Self {
        Self::Simulator(error)
    }
}
