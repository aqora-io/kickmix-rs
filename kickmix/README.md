# kickmix

Rust bindings to [kickmix](https://github.com/quantumlib/Qualtran/tree/main/kickmix), the library in Qualtran for circuits made of reversible logic, phase gates and measurement-based uncomputation.

This crate loads a circuit, reads its cost and simulates it on inputs you choose:

- [`Circuit`] reads and writes the `.kmx` text and `.kmb` binary formats, and gives the registers, the operations, operation counts and diagrams.
- [`Simulator`] runs a circuit on 256 shots at a time and tracks each shot's phase. It can also count the operations each shot executed.

It does not build circuits. Write them as `.kmx` text or generate them with the Python package.

## Example

A 3-qubit increment, checked on every input:

```rust
use kickmix::{Circuit, OpKind, RegisterId, Simulator};

let circuit = Circuit::from_kmx(
    "APPEND_TO_REGISTER q0 r0
     APPEND_TO_REGISTER q1 r0
     APPEND_TO_REGISTER q2 r0
     REGISTER r0 \"target\"
     CCX q0 q1 q2
     CX q0 q1
     X q0",
)?;
assert_eq!(circuit.num_qubits(), 3);
assert_eq!(circuit.stats().num_toffoli_like(), 1);
assert_eq!(circuit.ops().map(|op| op.kind).last(), Some(OpKind::X));

let target = RegisterId(0);
let mut sim = Simulator::new(0);
sim.configure_for(&circuit)?;
for shot in 0..8 {
    sim.write_register(target, shot, &[shot as u64])?;
}
sim.apply(&circuit)?;
for shot in 0..8 {
    assert_eq!(sim.read_register(target, shot)?, [(shot as u64 + 1) % 8]);
}
# Ok::<(), kickmix::Error>(())
```

## Counting executed operations

A circuit that measures (`HMR`) cleans up with operations that run on some outcomes only, so its cost differs from shot to shot. `Simulator::with_counting` counts what each shot executed, and `Simulator::add_executed` adds the totals to an [`OpStats`], the same type `Circuit::stats` returns for the circuit as written.

## Repeatable runs

Measurements draw from a random stream set by the simulator's seed. The stream is the same for a given seed and build, but it is not the Python package's, and it changes if the C++ is compiled with AVX. [`build_info`] reports which build is running.

## Untrusted circuits

kickmix sizes its memory from what a file declares:

- A `.kmb` header can ask for gigabytes before any data is read.
- A 14-byte `.kmx` file naming `q499999999` makes a simulator allocate 16 GB.

Parse circuits you do not trust in a process with a memory limit, and check `Circuit::num_qubits` and `Circuit::num_bits` before simulating.

## Platforms

The C++ source is bundled and built by [`kickmix-sys`](https://crates.io/crates/kickmix-sys), which needs a C++20 compiler. Linux is tested, macOS should work, Windows is not supported.

## License

Apache-2.0.
