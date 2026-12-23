//! Emulates the real `cargo-clippy`: `cargo check` args plus `CLIPPY_ARGS`.

use crate::route::subcommand_index;
use std::ffi::OsString;

/// Separator that ends each lint argument in `CLIPPY_ARGS`.
const HACKERY: &str = "__CLIPPY_HACKERY__";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClippyArgs {
    pub cargo_args: Vec<OsString>,
    pub clippy_args: String,
}

/// Splits routed clippy args (`Route::args`).
pub fn split(args: &[OsString]) -> ClippyArgs {
    let Some(sub) = subcommand_index(args) else {
        return ClippyArgs {
            cargo_args: args.to_vec(),
            clippy_args: String::new(),
        };
    };
    let rest = &args[sub + 1..];
    let (own, lints) = match rest.iter().position(|a| a == "--") {
        Some(dash) => (&rest[..dash], &rest[dash + 1..]),
        None => (rest, &[][..]),
    };
    let (no_deps, check_args): (Vec<_>, Vec<_>) = own.iter().partition(|a| *a == "--no-deps");

    let mut cargo_args = args[..sub].to_vec();
    cargo_args.push("check".into());
    cargo_args.extend(check_args.into_iter().cloned());

    let clippy_args = no_deps
        .into_iter()
        .chain(lints)
        .map(|a| format!("{}{HACKERY}", a.to_string_lossy()))
        .collect();

    ClippyArgs {
        cargo_args,
        clippy_args,
    }
}
