# kickmix-sys

Raw bindings to [kickmix](https://github.com/quantumlib/Qualtran/tree/main/kickmix), the C++ library in Qualtran that simulates circuits made of reversible logic, phase gates and measurement-based uncomputation.

Use the [`kickmix`](https://crates.io/crates/kickmix) crate instead. This one only builds the C++ and exposes a [`cxx`](https://cxx.rs) bridge to it.

## What is built

The C++ source is bundled in `vendor/`, unmodified, from the upstream tag recorded in `vendor/UPSTREAM`. `scripts/vendor.sh <tag>` in the repository refreshes it. Tests, benchmarks, the Python binding and the command line are left out.

The build needs a C++20 compiler and no other system library. It uses upstream's flags, `-O3 -fno-strict-aliasing`, in every profile. No `-march` flag is set, so the portable 256-bit word is used unless `CXXFLAGS` enables AVX.

Linux is tested. macOS should work. Windows is not supported: reading and writing circuits in memory uses `fmemopen` and `open_memstream`.

## License

Apache-2.0, like the bundled source (`vendor/LICENSE`).
