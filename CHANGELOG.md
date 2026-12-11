# Changelog

All notable changes to kickmix-rs are recorded here. The crates are versioned
together; this project follows [Semantic Versioning](https://semver.org).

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
