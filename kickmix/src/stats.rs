use std::fmt;
use std::ops::{AddAssign, RangeBounds};

use crate::OpKind;
use crate::op::angle_from_words;

const LEVELS: usize = 129;

/// How many operations of each type there are.
///
/// The same counts describe a circuit as written ([`Circuit::stats`]) and the
/// operations a simulator executed, summed over shots
/// ([`Simulator::add_executed`]). The definitions are those of the Python
/// package's `OperationStatistics`.
///
/// [`Circuit::stats`]: crate::Circuit::stats
/// [`Simulator::add_executed`]: crate::Simulator::add_executed
#[derive(Clone, PartialEq, Eq)]
pub struct OpStats {
    ops: [u64; 256],
    z_pow_levels: [u64; LEVELS],
}

impl OpStats {
    pub(crate) fn of_circuit(op_types: &[u8], angle_words: &[u64]) -> Self {
        let mut stats = Self::default();
        let mut angles = angle_words.chunks_exact(2);
        for &byte in op_types {
            stats.ops[usize::from(byte)] += 1;
            if byte == OpKind::ZPow as u8 || byte == OpKind::ZPowIf as u8 {
                if let Some(words) = angles.next() {
                    let level = angle_from_words(words).clifford_hierarchy_level();
                    stats.z_pow_levels[level as usize] += 1;
                }
            }
        }
        stats
    }

    /// The counts by operation byte and by `Z_POW` level, for the simulator to add to.
    pub(crate) fn counts_mut(&mut self) -> (&mut [u64], &mut [u64]) {
        (&mut self.ops, &mut self.z_pow_levels)
    }

    /// The number of operations of one type.
    ///
    /// A conditional type is counted apart: `count(OpKind::Ccx)` leaves out
    /// `CCX_IF`.
    pub fn count(&self, kind: OpKind) -> u64 {
        self.ops[kind as usize]
    }

    /// The number of operations of every type together.
    pub fn num_instructions(&self) -> u64 {
        self.ops.iter().sum()
    }

    /// The number of `CCX`, `CCZ` and `CSWAP` operations, conditional or not.
    pub fn num_toffoli_like(&self) -> u64 {
        use OpKind::*;
        [Ccx, CcxIf, Ccz, CczIf, Cswap, CswapIf]
            .into_iter()
            .map(|kind| self.count(kind))
            .sum()
    }

    /// The number of `Z_POW` operations at level 3 of the Clifford hierarchy,
    /// such as a `T` gate.
    pub fn num_t_like(&self) -> u64 {
        self.num_z_pow(3..=3)
    }

    /// The number of Toffoli-like operations plus the `Z_POW` operations at
    /// level 3 or above.
    pub fn num_non_clifford(&self) -> u64 {
        self.num_toffoli_like() + self.num_z_pow(3..)
    }

    /// The number of `Z_POW` operations, conditional or not, whose angle is at
    /// one of the given levels of the Clifford hierarchy (see
    /// [`Angle::clifford_hierarchy_level`](crate::Angle::clifford_hierarchy_level)).
    pub fn num_z_pow(&self, levels: impl RangeBounds<u32>) -> u64 {
        (0u32..)
            .zip(&self.z_pow_levels)
            .filter(|(level, _)| levels.contains(level))
            .map(|(_, count)| count)
            .sum()
    }
}

impl Default for OpStats {
    fn default() -> Self {
        Self {
            ops: [0; 256],
            z_pow_levels: [0; LEVELS],
        }
    }
}

impl AddAssign<&OpStats> for OpStats {
    fn add_assign(&mut self, other: &OpStats) {
        for (count, added) in self.ops.iter_mut().zip(&other.ops) {
            *count += added;
        }
        for (count, added) in self.z_pow_levels.iter_mut().zip(&other.z_pow_levels) {
            *count += added;
        }
    }
}

/// Shows the counts that are not zero.
impl fmt::Debug for OpStats {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut map = f.debug_map();
        for kind in OpKind::ALL {
            if self.count(kind) != 0 {
                map.entry(&kind.name(), &self.count(kind));
            }
        }
        for (level, count) in self.z_pow_levels.iter().enumerate() {
            if *count != 0 {
                map.entry(&format_args!("Z_POW level {level}"), count);
            }
        }
        map.finish()
    }
}
