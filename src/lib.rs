//! Share one Cargo build cache safely across all git worktrees of a repo.

pub mod clippy;
pub mod guard;
pub mod key;
pub mod layout;
pub mod route;
pub mod toml;

mod cache;
mod exec;
mod git;
mod launcher;
mod wrapper;

use std::convert::Infallible;
use std::ffi::{OsStr, OsString};
use std::fmt;
use std::path::Path;

/// Runs the binary in the mode its file stem names: the `rustc` or
/// `clippy-driver` wrapper copy, or else the launcher (`cargo wtcache`).
pub fn main() -> ! {
    let mut args = std::env::args_os();
    let argv0 = args.next().unwrap_or_default();
    let args: Vec<OsString> = args.collect();
    let result = match Path::new(&argv0).file_stem().and_then(OsStr::to_str) {
        Some("rustc") => wrapper::rustc(&args),
        Some("clippy-driver") => wrapper::clippy_driver(&args),
        _ => launcher::launch(&args),
    };
    let Err(error) = result;
    eprintln!("{error}");
    std::process::exit(1)
}

/// A message for stderr, prefixed with `cargo-wtcache:`.
struct Error(String);

impl Error {
    fn new(message: impl fmt::Display) -> Self {
        Error(format!("cargo-wtcache: {message}"))
    }
}

impl From<guard::WrapperSource> for Error {
    /// The refusal message, which carries the prefix already.
    fn from(source: guard::WrapperSource) -> Self {
        Error(source.to_string())
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

type Result<T> = std::result::Result<T, Error>;

/// What runs in place of this process returns only on failure.
type Never = Result<Infallible>;
