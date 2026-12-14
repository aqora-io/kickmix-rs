# Changelog

All notable changes to kickmix-rs are recorded here. The crates are versioned
together; this project follows [Semantic Versioning](https://semver.org).

## 0.2.0

- `kickmix-fuzz`: a verifier drives the simulator and concludes. Breaking:
  every `Verifier` is written anew.
  - `fuzz` takes several circuits. For each batch the verifier's `check` is
    given a `Batch`, on which it writes registers, applies any of the
    circuits, and reads registers and phases back; scratch qubits are checked
    after every circuit. `check` answers the failed shots and why.
  - `configure` is told every circuit as a `CircuitSummary`: its registers
    with their elements, its qubit and bit counts, and its
    `OperationCounts`, where a type's count includes its conditional form,
    also given apart, and `Z_POW` is counted by level of the Clifford
    hierarchy. It is also given the seed, and answers a `Plan`: the shots of
    the whole check and whether to count executed operations. A run never
    goes past the plan, and `FuzzOptions::shots` may leave the number to it.
  - `configure` is also given the run's data, bytes that are neither
    circuit nor params, such as what a submission scores against:
    `FuzzOptions::data`, and an argument of `conclude`.
  - The verifier keeps a tally, which `FuzzReport::tally` holds. `conclude`
    configures a fresh verifier, merges the tallies of runs over
    consecutive ranges, and answers its `Verdict`: passed, failed or
    undecided, with a score and a summary.
  - `FailedShot` gives the registers before the first circuit and after
    `check`, and the verifier's reason.
  - `Progress` gives the shots the run sets out to run.
- `kickmix-sys`: counting executed operations costs less. An operation that
  runs in every shot of a batch is counted with one addition; only one that
  runs under a condition is still counted shot by shot. The counts are the
  same.

## 0.1.1

- `kickmix-fuzz`: the fuzz loop sits behind a new `sim` feature, on by
  default. Without it the crate is the verifier interface alone and builds
  for WebAssembly.

## 0.1.0

The first release, bundling kickmix at upstream tag `v1.0.0-kickmix`.

- `kickmix-sys`: the C++ source, its build and the raw `cxx` bridge.
- `kickmix`: `Circuit` reads and writes `.kmx` and `.kmb`, and gives the
  registers, the operations, operation counts, cost estimates and diagrams.
  `Simulator` runs a circuit on 256 shots at a time, tracks each shot's phase
  and can count the operations each shot executed.
- `kickmix-fuzz`: a fuzz loop that runs a circuit against a `Verifier` and
  reports the failing shots, with runs that repeat and split by shot number.
