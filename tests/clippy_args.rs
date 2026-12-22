//! Spec section 2: clippy emulation arguments.
//!
//! Expected public API (`cargo_wtcache::clippy`):
//!
//! ```ignore
//! pub fn split(args: &[OsString]) -> ClippyArgs;
//!     // `args` = the routed args (`Route::args`), i.e. "wtcache" already dropped,
//!     // e.g. ["+nightly", "-v", "clippy", "--no-deps", "--", "-D", "warnings"].
//!
//! #[derive(Debug, Clone, PartialEq, Eq)]
//! pub struct ClippyArgs {
//!     pub cargo_args: Vec<OsString>, // args for cargo: "clippy" replaced by "check"
//!     pub clippy_args: String,       // value for the CLIPPY_ARGS env var
//! }
//! ```
//!
//! Expected values were captured from the real cargo-clippy (clippy 0.1.99, 2026-10-13):
//!
//! ```sh
//! # fake-cargo.sh, in a scratch dir outside the repo:
//! #   #!/bin/sh
//! #   printf 'ARGS:'; for a in "$@"; do printf ' [%s]' "$a"; done; echo
//! #   echo "CLIPPY_ARGS=[$CLIPPY_ARGS]"
//! CARGO=/path/to/fake-cargo.sh ~/.cargo/bin/cargo-clippy clippy <ARGS AFTER "clippy">
//! ```
//!
//! Cargo invokes cargo-clippy with only the args after the subcommand, so the real tool
//! never sees a `+toolchain` or global options. For those tests the part after `clippy`
//! is the captured value and the prefix is kept in place as the spec requires.

mod common;

use cargo_wtcache::clippy::{ClippyArgs, split};
use common::os;

fn assert_split(args: &[&str], cargo_args: &[&str], clippy_args: &str) {
    let expected = ClippyArgs {
        cargo_args: os(cargo_args),
        clippy_args: clippy_args.to_string(),
    };
    assert_eq!(split(&os(args)), expected, "input: {args:?}");
}

#[test]
fn bare_clippy() {
    // cargo-clippy clippy
    //   ARGS: [check]   CLIPPY_ARGS=[]
    assert_split(&["clippy"], &["check"], "");
}

#[test]
fn cargo_args_are_kept() {
    // cargo-clippy clippy --release
    //   ARGS: [check] [--release]   CLIPPY_ARGS=[]
    assert_split(&["clippy", "--release"], &["check", "--release"], "");
}

#[test]
fn equals_form_and_short_cargo_args_are_kept() {
    // cargo-clippy clippy --target-dir=x -v
    //   ARGS: [check] [--target-dir=x] [-v]   CLIPPY_ARGS=[]
    assert_split(
        &["clippy", "--target-dir=x", "-v"],
        &["check", "--target-dir=x", "-v"],
        "",
    );
}

#[test]
fn lint_args_after_double_dash() {
    // cargo-clippy clippy -- -D warnings
    //   ARGS: [check]   CLIPPY_ARGS=[-D__CLIPPY_HACKERY__warnings__CLIPPY_HACKERY__]
    assert_split(
        &["clippy", "--", "-D", "warnings"],
        &["check"],
        "-D__CLIPPY_HACKERY__warnings__CLIPPY_HACKERY__",
    );
}

#[test]
fn attached_lint_arg() {
    // cargo-clippy clippy -p foo --manifest-path a/Cargo.toml -- -Dwarnings
    //   ARGS: [check] [-p] [foo] [--manifest-path] [a/Cargo.toml]   CLIPPY_ARGS=[-Dwarnings__CLIPPY_HACKERY__]
    assert_split(
        &[
            "clippy",
            "-p",
            "foo",
            "--manifest-path",
            "a/Cargo.toml",
            "--",
            "-Dwarnings",
        ],
        &["check", "-p", "foo", "--manifest-path", "a/Cargo.toml"],
        "-Dwarnings__CLIPPY_HACKERY__",
    );
}

#[test]
fn cargo_args_and_several_lint_args() {
    // cargo-clippy clippy --workspace --all-targets -- -D warnings -W clippy::pedantic
    //   ARGS: [check] [--workspace] [--all-targets]
    //   CLIPPY_ARGS=[-D__CLIPPY_HACKERY__warnings__CLIPPY_HACKERY__-W__CLIPPY_HACKERY__clippy::pedantic__CLIPPY_HACKERY__]
    assert_split(
        &[
            "clippy",
            "--workspace",
            "--all-targets",
            "--",
            "-D",
            "warnings",
            "-W",
            "clippy::pedantic",
        ],
        &["check", "--workspace", "--all-targets"],
        "-D__CLIPPY_HACKERY__warnings__CLIPPY_HACKERY__-W__CLIPPY_HACKERY__clippy::pedantic__CLIPPY_HACKERY__",
    );
}

#[test]
fn equals_form_cargo_arg_with_lint_args() {
    // cargo-clippy clippy --message-format=json -- -W clippy::nursery
    //   ARGS: [check] [--message-format=json]   CLIPPY_ARGS=[-W__CLIPPY_HACKERY__clippy::nursery__CLIPPY_HACKERY__]
    assert_split(
        &[
            "clippy",
            "--message-format=json",
            "--",
            "-W",
            "clippy::nursery",
        ],
        &["check", "--message-format=json"],
        "-W__CLIPPY_HACKERY__clippy::nursery__CLIPPY_HACKERY__",
    );
}

#[test]
fn trailing_double_dash_without_lint_args() {
    // cargo-clippy clippy --
    //   ARGS: [check]   CLIPPY_ARGS=[]
    assert_split(&["clippy", "--"], &["check"], "");
}

#[test]
fn no_deps_moves_to_clippy_args() {
    // cargo-clippy clippy --no-deps
    //   ARGS: [check]   CLIPPY_ARGS=[--no-deps__CLIPPY_HACKERY__]
    assert_split(
        &["clippy", "--no-deps"],
        &["check"],
        "--no-deps__CLIPPY_HACKERY__",
    );
}

#[test]
fn no_deps_comes_before_lint_args() {
    // cargo-clippy clippy --no-deps -- -D warnings
    //   ARGS: [check]   CLIPPY_ARGS=[--no-deps__CLIPPY_HACKERY__-D__CLIPPY_HACKERY__warnings__CLIPPY_HACKERY__]
    assert_split(
        &["clippy", "--no-deps", "--", "-D", "warnings"],
        &["check"],
        "--no-deps__CLIPPY_HACKERY__-D__CLIPPY_HACKERY__warnings__CLIPPY_HACKERY__",
    );
}

#[test]
fn no_deps_between_cargo_args() {
    // cargo-clippy clippy --release --no-deps --all-features -- -A clippy::all
    //   ARGS: [check] [--release] [--all-features]
    //   CLIPPY_ARGS=[--no-deps__CLIPPY_HACKERY__-A__CLIPPY_HACKERY__clippy::all__CLIPPY_HACKERY__]
    assert_split(
        &[
            "clippy",
            "--release",
            "--no-deps",
            "--all-features",
            "--",
            "-A",
            "clippy::all",
        ],
        &["check", "--release", "--all-features"],
        "--no-deps__CLIPPY_HACKERY__-A__CLIPPY_HACKERY__clippy::all__CLIPPY_HACKERY__",
    );
}

#[test]
fn repeated_no_deps_is_repeated() {
    // cargo-clippy clippy --no-deps --no-deps
    //   ARGS: [check]   CLIPPY_ARGS=[--no-deps__CLIPPY_HACKERY__--no-deps__CLIPPY_HACKERY__]
    assert_split(
        &["clippy", "--no-deps", "--no-deps"],
        &["check"],
        "--no-deps__CLIPPY_HACKERY__--no-deps__CLIPPY_HACKERY__",
    );
}

#[test]
fn no_deps_after_double_dash_is_a_plain_lint_arg() {
    // cargo-clippy clippy -- --no-deps
    //   ARGS: [check]   CLIPPY_ARGS=[--no-deps__CLIPPY_HACKERY__]
    assert_split(
        &["clippy", "--", "--no-deps"],
        &["check"],
        "--no-deps__CLIPPY_HACKERY__",
    );
}

#[test]
fn second_double_dash_is_a_lint_arg() {
    // cargo-clippy clippy -- -D warnings -- extra
    //   ARGS: [check]
    //   CLIPPY_ARGS=[-D__CLIPPY_HACKERY__warnings__CLIPPY_HACKERY__--__CLIPPY_HACKERY__extra__CLIPPY_HACKERY__]
    assert_split(
        &["clippy", "--", "-D", "warnings", "--", "extra"],
        &["check"],
        "-D__CLIPPY_HACKERY__warnings__CLIPPY_HACKERY__--__CLIPPY_HACKERY__extra__CLIPPY_HACKERY__",
    );
}

// ---- prefix (toolchain, global options) stays in place ----------------------

#[test]
fn toolchain_stays_first() {
    // suffix as in `cargo-clippy clippy --no-deps -- -D warnings`
    assert_split(
        &["+nightly", "clippy", "--no-deps", "--", "-D", "warnings"],
        &["+nightly", "check"],
        "--no-deps__CLIPPY_HACKERY__-D__CLIPPY_HACKERY__warnings__CLIPPY_HACKERY__",
    );
}

#[test]
fn global_options_stay_in_place() {
    // suffix as in `cargo-clippy clippy --release`
    assert_split(
        &[
            "+nightly",
            "-vv",
            "--color",
            "always",
            "-Zunstable-options",
            "--locked",
            "clippy",
            "--release",
        ],
        &[
            "+nightly",
            "-vv",
            "--color",
            "always",
            "-Zunstable-options",
            "--locked",
            "check",
            "--release",
        ],
        "",
    );
}

#[test]
fn only_the_subcommand_word_is_replaced() {
    // A -C dir and a package both named "clippy". Suffix captured from
    // `cargo-clippy clippy --release -p clippy`:  ARGS: [check] [--release] [-p] [clippy]   CLIPPY_ARGS=[]
    assert_split(
        &["-C", "clippy", "clippy", "--release", "-p", "clippy"],
        &["-C", "clippy", "check", "--release", "-p", "clippy"],
        "",
    );
}

#[test]
fn routed_args_of_a_clippy_run_feed_split_directly() {
    // The intended pipeline: argv -> route -> split.
    let routed = cargo_wtcache::route::route(&os(&[
        "wtcache",
        "clippy",
        "--no-deps",
        "--",
        "-D",
        "warnings",
    ]));
    let ClippyArgs {
        cargo_args,
        clippy_args,
    } = split(&routed.args);
    assert_eq!(cargo_args, os(&["check"]));
    assert_eq!(
        clippy_args,
        "--no-deps__CLIPPY_HACKERY__-D__CLIPPY_HACKERY__warnings__CLIPPY_HACKERY__"
    );
}
