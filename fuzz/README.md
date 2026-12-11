# kickmix-fuzz

A fuzz loop for [kickmix](https://crates.io/crates/kickmix) circuits. It runs a circuit on sampled inputs, 256 shots at a time, and reports the shots a verifier rejects.

A [`Verifier`] is the task the circuit is checked against. It chooses the inputs of each shot and judges the outputs and the phase. [`fuzz`] does the rest:

- It writes the inputs into the circuit's registers, runs the circuit and reads the registers and each shot's phase back.
- It fails any shot that leaves a qubit outside every register at 1.
- It can count the operations the shots executed, which is the cost of a circuit whose clean-up depends on measurements.
- It returns counts and the first failing shots. It computes no score.

## Example

```rust
use std::ops::ControlFlow;

use kickmix::Circuit;
use kickmix_fuzz::{CircuitSummary, FuzzOptions, Setup, Verifier, VerifierError, fuzz};

/// Expects the one register to come out one higher than it went in, with no phase.
struct Increment {
    mask: u64,
}

impl Verifier for Increment {
    fn configure(&mut self, circuit: &CircuitSummary, _params: &str) -> Result<Setup, VerifierError> {
        match &circuit.registers[..] {
            [register] if register.bits < 64 => {
                self.mask = (1 << register.bits) - 1;
                Ok(Setup::Accepted)
            }
            _ => Ok(Setup::Rejected("expected one register of fewer than 64 bits".to_owned())),
        }
    }

    fn sample(
        &mut self,
        _seed: &[u8; 32],
        first_shot: u64,
        shots: usize,
        inputs: &mut [u64],
    ) -> Result<(), VerifierError> {
        // One register of one word: a shot is one word.
        for (shot, input) in (first_shot..).zip(&mut inputs[..shots]) {
            *input = shot;
        }
        Ok(())
    }

    fn check(
        &mut self,
        shots: usize,
        inputs: &[u64],
        outputs: &[u64],
        phases: &[u64],
        failed: &mut [u64; 4],
    ) -> Result<(), VerifierError> {
        for shot in 0..shots {
            let incremented = outputs[shot] == (inputs[shot] + 1) & self.mask;
            let no_phase = phases[shot * 2] == 0 && phases[shot * 2 + 1] == 0;
            if !(incremented && no_phase) {
                failed[shot / 64] |= 1 << (shot % 64);
            }
        }
        Ok(())
    }
}

let circuit = Circuit::from_kmx(
    "APPEND_TO_REGISTER q0 r0
     APPEND_TO_REGISTER q1 r0
     APPEND_TO_REGISTER q2 r0
     CCX q0 q1 q2
     CX q0 q1
     X q0",
)?;
let options = FuzzOptions {
    shots: 1000,
    max_reported: 3,
    ..FuzzOptions::default()
};
let report = fuzz(&circuit, &mut Increment { mask: 0 }, &options, &mut |_| {
    ControlFlow::Continue(())
})?;
assert_eq!(report.shots, 1000);
assert_eq!(report.failed_shots, 0);
# Ok::<(), kickmix_fuzz::FuzzError>(())
```

## What the loop enforces

- **Registers are the interface.** The verifier sees the circuit's registers in order. An unnamed register is called `r<k>`, `k` being its index. A qubit or bit that appears twice in the registers is an error.
- **What else the verifier is told.** [`CircuitSummary`] gives, besides the registers, which of their elements are qubits and which classical bits, the circuit's qubit and bit counts, its operation counts by type, and its rotations: the `Z_POW` operations that are neither Clifford nor T. A task that forbids a gate, or wants a register of qubits, can refuse the circuit in `configure`.
- **Scratch returns to zero.** A qubit in no register starts at zero and must read zero after the run. Classical bits in no register are ignored.
- **Widths.** Bits above a register's width are cleared before the inputs are written, and the verifier's `check` sees them cleared.
- **Call order.** `configure` once, then `sample` and `check` for each batch, in shot order.

The buffers a verifier reads and writes are described by [`Layout`].

## Repeatable and splittable runs

A report depends on the circuit, the verifier, the options and the build, and on nothing else: no clock, thread count or address reaches it, and `fuzz` runs on one thread.

A shot's result depends only on its number. The verifier is given absolute shot numbers, and every batch of 256 reseeds the simulator with the first 8 bytes, as a little-endian `u64`, of

```text
SHA-256("kickmix-fuzz/v1/sim" ‖ seed ‖ first shot of the batch as u64 LE)
```

So a range of shots can be split at any multiple of 256, run in pieces, and the counts of the pieces add up to the counts of the whole. This is why `first_shot` must be a multiple of 256.

The build is an input too: the same seed gives other measurement outcomes when the C++ is compiled with another 256-bit word. `kickmix::build_info` reports which one is in use.

## Features

- **`sim`** (default): the fuzz loop and its simulator. Without it the crate is the [`Verifier`] interface and its [`Layout`] alone, which also build for targets kickmix does not, such as WebAssembly.

## License

Apache-2.0.
