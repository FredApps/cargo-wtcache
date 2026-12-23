//! Expected values were captured from the real cargo-clippy (clippy 0.1.99) with a fake
//! `CARGO`. Cargo passes cargo-clippy only the args after `clippy`, so prefixed inputs reuse
//! a captured suffix and keep the prefix in place.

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
    assert_split(&["clippy"], &["check"], "");
}

#[test]
fn cargo_args_are_kept() {
    assert_split(&["clippy", "--release"], &["check", "--release"], "");
}

#[test]
fn equals_form_and_short_cargo_args_are_kept() {
    assert_split(
        &["clippy", "--target-dir=x", "-v"],
        &["check", "--target-dir=x", "-v"],
        "",
    );
}

#[test]
fn lint_args_after_double_dash() {
    assert_split(
        &["clippy", "--", "-D", "warnings"],
        &["check"],
        "-D__CLIPPY_HACKERY__warnings__CLIPPY_HACKERY__",
    );
}

#[test]
fn attached_lint_arg() {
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
    assert_split(&["clippy", "--"], &["check"], "");
}

#[test]
fn no_deps_moves_to_clippy_args() {
    assert_split(
        &["clippy", "--no-deps"],
        &["check"],
        "--no-deps__CLIPPY_HACKERY__",
    );
}

#[test]
fn no_deps_comes_before_lint_args() {
    assert_split(
        &["clippy", "--no-deps", "--", "-D", "warnings"],
        &["check"],
        "--no-deps__CLIPPY_HACKERY__-D__CLIPPY_HACKERY__warnings__CLIPPY_HACKERY__",
    );
}

#[test]
fn no_deps_between_cargo_args() {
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
    assert_split(
        &["clippy", "--no-deps", "--no-deps"],
        &["check"],
        "--no-deps__CLIPPY_HACKERY__--no-deps__CLIPPY_HACKERY__",
    );
}

#[test]
fn no_deps_after_double_dash_is_a_plain_lint_arg() {
    assert_split(
        &["clippy", "--", "--no-deps"],
        &["check"],
        "--no-deps__CLIPPY_HACKERY__",
    );
}

#[test]
fn second_double_dash_is_a_lint_arg() {
    assert_split(
        &["clippy", "--", "-D", "warnings", "--", "extra"],
        &["check"],
        "-D__CLIPPY_HACKERY__warnings__CLIPPY_HACKERY__--__CLIPPY_HACKERY__extra__CLIPPY_HACKERY__",
    );
}

#[test]
fn toolchain_stays_first() {
    assert_split(
        &["+nightly", "clippy", "--no-deps", "--", "-D", "warnings"],
        &["+nightly", "check"],
        "--no-deps__CLIPPY_HACKERY__-D__CLIPPY_HACKERY__warnings__CLIPPY_HACKERY__",
    );
}

#[test]
fn global_options_stay_in_place() {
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
    assert_split(
        &["-C", "clippy", "clippy", "--release", "-p", "clippy"],
        &["-C", "clippy", "check", "--release", "-p", "clippy"],
        "",
    );
}

#[test]
fn routed_args_of_a_clippy_run_feed_split_directly() {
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
