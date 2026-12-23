//! Spec sections 1 and 3: the binary acts as a wrapper when its file stem is `rustc` or
//! `clippy-driver`. Cargo calls a workspace wrapper as `<wrapper> <real rustc> <rustc args...>`.
//!
//! Expected values come from running the real program directly with the same args. Where
//! the program run matters, it is the toolchain's rustdoc: its `-V` output differs from what
//! `rustc` and `clippy-driver` (which print the same) would print.

mod harness;

use harness::*;
use std::path::PathBuf;

/// A copy of the tool's binary at `<root>/bin/<stem>[.exe]`.
fn install_copy(sb: &Sandbox, stem: &str) -> PathBuf {
    let copy = sb.root.join("bin").join(format!("{stem}{EXE}"));
    std::fs::create_dir_all(copy.parent().unwrap()).unwrap();
    std::fs::copy(TOOL, &copy).unwrap();
    copy
}

#[test]
fn rustc_copy_runs_the_compiler_it_is_given() {
    let sb = Sandbox::new("wrapper-rustc-runs");
    let rustdoc = sb.real_rustdoc();
    let copy = install_copy(&sb, "rustc");

    let expected = sb.program(&rustdoc, ["-V"]).success();
    assert!(expected.stdout.starts_with("rustdoc "), "{expected}");
    // The rustc copy must ignore the clippy driver variable.
    let got = run(sb.command(&copy, &sb.root).arg(&rustdoc).arg("-V").env(
        "CARGO_WTCACHE_CLIPPY_DRIVER",
        sb.root.join("no-such-driver"),
    ))
    .success();
    assert_eq!(got.stdout, expected.stdout);
}

#[test]
fn rustc_copy_passes_the_exit_code_and_stderr_through() {
    let sb = Sandbox::new("wrapper-rustc-exit-code");
    let rustc = sb.real_rustc();
    let copy = install_copy(&sb, "rustc");

    let expected = sb.program(&rustc, ["--no-such-flag"]).failure();
    let got = run(sb
        .command(&copy, &sb.root)
        .arg(&rustc)
        .arg("--no-such-flag"));
    assert_eq!(got.status.code(), expected.status.code(), "{got}");
    assert!(got.stderr.contains("no-such-flag"), "{got}");
}

#[test]
fn rustc_copy_passes_stdin_through() {
    let sb = Sandbox::new("wrapper-rustc-stdin");
    let rustc = sb.real_rustc();
    let copy = install_copy(&sb, "rustc");
    let out_file = sb.root.join("from_stdin.rmeta");

    run_with_stdin(
        sb.command(&copy, &sb.root)
            .arg(&rustc)
            .args(["-", "--crate-name", "from_stdin", "--crate-type", "lib"])
            .args(["--emit", "metadata", "-o"])
            .arg(&out_file),
        b"pub fn from_stdin() {}\n",
    )
    .success();
    assert!(out_file.exists());
}

#[test]
fn clippy_driver_copy_runs_the_driver_named_by_its_env_var() {
    // rustdoc stands in for clippy-driver: the copy must run it with argv[1..].
    let sb = Sandbox::new("wrapper-clippy-runs");
    let rustdoc = sb.real_rustdoc();
    let copy = install_copy(&sb, "clippy-driver");

    let expected = sb.program(&rustdoc, ["-V"]).success();
    assert!(expected.stdout.starts_with("rustdoc "), "{expected}");
    let got = run(sb
        .command(&copy, &sb.root)
        .arg("-V")
        .env("CARGO_WTCACHE_CLIPPY_DRIVER", &rustdoc))
    .success();
    assert_eq!(got.stdout, expected.stdout);
}

#[test]
fn clippy_driver_copy_without_its_env_var_is_a_clear_error() {
    let sb = Sandbox::new("wrapper-clippy-no-var");
    let rustc = sb.real_rustc();
    let copy = install_copy(&sb, "clippy-driver");

    let got = run(sb.command(&copy, &sb.root).arg(&rustc).arg("-vV")).failure();
    assert!(got.stderr.contains("CARGO_WTCACHE_CLIPPY_DRIVER"), "{got}");
}
