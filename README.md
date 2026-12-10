# kickmix-rs

Rust bindings to [kickmix](https://github.com/quantumlib/Qualtran/tree/main/kickmix), the C++ library in Qualtran for circuits made of reversible logic, phase gates and measurement-based uncomputation.

| Crate | Directory | What it is |
|---|---|---|
| [`kickmix`](kickmix/README.md) | `kickmix/` | The safe API: load a circuit, read its cost, simulate it on chosen inputs, count the operations each shot executed. |
| [`kickmix-fuzz`](fuzz/README.md) | `fuzz/` | A fuzz loop that runs a circuit against a `Verifier` and reports the failing shots. |
| [`kickmix-sys`](sys/README.md) | `sys/` | The bundled C++ source, its build and the raw `cxx` bridge. |

The circuit builder, the sub-circuit generators and upstream's own `CircuitFuzzer` are not bound.

## Building

A C++20 compiler is the only requirement besides Rust. The C++ is compiled by `kickmix-sys`'s build script, which takes a few seconds.

```sh
cargo test --workspace
```

Linux is tested, macOS should work, Windows is not supported.

## Updating the bundled C++

`sys/vendor/` is an unmodified copy of upstream's library sources at the tag recorded in `sys/vendor/UPSTREAM`. To move to another tag:

```sh
scripts/vendor.sh v1.0.0-kickmix
```

Then update the `+<upstream version>` part of `kickmix-sys`'s version and run the tests. `kickmix`'s `OpKind` and `OpStats` are ported from upstream by hand, so check them against a new tag's operation table.

## Releasing

The three crates are released together, at one version:

1. Set the version in `sys/Cargo.toml` (keeping its `+<upstream version>`), `kickmix/Cargo.toml` and `fuzz/Cargo.toml`, and in `[workspace.dependencies]`.
2. Add a `## X.Y.Z` section to `CHANGELOG.md`.
3. Push the tag `vX.Y.Z`.

The [release workflow](.github/workflows/release.yml) checks the tag against the versions and the changelog, runs CI, publishes to crates.io with trusted publishing and creates a GitHub Release.

## Known limits

- **Untrusted circuits can exhaust memory.** kickmix sizes its allocations from what a file declares. See [Untrusted circuits](kickmix/README.md#untrusted-circuits).
- **`DEBUG_PRINT` is ignored** by the simulator.
- **Results repeat for one build only.** The same seed gives other measurement outcomes when the C++ is compiled with AVX. `kickmix::build_info` reports the build.

## License

Apache-2.0, like the bundled source.
