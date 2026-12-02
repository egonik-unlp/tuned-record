//! tuned-record: sing over songs while following a reference pitch contour and stacking takes.

/// The commit this build was made from: its hash, `<hash>-dirty` when its sources had
/// uncommitted changes, or `unknown` outside git (see `build.rs`).
pub const COMMIT: &str = env!("TUNED_RECORD_COMMIT");

/// The stamp `scripts/release.sh` reads out of a binary to check it against the branch.
pub const BUILD_ID: &str = concat!("tuned-record-build:", env!("TUNED_RECORD_COMMIT"));

pub mod audio;
pub mod config;
pub mod feedback;
pub mod lyrics;
pub mod pitch;
pub mod project;
pub mod ui;
