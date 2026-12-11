use std::ops::{AddAssign, RangeBounds};

/// The operations of one type, by kickmix's name without `_IF`: `CCX` counts
/// `CCX_IF` too.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OperationCount {
    /// The type's name, such as `CCX` or `Z_POW`.
    pub name: String,
    /// The operations of the type, conditional or not.
    pub count: u64,
    /// Those of them that are conditional.
    pub conditional: u64,
}

/// How many operations of each type there are: those of a circuit as
/// written, or those shots executed, summed over them. An executed
/// conditional operation counts only in the shots where its condition held.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct OperationCounts {
    /// The types that occur, by name.
    pub operations: Vec<OperationCount>,
    /// Entry `l` counts the `Z_POW` operations, conditional or not, whose
    /// angle is at level `l` of the Clifford hierarchy: 0 for no rotation, 1
    /// for `Z`, 2 for `S`, 3 for `T`, up to 128. The levels past the last
    /// entry have none.
    pub z_pow_levels: Vec<u64>,
}

impl OperationCounts {
    /// The operations of the type called `name`, conditional or not.
    pub fn count(&self, name: &str) -> u64 {
        self.find(name).map_or(0, |found| found.count)
    }

    /// The conditional operations of the type called `name`.
    pub fn conditional(&self, name: &str) -> u64 {
        self.find(name).map_or(0, |found| found.conditional)
    }

    fn find(&self, name: &str) -> Option<&OperationCount> {
        let found = self
            .operations
            .binary_search_by(|own| own.name.as_str().cmp(name));
        found.ok().map(|index| &self.operations[index])
    }

    /// The `CCX`, `CCZ` and `CSWAP` operations, conditional or not.
    pub fn num_toffoli_like(&self) -> u64 {
        ["CCX", "CCZ", "CSWAP"]
            .map(|name| self.count(name))
            .iter()
            .sum()
    }

    /// The `Z_POW` operations at level 3 of the Clifford hierarchy, such as a
    /// `T`.
    pub fn num_t_like(&self) -> u64 {
        self.num_z_pow(3..=3)
    }

    /// The `Z_POW` operations, conditional or not, at one of the given levels
    /// of the Clifford hierarchy: `num_z_pow(4..)` counts those that are
    /// neither Clifford nor T.
    pub fn num_z_pow(&self, levels: impl RangeBounds<u32>) -> u64 {
        (0u32..)
            .zip(&self.z_pow_levels)
            .filter(|(level, _)| levels.contains(level))
            .map(|(_, count)| count)
            .sum()
    }
}

impl AddAssign<&OperationCounts> for OperationCounts {
    fn add_assign(&mut self, other: &OperationCounts) {
        for added in &other.operations {
            match (self.operations).binary_search_by(|own| own.name.cmp(&added.name)) {
                Ok(index) => {
                    self.operations[index].count += added.count;
                    self.operations[index].conditional += added.conditional;
                }
                Err(index) => self.operations.insert(index, added.clone()),
            }
        }
        if self.z_pow_levels.len() < other.z_pow_levels.len() {
            self.z_pow_levels.resize(other.z_pow_levels.len(), 0);
        }
        for (own, added) in self.z_pow_levels.iter_mut().zip(&other.z_pow_levels) {
            *own += added;
        }
    }
}

#[cfg(feature = "sim")]
impl From<&kickmix::OpStats> for OperationCounts {
    fn from(stats: &kickmix::OpStats) -> Self {
        use kickmix::OpKind;
        let mut operations = Vec::new();
        for kind in OpKind::ALL {
            if kind.name().ends_with("_IF") {
                continue;
            }
            // The conditional form sets the top bit, and is named with `_IF`:
            // `PUSH_CONDITION` is not a conditional `POP_CONDITION`.
            let conditional = OpKind::from_u8(kind as u8 | 0x80)
                .filter(|form| form.name().strip_suffix("_IF") == Some(kind.name()))
                .map_or(0, |form| stats.count(form));
            let count = stats.count(kind) + conditional;
            if count > 0 {
                operations.push(OperationCount {
                    name: kind.name().to_owned(),
                    count,
                    conditional,
                });
            }
        }
        operations.sort_by(|a: &OperationCount, b| a.name.cmp(&b.name));
        let mut z_pow_levels: Vec<u64> = (0..=128)
            .map(|level| stats.num_z_pow(level..=level))
            .collect();
        let used = z_pow_levels.iter().rposition(|&count| count != 0);
        z_pow_levels.truncate(used.map_or(0, |last| last + 1));
        OperationCounts {
            operations,
            z_pow_levels,
        }
    }
}
