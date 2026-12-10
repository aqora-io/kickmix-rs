use std::fs;
use std::path::{Path, PathBuf};

fn collect_cc(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            collect_cc(&path, out);
        } else if path.extension().is_some_and(|ext| ext == "cc") {
            out.push(path);
        }
    }
}

fn main() {
    let upstream = fs::read_to_string("vendor/UPSTREAM").unwrap();
    let mut lines = upstream.lines();
    println!(
        "cargo:rustc-env=KICKMIX_UPSTREAM_TAG={}",
        lines.next().unwrap()
    );
    println!(
        "cargo:rustc-env=KICKMIX_UPSTREAM_COMMIT={}",
        lines.next().unwrap()
    );

    println!("cargo:rerun-if-changed=src");
    println!("cargo:rerun-if-changed=vendor");
    println!("cargo:rerun-if-env-changed=DOCS_RS");

    // docs.rs only documents the crates, which needs no C++, so its compiler
    // does not have to be able to build kickmix.
    if std::env::var_os("DOCS_RS").is_some() {
        return;
    }

    let mut sources = Vec::new();
    collect_cc(Path::new("vendor/kickmix"), &mut sources);
    sources.sort();

    // Upstream's flags. `-fno-strict-aliasing` is required: the SIMD words are
    // read through pointers of other types.
    cxx_build::bridge("src/lib.rs")
        .file("src/shim.cc")
        .files(&sources)
        .include("vendor")
        .std("c++20")
        .opt_level(3)
        .flag("-fno-strict-aliasing")
        .warnings(false)
        .compile("kickmix_sys");
}
