//! Expected values come from running the real program with the same args. Where the program
//! matters it is rustdoc, whose `-V` output differs from rustc's and clippy-driver's. Where the
//! exact args the compiler receives matter, a fake compiler records them.

mod harness;

use harness::*;
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

fn install_copy(sb: &Sandbox, stem: &str) -> PathBuf {
    install_copy_in(&sb.root.join("bin"), stem)
}

fn install_copy_in(dir: &Path, stem: &str) -> PathBuf {
    let copy = dir.join(format!("{stem}{EXE}"));
    fs::create_dir_all(dir).unwrap();
    fs::copy(TOOL, &copy).unwrap();
    copy
}

/// The copy finds its worktree folder as the parent of its `g<N>` folder, so it is placed
/// where the launcher would put it.
fn install_in_worktree_folder(sb: &Sandbox, stem: &str) -> (PathBuf, PathBuf) {
    let worktree_folder = sb.root.join("wt").join("0123456789abcdef");
    let copy = install_copy_in(&worktree_folder.join("g3"), stem);
    (worktree_folder, copy)
}

fn text(path: &Path) -> &str {
    path.to_str().unwrap()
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

#[test]
fn rustc_copy_redirects_incremental_and_records_the_unit() {
    let sb = Sandbox::new("wrapper-rustc-records");
    let (worktree_folder, copy) = install_in_worktree_folder(&sb, "rustc");
    let compiler = sb.fake_cargo(&sb.root.join("compiler"));
    let out = sb.root.join("build").join("deps");
    let out_dir_env = sb.root.join("build").join("out");
    let shared_incremental = sb.root.join("build").join("incremental");

    let args = [
        "--crate-name".to_owned(),
        "tiny".to_owned(),
        "-C".to_owned(),
        "extra-filename=-0123456789abcdef".to_owned(),
        "--out-dir".to_owned(),
        text(&out).to_owned(),
        "-C".to_owned(),
        format!("incremental={}", text(&shared_incremental)),
        "-C".to_owned(),
        "opt-level=0".to_owned(),
    ];
    run(sb
        .command(&copy, &sb.root)
        .arg(&compiler)
        .args(&args)
        .env("OUT_DIR", &out_dir_env))
    .success();

    let own_incremental = worktree_folder.join("incremental");
    let expected: Vec<String> = args
        .iter()
        .map(|arg| {
            if arg.starts_with("incremental=") {
                format!("incremental={}", text(&own_incremental))
            } else {
                arg.clone()
            }
        })
        .collect();
    assert_eq!(take_recorded_args(&compiler), expected);
    assert!(own_incremental.is_dir());
    assert_eq!(
        fs::read_to_string(worktree_folder.join("units")).unwrap(),
        format!(
            "tiny\t-0123456789abcdef\t{}\t{}\n",
            text(&out),
            text(&out_dir_env)
        )
    );
}

#[test]
fn rustc_copy_appends_one_line_per_unit_and_none_for_probes() {
    let sb = Sandbox::new("wrapper-rustc-appends");
    let (worktree_folder, copy) = install_in_worktree_folder(&sb, "rustc");
    let compiler = sb.fake_cargo(&sb.root.join("compiler"));
    let calls: [&[&str]; 5] = [
        &["--crate-name", "first", "--out-dir=/o"],
        &["-vV"],
        &[
            "-",
            "--crate-name",
            "___",
            "--print=file-names",
            "--crate-type",
            "bin",
        ],
        &["--crate-name", "second", "--out-dir=/o"],
        &["--crate-name", "first", "--out-dir=/o"],
    ];

    for args in calls {
        run(sb.command(&copy, &sb.root).arg(&compiler).args(args)).success();
        assert_eq!(take_recorded_args(&compiler), args);
    }
    assert_eq!(
        fs::read_to_string(worktree_folder.join("units")).unwrap(),
        "first\t\t/o\t\nsecond\t\t/o\t\nfirst\t\t/o\t\n"
    );
}

#[test]
fn rustc_copy_puts_real_incremental_data_in_its_worktree_folder() {
    let sb = Sandbox::new("wrapper-rustc-incremental");
    let (worktree_folder, copy) = install_in_worktree_folder(&sb, "rustc");
    let src = sb.root.join("tiny.rs");
    write(&src, "pub fn tiny() -> u32 {\n    7\n}\n");
    let out = sb.root.join("out");
    let shared_incremental = sb.root.join("shared-incremental");

    run(sb
        .command(&copy, &sb.root)
        .arg(sb.real_rustc())
        .args(["--crate-name", "tiny", "--crate-type", "lib", "--out-dir"])
        .arg(&out)
        .arg("-C")
        .arg(format!("incremental={}", text(&shared_incremental)))
        .arg(&src))
    .success();

    assert!(has_files(&worktree_folder.join("incremental")));
    assert!(!shared_incremental.exists());
    assert!(out.join("libtiny.rlib").exists());
}

#[test]
fn rustc_copy_records_a_unit_whose_compile_fails() {
    let sb = Sandbox::new("wrapper-rustc-failed-compile");
    let (worktree_folder, copy) = install_in_worktree_folder(&sb, "rustc");
    let src = sb.root.join("broken.rs");
    write(&src, "pub fn broken( {\n");
    let out = sb.root.join("out");

    run(sb
        .command(&copy, &sb.root)
        .arg(sb.real_rustc())
        .args(["--crate-name", "broken", "--crate-type", "lib", "--out-dir"])
        .arg(&out)
        .arg(&src))
    .failure();

    assert_eq!(
        fs::read_to_string(worktree_folder.join("units")).unwrap(),
        format!("broken\t\t{}\t\n", text(&out))
    );
}

#[test]
fn rustc_copy_that_cannot_record_is_a_clear_error() {
    let sb = Sandbox::new("wrapper-rustc-cannot-record");
    let (worktree_folder, copy) = install_in_worktree_folder(&sb, "rustc");
    let compiler = sb.fake_cargo(&sb.root.join("compiler"));
    fs::create_dir_all(worktree_folder.join("units")).unwrap();

    let out = run(sb.command(&copy, &sb.root).arg(&compiler).args([
        "--crate-name",
        "tiny",
        "--out-dir=/o",
    ]))
    .failure();

    assert!(out.stderr.contains("cargo-wtcache:"), "{out}");
    assert!(!was_run(&compiler), "the compiler must not run unrecorded");
}

#[test]
fn rustc_copy_given_an_out_dir_with_a_newline_is_a_clear_error() {
    let sb = Sandbox::new("wrapper-rustc-newline-out-dir");
    let (_, copy) = install_in_worktree_folder(&sb, "rustc");
    let compiler = sb.fake_cargo(&sb.root.join("compiler"));

    let out = run(sb.command(&copy, &sb.root).arg(&compiler).args([
        "--crate-name",
        "tiny",
        "--out-dir=/o\nther",
    ]))
    .failure();

    assert!(out.stderr.contains("cargo-wtcache:"), "{out}");
    assert!(!was_run(&compiler));
}

#[test]
fn rustc_copy_that_cannot_create_the_incremental_folder_is_a_clear_error() {
    let sb = Sandbox::new("wrapper-rustc-cannot-redirect");
    let (worktree_folder, copy) = install_in_worktree_folder(&sb, "rustc");
    let compiler = sb.fake_cargo(&sb.root.join("compiler"));
    write(&worktree_folder.join("incremental"), "not a folder");

    let out = run(sb.command(&copy, &sb.root).arg(&compiler).args([
        "--crate-name",
        "tiny",
        "-Cincremental=/shared/incremental",
    ]))
    .failure();

    assert!(out.stderr.contains("cargo-wtcache:"), "{out}");
    assert!(!was_run(&compiler));
}

#[test]
fn clippy_driver_copy_redirects_incremental_and_records_the_unit() {
    let sb = Sandbox::new("wrapper-clippy-records");
    let (worktree_folder, copy) = install_in_worktree_folder(&sb, "clippy-driver");
    let driver = sb.fake_cargo(&sb.root.join("driver"));
    let rustc = sb.real_rustc();

    run(sb
        .command(&copy, &sb.root)
        .arg(&rustc)
        .args([
            "--crate-name=tiny",
            "-Cextra-filename=-fedcba9876543210",
            "-Cincremental=/shared/incremental",
            "--out-dir=/o",
        ])
        .env("CARGO_WTCACHE_CLIPPY_DRIVER", &driver))
    .success();

    assert_eq!(
        take_recorded_args(&driver),
        [
            text(&rustc).to_owned(),
            "--crate-name=tiny".to_owned(),
            "-Cextra-filename=-fedcba9876543210".to_owned(),
            format!(
                "-Cincremental={}",
                text(&worktree_folder.join("incremental"))
            ),
            "--out-dir=/o".to_owned(),
        ]
    );
    assert_eq!(
        fs::read_to_string(worktree_folder.join("units")).unwrap(),
        "tiny\t-fedcba9876543210\t/o\t\n"
    );
}

/// Folders a copy may sit in that are not `g<N>`, relative to a per-case root. The last
/// case nests a non-`g<N>` folder inside a real `g<N>` one, so taking "two folders up" would
/// still land in a worktree folder.
const NOT_GENERATION_FOLDERS: &[&str] = &[
    "wt/0123456789abcdef/bin",
    "x/g",
    "x/gabc",
    "x/g-1",
    "x/g+1",
    "x/g1x",
    "wt/0123456789abcdef/g1/nested",
];

/// Every path under `dir`, so a run that creates anything at any depth shows up as a diff.
fn tree(dir: &Path) -> BTreeSet<PathBuf> {
    let mut paths = BTreeSet::new();
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            paths.extend(tree(&path));
        }
        paths.insert(path);
    }
    paths
}

/// Args that make a managed copy both redirect and record, so a stray copy doing either
/// is caught.
fn recordable_args(sb: &Sandbox) -> Vec<String> {
    vec![
        "--crate-name".to_owned(),
        "tiny".to_owned(),
        "-C".to_owned(),
        "extra-filename=-0123456789abcdef".to_owned(),
        "--out-dir".to_owned(),
        text(&sb.root.join("shared").join("deps")).to_owned(),
        "-C".to_owned(),
        format!(
            "incremental={}",
            text(&sb.root.join("shared").join("incremental"))
        ),
        format!(
            "-Cincremental={}",
            text(&sb.root.join("shared").join("incremental"))
        ),
    ]
}

#[test]
fn rustc_copy_outside_a_generation_folder_only_runs_the_compiler() {
    let sb = Sandbox::new("wrapper-rustc-stray");
    let compiler = sb.fake_cargo(&sb.root.join("compiler"));
    let strays = sb.root.join("strays");
    let copies: Vec<PathBuf> = NOT_GENERATION_FOLDERS
        .iter()
        .enumerate()
        .map(|(case, folder)| install_copy_in(&strays.join(case.to_string()).join(folder), "rustc"))
        .collect();
    let args = recordable_args(&sb);
    let before = tree(&strays);

    for copy in copies {
        run(sb
            .command(&copy, &sb.root)
            .arg(&compiler)
            .args(&args)
            .env("OUT_DIR", sb.root.join("shared").join("out")))
        .success();
        assert_eq!(take_recorded_args(&compiler), args, "{}", copy.display());
        assert_eq!(tree(&strays), before, "{}", copy.display());
    }
    assert!(!sb.root.join("shared").exists());
}

#[test]
fn clippy_driver_copy_outside_a_generation_folder_only_runs_the_driver() {
    let sb = Sandbox::new("wrapper-clippy-stray");
    let driver = sb.fake_cargo(&sb.root.join("driver"));
    let rustc = sb.real_rustc();
    let strays = sb.root.join("strays");
    let copies: Vec<PathBuf> = NOT_GENERATION_FOLDERS
        .iter()
        .enumerate()
        .map(|(case, folder)| {
            install_copy_in(&strays.join(case.to_string()).join(folder), "clippy-driver")
        })
        .collect();
    let args = recordable_args(&sb);
    let mut expected = vec![text(&rustc).to_owned()];
    expected.extend(args.iter().cloned());
    let before = tree(&strays);

    for copy in copies {
        run(sb
            .command(&copy, &sb.root)
            .arg(&rustc)
            .args(&args)
            .env("CARGO_WTCACHE_CLIPPY_DRIVER", &driver))
        .success();
        assert_eq!(take_recorded_args(&driver), expected, "{}", copy.display());
        assert_eq!(tree(&strays), before, "{}", copy.display());
    }
    assert!(!sb.root.join("shared").exists());
}

const TMPDIR_PROBE: &str = r#"fn main() {
    let record = std::env::current_exe().unwrap().with_extension("tmpdir");
    let value = std::env::var("CARGO_TARGET_TMPDIR").unwrap_or_else(|_| "unset".to_owned());
    std::fs::write(record, value).unwrap();
}
"#;

#[test]
fn only_a_managed_copy_redirects_a_set_target_tmpdir() {
    let sb = Sandbox::new("wrapper-tmpdir");
    let (worktree_folder, managed) = install_in_worktree_folder(&sb, "rustc");
    let stray = install_copy(&sb, "rustc");
    let probe = sb.compile_program(&sb.root.join("probe"), "probe", TMPDIR_PROBE);
    let shared_tmp = sb.root.join("build").join("tmp");
    let seen = |copy: &Path, tmpdir: Option<&Path>| {
        let mut cmd = sb.command(copy, &sb.root);
        cmd.arg(&probe);
        match tmpdir {
            Some(dir) => cmd.env("CARGO_TARGET_TMPDIR", dir),
            None => cmd.env_remove("CARGO_TARGET_TMPDIR"),
        };
        run(&mut cmd).success();
        let record = probe.with_extension("tmpdir");
        let value = fs::read_to_string(&record).unwrap();
        fs::remove_file(&record).unwrap();
        value
    };

    assert_eq!(seen(&managed, None), "unset");
    assert_eq!(seen(&stray, Some(&shared_tmp)), text(&shared_tmp));
    let own_tmp = worktree_folder.join("tmp");
    assert_eq!(seen(&managed, Some(&shared_tmp)), text(&own_tmp));
    assert!(own_tmp.is_dir());
}
