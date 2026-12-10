#![doc = include_str!("../README.md")]
#![warn(missing_docs)]

mod circuit;
mod error;
mod id;
mod op;
mod sim;
mod stats;

pub use circuit::{Circuit, Register};
pub use error::{Error, Result};
pub use id::{BitId, QubitId, QubitOrBit, RegisterId};
pub use op::{Angle, Op, OpKind, Ops};
pub use sim::Simulator;
pub use stats::OpStats;

/// The implementation of the 256-bit word the simulator was compiled with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum B256 {
    /// AVX instructions.
    Avx,
    /// Portable code on four 64-bit words.
    Polyfill,
}

/// What this build of kickmix was compiled from, from [`build_info`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BuildInfo {
    /// The upstream tag of the bundled C++ source.
    pub upstream_tag: &'static str,
    /// The upstream commit of the bundled C++ source.
    pub upstream_commit: &'static str,
    /// The 256-bit word implementation.
    pub b256: B256,
}

/// Describes this build.
///
/// The simulator's random stream depends on the 256-bit word implementation:
/// the same seed gives other measurement outcomes under another one. A caller
/// that promises repeatable runs should record this next to its results.
pub fn build_info() -> BuildInfo {
    BuildInfo {
        upstream_tag: kickmix_sys::UPSTREAM_TAG,
        upstream_commit: kickmix_sys::UPSTREAM_COMMIT,
        b256: if kickmix_sys::ffi::b256_is_avx() {
            B256::Avx
        } else {
            B256::Polyfill
        },
    }
}
