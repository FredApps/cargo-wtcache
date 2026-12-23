//! Spec section 1: argument routing.
//!
//! Expected public API (`cargo_wtcache::route`):
//!
//! ```ignore
//! pub fn route(args: &[OsString]) -> Route;
//!     // `args` = argv without argv[0]; a leading literal "wtcache" is dropped.
//!
//! #[derive(Debug, Clone, PartialEq, Eq)]
//! pub struct Route {
//!     pub class: Class,
//!     pub toolchain: Option<OsString>,     // "+nightly" (with the '+'), only if it is the first arg
//!     pub subcommand: Option<OsString>,    // as written, e.g. "b" (aliases are not expanded)
//!     pub manifest_path: Option<PathBuf>,  // value of --manifest-path after the subcommand, before "--"
//!     pub dir: Option<PathBuf>,            // value of the global -C option (before the subcommand only)
//!     pub args: Vec<OsString>,             // the args to forward to cargo, verbatim ("wtcache" dropped)
//! }
//!
//! #[derive(Debug, Clone, Copy, PartialEq, Eq)]
//! pub enum Class { Shared, Clippy, Isolated, PassThrough }
//! ```

mod common;

use cargo_wtcache::route::{Class, Route, route};
use common::os;
use std::ffi::OsString;
use std::path::PathBuf;

/// Routes `args` as cargo would pass them: `cargo-wtcache wtcache <args...>`.
fn via_cargo(args: &[&str]) -> Route {
    let mut argv = vec!["wtcache"];
    argv.extend_from_slice(args);
    route(&os(&argv))
}

fn class_of(args: &[&str]) -> Class {
    via_cargo(args).class
}

// ---- the leading "wtcache" word -------------------------------------------

#[test]
fn drops_the_wtcache_word_cargo_inserts() {
    let r = via_cargo(&["build", "--release"]);
    assert_eq!(r.args, os(&["build", "--release"]));
    assert_eq!(r.subcommand, Some(OsString::from("build")));
    assert_eq!(r.class, Class::Shared);
}

#[test]
fn works_when_run_directly_without_the_wtcache_word() {
    let r = route(&os(&["build", "--release"]));
    assert_eq!(r.args, os(&["build", "--release"]));
    assert_eq!(r.subcommand, Some(OsString::from("build")));
    assert_eq!(r.class, Class::Shared);
}

// ---- subcommand classes ----------------------------------------------------

#[test]
fn shared_subcommands() {
    for sub in ["build", "check", "test", "run", "bench", "doc"] {
        assert_eq!(class_of(&[sub]), Class::Shared, "{sub}");
    }
}

#[test]
fn builtin_aliases_are_shared() {
    for alias in ["b", "c", "t", "r", "d"] {
        assert_eq!(class_of(&[alias]), Class::Shared, "{alias}");
    }
}

#[test]
fn subcommand_is_reported_as_written() {
    assert_eq!(via_cargo(&["b"]).subcommand, Some(OsString::from("b")));
}

#[test]
fn shared_subcommand_with_its_own_args() {
    let args = ["test", "--release", "-p", "foo", "--", "--nocapture"];
    assert_eq!(class_of(&args), Class::Shared);
}

#[test]
fn clippy_is_emulated() {
    assert_eq!(class_of(&["clippy"]), Class::Clippy);
    assert_eq!(
        class_of(&["clippy", "--all-targets", "--", "-D", "warnings"]),
        Class::Clippy
    );
}

#[test]
fn clippy_with_fix_is_isolated() {
    assert_eq!(class_of(&["clippy", "--fix"]), Class::Isolated);
    assert_eq!(
        class_of(&["clippy", "--allow-dirty", "--fix", "--", "-D", "warnings"]),
        Class::Isolated
    );
}

#[test]
fn unknown_and_third_party_subcommands_are_isolated() {
    for args in [
        &["nextest", "run"][..],
        &["fix"],
        &["miri", "test"],
        &["my-user-alias"],
        &["install", "ripgrep"],
    ] {
        assert_eq!(class_of(args), Class::Isolated, "{args:?}");
    }
}

// ---- pass-through ----------------------------------------------------------

#[test]
fn no_args_at_all_passes_through() {
    assert_eq!(route(&[]).class, Class::PassThrough);
    assert_eq!(via_cargo(&[]).class, Class::PassThrough);
    assert_eq!(via_cargo(&[]).args, Vec::<OsString>::new());
}

#[test]
fn version_and_help_without_subcommand_pass_through() {
    for flag in ["--version", "-V", "--help", "-h"] {
        let r = via_cargo(&[flag]);
        assert_eq!(r.class, Class::PassThrough, "{flag}");
        assert_eq!(r.args, os(&[flag]));
    }
}

#[test]
fn version_and_help_after_a_subcommand_pass_through() {
    for args in [
        &["build", "--help"][..],
        &["test", "-h"],
        &["run", "--release", "--version"],
        &["check", "-V"],
        &["nextest", "--help"],
    ] {
        assert_eq!(class_of(args), Class::PassThrough, "{args:?}");
    }
}

#[test]
fn clippy_version_and_help_pass_through_with_clippy_kept() {
    // Forwarding `clippy --version` verbatim to cargo makes cargo-clippy print its own version.
    for flag in ["--version", "-V", "--help", "-h"] {
        let r = via_cargo(&["clippy", flag]);
        assert_eq!(r.class, Class::PassThrough, "{flag}");
        assert_eq!(r.args, os(&["clippy", flag]));
    }
}

#[test]
fn pass_through_with_toolchain_and_global_options() {
    assert_eq!(class_of(&["+nightly", "--version"]), Class::PassThrough);
    assert_eq!(class_of(&["-v", "--help"]), Class::PassThrough);
    assert_eq!(
        class_of(&["+nightly", "-q", "build", "-h"]),
        Class::PassThrough
    );
}

// ---- everything after `--` is opaque ---------------------------------------

#[test]
fn help_and_version_after_double_dash_do_not_pass_through() {
    assert_eq!(class_of(&["run", "--", "--help"]), Class::Shared);
    assert_eq!(class_of(&["test", "--", "-h"]), Class::Shared);
    assert_eq!(class_of(&["run", "--", "--version"]), Class::Shared);
    assert_eq!(class_of(&["clippy", "--", "-V"]), Class::Clippy);
}

#[test]
fn fix_after_double_dash_does_not_isolate() {
    assert_eq!(class_of(&["run", "--", "--fix"]), Class::Shared);
    assert_eq!(class_of(&["clippy", "--", "--fix"]), Class::Clippy);
}

#[test]
fn manifest_path_after_double_dash_is_ignored() {
    let r = via_cargo(&["test", "--", "--manifest-path", "x"]);
    assert_eq!(r.manifest_path, None);
    assert_eq!(r.class, Class::Shared);

    let r = via_cargo(&["run", "--", "--manifest-path=x/Cargo.toml"]);
    assert_eq!(r.manifest_path, None);
}

#[test]
fn dash_c_after_double_dash_is_ignored() {
    assert_eq!(via_cargo(&["rustc", "--", "-C", "opt-level=3"]).dir, None);
    assert_eq!(via_cargo(&["run", "--", "-Ctarget-cpu=native"]).dir, None);
}

// ---- toolchain -------------------------------------------------------------

#[test]
fn leading_plus_arg_is_the_toolchain_and_stays_first() {
    let r = via_cargo(&["+nightly", "build"]);
    assert_eq!(r.toolchain, Some(OsString::from("+nightly")));
    assert_eq!(r.subcommand, Some(OsString::from("build")));
    assert_eq!(r.class, Class::Shared);
    assert_eq!(r.args, os(&["+nightly", "build"]));
}

#[test]
fn toolchain_is_also_detected_when_run_directly() {
    let r = route(&os(&["+1.91.0", "clippy"]));
    assert_eq!(r.toolchain, Some(OsString::from("+1.91.0")));
    assert_eq!(r.class, Class::Clippy);
}

#[test]
fn plus_arg_that_is_not_first_is_not_a_toolchain() {
    let r = via_cargo(&["build", "+nightly"]);
    assert_eq!(r.toolchain, None);
    assert_eq!(r.subcommand, Some(OsString::from("build")));
}

#[test]
fn plus_arg_after_a_global_option_is_not_a_toolchain() {
    // Only the first arg can be the toolchain; the spec does not say how this case is classed.
    assert_eq!(via_cargo(&["-v", "+nightly", "build"]).toolchain, None);
}

#[test]
fn no_toolchain_by_default() {
    assert_eq!(via_cargo(&["build"]).toolchain, None);
}

// ---- global options before the subcommand ----------------------------------

#[test]
fn boolean_global_options_are_skipped() {
    for opt in [
        "-v",
        "-vv",
        "-vvv",
        "--verbose",
        "-q",
        "--quiet",
        "--frozen",
        "--locked",
        "--offline",
    ] {
        let r = via_cargo(&[opt, "check"]);
        assert_eq!(r.subcommand, Some(OsString::from("check")), "{opt}");
        assert_eq!(r.class, Class::Shared, "{opt}");
    }
}

#[test]
fn repeated_boolean_global_options_are_skipped() {
    let r = via_cargo(&["-v", "--verbose", "--locked", "--offline", "test"]);
    assert_eq!(r.subcommand, Some(OsString::from("test")));
}

#[test]
fn value_of_a_global_option_is_not_the_subcommand() {
    // Each value below is spelled like a subcommand on purpose.
    for args in [
        &["--color", "never", "clippy"][..],
        &["--config", "check", "clippy"],
        &["-Z", "build", "clippy"],
        &["-C", "test", "clippy"],
    ] {
        let r = via_cargo(args);
        assert_eq!(r.subcommand, Some(OsString::from("clippy")), "{args:?}");
        assert_eq!(r.class, Class::Clippy, "{args:?}");
    }
}

#[test]
fn equals_and_attached_global_option_forms() {
    for args in [
        &["--color=always", "build"][..],
        &["--config=build.jobs=2", "build"],
        &["-Zunstable-options", "build"],
        &["-Csub/dir", "build"],
        &[
            "--config",
            "net.offline=true",
            "-Z",
            "unstable-options",
            "build",
        ],
    ] {
        let r = via_cargo(args);
        assert_eq!(r.subcommand, Some(OsString::from("build")), "{args:?}");
        assert_eq!(r.class, Class::Shared, "{args:?}");
    }
}

#[test]
fn global_options_before_an_isolated_subcommand() {
    let r = via_cargo(&["--locked", "--color", "always", "nextest", "run"]);
    assert_eq!(r.subcommand, Some(OsString::from("nextest")));
    assert_eq!(r.class, Class::Isolated);
}

#[test]
fn toolchain_then_global_options_then_subcommand() {
    let args = [
        "+nightly",
        "-Zunstable-options",
        "-C",
        "crates/app",
        "--locked",
        "b",
        "--release",
    ];
    let r = via_cargo(&args);
    assert_eq!(r.toolchain, Some(OsString::from("+nightly")));
    assert_eq!(r.subcommand, Some(OsString::from("b")));
    assert_eq!(r.dir, Some(PathBuf::from("crates/app")));
    assert_eq!(r.class, Class::Shared);
    assert_eq!(r.args, os(&args));
}

// ---- -C <dir> ----------------------------------------------------------------

#[test]
fn dash_c_value_is_captured_in_all_forms() {
    assert_eq!(
        via_cargo(&["-C", "/work/repo", "build"]).dir,
        Some(PathBuf::from("/work/repo"))
    );
    assert_eq!(
        via_cargo(&["-C/work/repo", "build"]).dir,
        Some(PathBuf::from("/work/repo"))
    );
}

#[test]
fn no_dash_c_by_default() {
    assert_eq!(via_cargo(&["build"]).dir, None);
}

// ---- --manifest-path -------------------------------------------------------------

#[test]
fn manifest_path_after_the_subcommand_is_captured() {
    let r = via_cargo(&["build", "--manifest-path", "a/Cargo.toml"]);
    assert_eq!(r.manifest_path, Some(PathBuf::from("a/Cargo.toml")));
}

#[test]
fn manifest_path_equals_form_is_captured() {
    let r = via_cargo(&["build", "--manifest-path=a/Cargo.toml"]);
    assert_eq!(r.manifest_path, Some(PathBuf::from("a/Cargo.toml")));
}

#[test]
fn manifest_path_among_other_args_and_before_double_dash() {
    let r = via_cargo(&[
        "test",
        "--release",
        "--manifest-path",
        "/w/x/Cargo.toml",
        "-p",
        "x",
        "--",
        "--nocapture",
    ]);
    assert_eq!(r.manifest_path, Some(PathBuf::from("/w/x/Cargo.toml")));
    assert_eq!(r.class, Class::Shared);
}

#[test]
fn manifest_path_for_clippy_and_isolated_subcommands() {
    let r = via_cargo(&[
        "clippy",
        "--manifest-path",
        "m/Cargo.toml",
        "--",
        "-D",
        "warnings",
    ]);
    assert_eq!(r.manifest_path, Some(PathBuf::from("m/Cargo.toml")));
    assert_eq!(r.class, Class::Clippy);

    let r = via_cargo(&["nextest", "run", "--manifest-path=n/Cargo.toml"]);
    assert_eq!(r.manifest_path, Some(PathBuf::from("n/Cargo.toml")));
    assert_eq!(r.class, Class::Isolated);
}

#[test]
fn no_manifest_path_by_default() {
    assert_eq!(via_cargo(&["build", "--release"]).manifest_path, None);
}

// ---- args are forwarded verbatim -----------------------------------------------------

#[test]
fn args_are_preserved_verbatim() {
    let args = [
        "+nightly",
        "-vv",
        "--color=always",
        "-Zunstable-options",
        "t",
        "--manifest-path=a/Cargo.toml",
        "--features",
        "x y",
        "--",
        "--manifest-path",
        "--help",
        "--fix",
        "",
    ];
    assert_eq!(via_cargo(&args).args, os(&args));
    assert_eq!(route(&os(&args)).args, os(&args));
}

#[test]
fn args_of_isolated_runs_are_preserved_verbatim() {
    let args = ["--locked", "nextest", "run", "--", "--help"];
    assert_eq!(via_cargo(&args).args, os(&args));
    let args = ["-q", "clippy", "--fix", "--allow-dirty"];
    assert_eq!(via_cargo(&args).args, os(&args));
}

#[test]
fn args_of_pass_through_runs_are_preserved_verbatim() {
    let args = ["+nightly", "clippy", "--version"];
    let r = via_cargo(&args);
    assert_eq!(r.class, Class::PassThrough);
    assert_eq!(r.args, os(&args));
}

#[test]
fn only_the_leading_wtcache_word_is_dropped() {
    let args = ["run", "-p", "wtcache", "--", "wtcache"];
    assert_eq!(via_cargo(&args).args, os(&args));
}

#[cfg(unix)]
#[test]
fn non_utf8_args_are_preserved() {
    use std::os::unix::ffi::OsStringExt;

    let manifest = OsString::from_vec(b"/w/caf\xe9/Cargo.toml".to_vec());
    let args = vec![
        OsString::from("wtcache"),
        OsString::from("build"),
        OsString::from("--manifest-path"),
        manifest.clone(),
    ];
    let r = route(&args);
    assert_eq!(r.args, args[1..].to_vec());
    assert_eq!(r.manifest_path, Some(PathBuf::from(manifest)));
    assert_eq!(r.class, Class::Shared);
}

// ---- clippy --explain (step 2b) ---------------------------------------------------------

#[test]
fn clippy_explain_passes_through_verbatim() {
    // The real `cargo clippy --explain <lint>` prints the lint's documentation.
    for args in [
        &["clippy", "--explain", "needless_return"][..],
        &["+nightly", "clippy", "--explain", "needless_return"],
        &["-q", "clippy", "--explain", "needless_return"],
    ] {
        let r = via_cargo(args);
        assert_eq!(r.class, Class::PassThrough, "{args:?}");
        assert_eq!(r.args, os(args), "{args:?}");
    }
}

#[test]
fn clippy_explain_after_double_dash_is_not_pass_through() {
    assert_eq!(
        class_of(&["clippy", "--", "--explain", "needless_return"]),
        Class::Clippy
    );
    assert_eq!(
        class_of(&["clippy", "--", "--explain=needless_return"]),
        Class::Clippy
    );
}
