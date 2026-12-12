# kickmix-fuzz

A fuzz loop for [kickmix](https://crates.io/crates/kickmix) circuits. A verifier runs circuits on inputs of its choosing, 256 shots at a time, judges every shot, and concludes whether the circuits do its task.

A [`Verifier`] is the task. For each [`Batch`] of shots it writes registers, applies any of the circuits it was given, reads registers and phases back, and says which shots failed and why. It keeps a tally of what depends on more than one shot, such as the worst error seen, and concludes from it: passed, failed or undecided, with a score if the task has one. [`fuzz`] does the rest:

- It runs the batches in shot order, and fails any shot that leaves a qubit outside every register at 1 after a circuit.
- It counts the operations the shots executed when the verifier or the caller asks, which is the cost of a circuit whose clean-up depends on measurements.
- It returns counts, the first failing shots and the verifier's tally. [`conclude`] turns the tallies of one or more runs into the verdict.

## Example

```rust
use std::ops::ControlFlow;

use kickmix::Circuit;
use kickmix_fuzz::{
    Batch, CircuitSummary, FuzzOptions, Outcome, Plan, Setup, Status, Totals, Verdict, Verifier,
    VerifierError, conclude, fuzz,
};

/// Expects the one register to come out one higher than it went in, with no
/// phase, for every value it can hold once.
#[derive(Default)]
struct Increment {
    bits: u32,
}

impl Verifier for Increment {
    fn configure(
        &mut self,
        circuits: &[CircuitSummary],
        _data: Option<&[u8]>,
        _params: &str,
        _seed: &[u8; 32],
    ) -> Result<Setup, VerifierError> {
        match &circuits[0].registers[..] {
            [register] if register.bits() < 32 && register.holds_qubits() => {
                self.bits = register.bits();
                let shots = Some(1 << self.bits);
                Ok(Setup::Accepted(Plan { shots, count_executed: false }))
            }
            _ => Ok(Setup::Rejected("expected one register of fewer than 32 qubits".to_owned())),
        }
    }

    fn check(
        &mut self,
        batch: &mut dyn Batch,
        first_shot: u64,
        shots: usize,
    ) -> Result<Outcome, VerifierError> {
        // One register of one word: a shot's value is one word.
        let inputs: Vec<u64> = (first_shot..).take(shots).collect();
        batch.write(0, &inputs)?;
        batch.apply(0)?;
        let outputs = batch.read(0)?;
        let phases = batch.phases()?;
        let mut outcome = Outcome::default();
        for shot in 0..shots {
            let expected = (inputs[shot] + 1) % (1 << self.bits);
            if outputs[shot] != expected || phases[shot] != 0 {
                outcome.failed[shot / 64] |= 1 << (shot % 64);
                outcome.reasons.push(format!("{} became {}", inputs[shot], outputs[shot]));
            }
        }
        Ok(outcome)
    }

    // Every shot stands alone: there is nothing to tally.
    fn tally(&mut self) -> Result<String, VerifierError> {
        Ok("null".to_owned())
    }

    fn merge(&mut self, _earlier: &str, _later: &str) -> Result<String, VerifierError> {
        Ok("null".to_owned())
    }

    fn conclude(&mut self, _tally: &str, totals: &Totals) -> Result<Verdict, VerifierError> {
        let status = match (totals.failed_shots, totals.shots == 1 << self.bits) {
            (0, true) => Status::Passed,
            (0, false) => Status::Undecided,
            _ => Status::Failed,
        };
        Ok(Verdict { status, score: None, message: None, summary: "{}".to_owned() })
    }
}

let circuits = [Circuit::from_kmx(
    "APPEND_TO_REGISTER q0 r0
     APPEND_TO_REGISTER q1 r0
     APPEND_TO_REGISTER q2 r0
     CCX q0 q1 q2
     CX q0 q1
     X q0",
)?];
let options = FuzzOptions { max_reported: 3, ..FuzzOptions::default() };
let report = fuzz(&circuits, &mut Increment::default(), &options, &mut |_| {
    ControlFlow::Continue(())
})?;
assert_eq!(report.shots, 8);
assert_eq!(report.failed_shots, 0);

let tallies = [report.tally.as_str()];
let verdict = conclude(&circuits, &mut Increment::default(), None, "", &options.seed, &tallies, &report.totals())?;
assert_eq!(verdict.status, Status::Passed);
# Ok::<(), kickmix_fuzz::FuzzError>(())
```

## What the loop enforces

- **Registers are the interface.** The simulator holds the registers of the first circuit throughout, and a [`Batch`] writes and reads them by index. The verifier is told every circuit's registers, which may differ, and decides whether that matters. An unnamed register is called `r<k>`, `k` being its index. A qubit or bit that appears twice in a circuit's registers is an error.
- **What else the verifier is told.** A [`CircuitSummary`] gives, besides the registers and their elements, the circuit's qubit and bit counts and its [`OperationCounts`]: each type of operation with its conditional form folded in and also counted apart, and the `Z_POW` operations by level of the Clifford hierarchy. A task that forbids a gate, or wants a register of qubits, can refuse the circuits in `configure`.
- **Scratch returns to zero.** A qubit in none of the registers starts at zero and must read zero after every circuit applied. Classical bits in no register are ignored.
- **A batch is used as documented.** Writing a register that does not exist, values of the wrong length or bits above a register's width, applying a circuit that does not exist, or checking a batch without applying a circuit, fails the run.
- **Call order.** `configure` once, then `check` for each batch in shot order, then `tally`. [`conclude`] configures another instance, then calls `merge` and `conclude`.
- **The plan.** A verifier may plan the number of shots of its whole check, which a run then never goes past, and ask for the executed operations.

## Repeatable and splittable runs

A report depends on the circuits, the verifier, the options and the build, and on nothing else: no clock, thread count or address reaches it, and `fuzz` runs on one thread.

A shot's result depends only on its number. The verifier is given absolute shot numbers and the seed, and every batch of 256 reseeds the simulator with the first 8 bytes, as a little-endian `u64`, of

```text
SHA-256("kickmix-fuzz/v1/sim" ‖ seed ‖ first shot of the batch as u64 LE)
```

So a range of shots can be split at any multiple of 256 and run in pieces: their counts add up to the counts of the whole, and their tallies merge to its tally, for a verifier that keeps what depends on several shots in its tally alone. This is why `first_shot` must be a multiple of 256.

The build is an input too: the same seed gives other measurement outcomes when the C++ is compiled with another 256-bit word. `kickmix::build_info` reports which one is in use.

## Features

- **`sim`** (default): the fuzz loop and its simulator. Without it the crate is the [`Verifier`] interface, its types and its [`Layout`] alone, which also build for targets kickmix does not, such as WebAssembly.

## License

Apache-2.0.
