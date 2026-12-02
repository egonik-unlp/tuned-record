//! Stamps every build with the commit it was made from (`TUNED_RECORD_COMMIT`), so a released
//! file can be checked against git (`scripts/release.sh`). The stamp is the commit hash, with
//! `-dirty` when the build's sources had uncommitted changes, or `unknown` outside a git checkout.

use std::path::Path;
use std::process::Command;

/// What the binaries are built from: a change here, committed or not, changes them.
const INPUTS: &[&str] = &[
    "src",
    "examples",
    "vendor",
    "installer",
    ".cargo",
    "build.rs",
    "Cargo.toml",
    "Cargo.lock",
];

fn git(args: &[&str]) -> Option<String> {
    let out = Command::new("git").args(args).output().ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

fn main() {
    for p in INPUTS.iter().filter(|p| Path::new(p).exists()) {
        println!("cargo:rerun-if-changed={p}");
    }
    // A commit, checkout or staged change moves these.
    if let Some(dir) = git(&["rev-parse", "--git-dir"]) {
        for f in ["HEAD", "index"] {
            println!("cargo:rerun-if-changed={dir}/{f}");
        }
    }
    if let Some(dir) = git(&["rev-parse", "--git-common-dir"]) {
        for f in ["refs", "packed-refs"] {
            if Path::new(&dir).join(f).exists() {
                println!("cargo:rerun-if-changed={dir}/{f}");
            }
        }
    }
    let stamp = match git(&["rev-parse", "HEAD"]) {
        Some(commit) => {
            let mut status = vec!["status", "--porcelain", "--"];
            status.extend(INPUTS);
            match git(&status) {
                Some(changes) if changes.is_empty() => commit,
                _ => format!("{commit}-dirty"),
            }
        }
        None => "unknown".into(),
    };
    println!("cargo:rustc-env=TUNED_RECORD_COMMIT={stamp}");
}
