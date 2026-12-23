//! End-to-end harness for the launcher and wrapper tests (step 2b spec, section 4).
//!
//! - `Sandbox`: a fresh temp dir per test, and commands that run with a stripped, hermetic
//!   environment (own cache dir, own `CARGO_HOME`, git identity and config from env, offline).
//! - `FakeRepo`: a main clone (worktree A) and a second worktree B of a small Cargo workspace,
//!   whose member depends on a path crate outside the repo (stands in for a registry crate).
//! - Cache inspection based only on the spec's layout:
//!   `<cache>/<repo-key>/{build, wt/<id>/{path, g0/rustc, g0/clippy-driver, isolated}}`.
#![allow(dead_code)]

use std::ffi::{OsStr, OsString};
use std::fmt;
use std::fs::{self, File};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Output, Stdio};
use std::time::{Duration, SystemTime};

pub const TOOL: &str = env!("CARGO_BIN_EXE_cargo-wtcache");
pub const EXE: &str = std::env::consts::EXE_SUFFIX;

/// What worktree A's and B's member crate print (`value=<value> dep=<dep>`).
pub const VALUE_A: &str = "alpha";
pub const VALUE_B: &str = "bravo";
/// The workspace member and the shared path dependency outside the repo.
pub const MEMBER: &str = "app";
pub const DEP: &str = "shareddep";

/// Added to a member's `lib.rs` to trigger `clippy::needless_return` (warn by default).
pub const LINT: &str = "\npub fn lint_me() -> i32 {\n    return 1;\n}\n";

/// The variables the member program reports (`ENV <name>=<value>`) when run with `--env`.
pub const LEAK_VARS: &[&str] = &[
    "CARGO_BUILD_BUILD_DIR",
    "RUSTC_WORKSPACE_WRAPPER",
    "CARGO_BUILD_RUSTC_WORKSPACE_WRAPPER",
    "CLIPPY_ARGS",
    "CARGO_WTCACHE_CLIPPY_DRIVER",
];

const STRIPPED_VARS: &[&str] = &[
    "RUSTC_WRAPPER",
    "RUSTC_WORKSPACE_WRAPPER",
    "CARGO_TARGET_DIR",
    "CARGO_INCREMENTAL",
    "RUSTFLAGS",
    "CARGO_ENCODED_RUSTFLAGS",
    "RUSTDOCFLAGS",
    "CLIPPY_ARGS",
    "CARGO_WTCACHE_CLIPPY_DRIVER",
    "CARGO_WTCACHE_DIR",
    "CARGO_HOME",
];
const STRIPPED_PREFIXES: &[&str] = &["CARGO_BUILD_", "GIT_"];

fn is_stripped(name: &OsStr) -> bool {
    let name = name.to_string_lossy();
    STRIPPED_VARS.contains(&name.as_ref()) || STRIPPED_PREFIXES.iter().any(|p| name.starts_with(p))
}

// ---- sandbox ------------------------------------------------------------------------

pub struct Sandbox {
    pub root: PathBuf,
    /// The tool's cache root (`CARGO_WTCACHE_DIR`); not created by the harness.
    pub cache: PathBuf,
    cargo_home: PathBuf,
    git_config: PathBuf,
}

impl Sandbox {
    pub fn new(test_name: &str) -> Self {
        Self::with_cache_name(test_name, "cache")
    }

    pub fn with_cache_name(test_name: &str, cache_name: &str) -> Self {
        let root = fresh_dir(
            &PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
                .join("e2e")
                .join(test_name),
        );
        let cargo_home = root.join("cargo-home");
        fs::create_dir_all(&cargo_home).unwrap();
        let git_config = root.join("gitconfig");
        fs::write(&git_config, "").unwrap();
        Sandbox {
            cache: root.join(cache_name),
            root,
            cargo_home,
            git_config,
        }
    }

    /// `program` in `dir`, with the stripped environment.
    pub fn command(&self, program: impl AsRef<OsStr>, dir: &Path) -> Command {
        let mut cmd = Command::new(program);
        cmd.current_dir(dir);
        for (name, _) in std::env::vars_os() {
            if is_stripped(&name) {
                cmd.env_remove(name);
            }
        }
        cmd.env("CARGO_WTCACHE_DIR", &self.cache)
            .env("CARGO_HOME", &self.cargo_home)
            .env("CARGO_NET_OFFLINE", "true")
            .env("CARGO_TERM_COLOR", "never")
            .env("PATH", toolchain_first_path())
            // Keeps git from finding the repo this test suite itself lives in.
            .env("GIT_CEILING_DIRECTORIES", &self.root)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", &self.git_config)
            .env("GIT_AUTHOR_NAME", "Test")
            .env("GIT_AUTHOR_EMAIL", "test@example.com")
            .env("GIT_COMMITTER_NAME", "Test")
            .env("GIT_COMMITTER_EMAIL", "test@example.com");
        cmd
    }

    /// `cargo-wtcache wtcache <args>` in `dir`, as cargo would invoke the subcommand.
    pub fn tool_command<I, S>(&self, dir: &Path, args: I) -> Command
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        let mut cmd = self.command(TOOL, dir);
        cmd.arg("wtcache").args(args);
        cmd
    }

    pub fn tool<I, S>(&self, dir: &Path, args: I) -> Outcome
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        run(&mut self.tool_command(dir, args))
    }

    /// Plain cargo (the one running this test suite), no tool involved.
    pub fn cargo<I, S>(&self, dir: &Path, args: I) -> Outcome
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        run(self.command(cargo_bin(), dir).args(args))
    }

    pub fn git(&self, dir: &Path, args: &[&str]) {
        run(self.command("git", dir).args(args)).success();
    }

    pub fn program<I, S>(&self, program: &Path, args: I) -> Outcome
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        run(self.command(program, &self.root).args(args))
    }

    /// `<sysroot>/bin/rustc` of the toolchain under test.
    pub fn real_rustc(&self) -> PathBuf {
        self.toolchain_bin("rustc")
    }

    /// `<sysroot>/bin/rustdoc`: a toolchain program whose output differs from rustc's.
    pub fn real_rustdoc(&self) -> PathBuf {
        self.toolchain_bin("rustdoc")
    }

    fn toolchain_bin(&self, stem: &str) -> PathBuf {
        let sysroot = run(self
            .command("rustc", &self.root)
            .args(["--print", "sysroot"]))
        .success();
        PathBuf::from(sysroot.stdout.trim())
            .join("bin")
            .join(format!("{stem}{EXE}"))
    }

    /// Compiles the one-file Rust program `source` to `<dir>/<stem>[.exe]`.
    pub fn compile_program(&self, dir: &Path, stem: &str, source: &str) -> PathBuf {
        let src = dir.join(format!("{stem}.rs"));
        write(&src, source);
        let exe = dir.join(format!("{stem}{EXE}"));
        run(self
            .command("rustc", dir)
            .args(["--edition", "2021", "-o"])
            .arg(&exe)
            .arg(&src))
        .success();
        exe
    }

    /// A fake `<dir>/cargo[.exe]` that records the args it gets; read them with
    /// `take_recorded_args`.
    pub fn fake_cargo(&self, dir: &Path) -> PathBuf {
        self.compile_program(dir, "cargo", FAKE_CARGO)
    }

    /// Panics with a clear message when clippy isn't installed for the toolchain.
    pub fn require_clippy(&self) {
        let out = self.cargo(&self.root, ["clippy", "--version"]);
        assert!(
            out.status.success(),
            "this test needs clippy: `rustup component add clippy`\n{out}"
        );
    }
}

/// The cargo binary running this test suite.
fn cargo_bin() -> PathBuf {
    PathBuf::from(env!("CARGO"))
}

/// `PATH` with the toolchain's bin dir first, so `cargo`, `rustc` and `cargo-clippy`
/// resolve to the toolchain under test without a rustup proxy (which `CARGO_HOME` would move).
fn toolchain_first_path() -> OsString {
    let bin = cargo_bin().parent().unwrap().to_path_buf();
    let rest = std::env::var_os("PATH").unwrap_or_default();
    std::env::join_paths(std::iter::once(bin).chain(std::env::split_paths(&rest))).unwrap()
}

/// The harness's `PATH` with `dir` in front of it.
pub fn path_with_first(dir: &Path) -> OsString {
    let rest = toolchain_first_path();
    std::env::join_paths(std::iter::once(dir.to_path_buf()).chain(std::env::split_paths(&rest)))
        .unwrap()
}

fn fresh_dir(dir: &Path) -> PathBuf {
    let _ = fs::remove_dir_all(dir);
    fs::create_dir_all(dir).unwrap();
    real_path(dir)
}

/// The canonical path on Unix (so it matches what git and `current_dir` report);
/// as is on Windows, where canonical paths get a `\\?\` prefix nothing else prints.
fn real_path(dir: &Path) -> PathBuf {
    if cfg!(windows) {
        dir.to_path_buf()
    } else {
        fs::canonicalize(dir).unwrap()
    }
}

// ---- running processes ---------------------------------------------------------------

pub struct Outcome {
    pub command: String,
    pub status: ExitStatus,
    pub stdout: String,
    pub stderr: String,
}

impl Outcome {
    pub fn success(self) -> Self {
        assert!(self.status.success(), "expected success\n{self}");
        self
    }

    pub fn failure(self) -> Self {
        assert!(!self.status.success(), "expected failure\n{self}");
        self
    }
}

impl fmt::Display for Outcome {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "command: {}\nstatus: {}\n--- stdout ---\n{}\n--- stderr ---\n{}",
            self.command, self.status, self.stdout, self.stderr
        )
    }
}

pub fn run(cmd: &mut Command) -> Outcome {
    run_with_stdin(cmd, b"")
}

pub fn run_with_stdin(cmd: &mut Command, stdin: &[u8]) -> Outcome {
    let command = format!("{cmd:?}");
    let output = output_with_stdin(cmd, stdin).unwrap_or_else(|e| panic!("{command}: {e}"));
    Outcome {
        command,
        status: output.status,
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    }
}

fn output_with_stdin(cmd: &mut Command, stdin: &[u8]) -> std::io::Result<Output> {
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = spawn(cmd)?;
    let mut pipe = child.stdin.take().unwrap();
    // A process that doesn't read stdin may exit before this write: ignore that.
    let _ = pipe.write_all(stdin);
    drop(pipe);
    child.wait_with_output()
}

/// Spawns `cmd`, retrying "text file busy": a freshly copied executable can still be open
/// for writing in a child forked by a parallel test.
pub fn spawn(cmd: &mut Command) -> std::io::Result<Child> {
    let mut attempts = 0;
    loop {
        match cmd.spawn() {
            Err(e) if e.kind() == ErrorKind::ExecutableFileBusy && attempts < 20 => {
                attempts += 1;
                std::thread::sleep(Duration::from_millis(50));
            }
            other => return other,
        }
    }
}

/// Whether cargo's output says `krate` was compiled / was fresh (`-v` prints `Fresh` lines).
pub fn compiled(cargo_stderr: &str, krate: &str) -> bool {
    has_status_line(cargo_stderr, "Compiling", krate)
}

pub fn fresh(cargo_stderr: &str, krate: &str) -> bool {
    has_status_line(cargo_stderr, "Fresh", krate)
}

/// Whether `cargo check` output says `krate` was checked (not reused).
pub fn checked(cargo_stderr: &str, krate: &str) -> bool {
    has_status_line(cargo_stderr, "Checking", krate)
}

fn has_status_line(cargo_stderr: &str, status: &str, krate: &str) -> bool {
    let prefix = format!("{status} {krate} v");
    cargo_stderr
        .lines()
        .any(|line| line.trim_start().starts_with(&prefix))
}

// ---- files ---------------------------------------------------------------------------

pub fn write(path: &Path, contents: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, contents).unwrap();
}

/// Sets every file under `dir` (except `.git` and `target`) to a modification time one hour
/// in the past, i.e. older than any build output made during the test.
pub fn make_old(dir: &Path) {
    let old = SystemTime::now() - Duration::from_secs(3600);
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap();
        if name == ".git" || name == "target" {
            continue;
        }
        if path.is_dir() {
            make_old(&path);
        } else {
            let file = File::options().write(true).open(&path).unwrap();
            file.set_modified(old).unwrap();
        }
    }
}

/// Whether `dir` contains at least one file, at any depth. False when `dir` doesn't exist.
pub fn has_files(dir: &Path) -> bool {
    let Ok(entries) = fs::read_dir(dir) else {
        return false;
    };
    entries
        .map(|e| e.unwrap().path())
        .any(|p| !p.is_dir() || has_files(&p))
}

pub fn same_path(a: &Path, b: &Path) -> bool {
    let canonical = |p: &Path| fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    canonical(a) == canonical(b)
}

/// `path` as a Rust string literal, for embedding in a compiled helper program.
pub fn rust_literal(path: &Path) -> String {
    format!("{:?}", path.to_str().unwrap())
}

// ---- fake programs -------------------------------------------------------------------

/// Writes its args, one per line, to `<own path without extension>.args`, and exits 0.
const FAKE_CARGO: &str = r#"use std::io::Write;

fn main() {
    let record = std::env::current_exe().unwrap().with_extension("args");
    let mut file = std::fs::File::create(record).unwrap();
    for arg in std::env::args_os().skip(1) {
        writeln!(file, "{}", arg.to_string_lossy()).unwrap();
    }
}
"#;

/// The args the fake cargo at `fake` was last run with. Removes the record, so the next call
/// sees only a later run. Panics if the fake wasn't run.
pub fn take_recorded_args(fake: &Path) -> Vec<String> {
    let record = fake.with_extension("args");
    let contents =
        fs::read_to_string(&record).unwrap_or_else(|_| panic!("{} was not run", fake.display()));
    fs::remove_file(&record).unwrap();
    contents.lines().map(str::to_owned).collect()
}

/// Whether the fake cargo at `fake` was run since its record was last taken.
pub fn was_run(fake: &Path) -> bool {
    fake.with_extension("args").exists()
}

// ---- cache layout --------------------------------------------------------------------

/// A per-worktree cache entry, `<cache>/<repo-key>/wt/<id>`.
pub struct Entry {
    pub dir: PathBuf,
    /// The worktree root recorded in `<dir>/path`.
    pub worktree: PathBuf,
}

impl Entry {
    /// `<cache>/<repo-key>`.
    pub fn repo_dir(&self) -> &Path {
        self.dir.parent().unwrap().parent().unwrap()
    }

    pub fn shared_build_dir(&self) -> PathBuf {
        self.repo_dir().join("build")
    }

    pub fn rustc_wrapper(&self) -> PathBuf {
        self.dir.join("g0").join(format!("rustc{EXE}"))
    }

    pub fn clippy_wrapper(&self) -> PathBuf {
        self.dir.join("g0").join(format!("clippy-driver{EXE}"))
    }

    pub fn isolated_dir(&self) -> PathBuf {
        self.dir.join("isolated")
    }
}

/// Every `<cache>/<repo-key>/wt/<id>` that holds a `path` file.
pub fn entries(cache: &Path) -> Vec<Entry> {
    let mut found = Vec::new();
    for repo_dir in sub_dirs(cache) {
        for dir in sub_dirs(&repo_dir.join("wt")) {
            if let Ok(contents) = fs::read_to_string(dir.join("path")) {
                let worktree = PathBuf::from(contents.trim_end_matches(['\r', '\n']));
                found.push(Entry { dir, worktree });
            }
        }
    }
    found
}

/// The cache entry of `worktree`; panics unless there is exactly one.
pub fn entry_for(cache: &Path, worktree: &Path) -> Entry {
    let all = entries(cache);
    let listing: Vec<_> = all
        .iter()
        .map(|e| (e.dir.clone(), e.worktree.clone()))
        .collect();
    let mut matching: Vec<Entry> = all
        .into_iter()
        .filter(|e| same_path(&e.worktree, worktree))
        .collect();
    assert_eq!(
        matching.len(),
        1,
        "expected one cache entry for {}, found: {listing:#?}",
        worktree.display()
    );
    matching.pop().unwrap()
}

fn sub_dirs(dir: &Path) -> Vec<PathBuf> {
    let Ok(read) = fs::read_dir(dir) else {
        return Vec::new();
    };
    read.map(|e| e.unwrap().path())
        .filter(|p| p.is_dir())
        .collect()
}

// ---- fake repo -----------------------------------------------------------------------

/// `<root>/repo` (main clone, worktree A, prints `VALUE_A`), `<root>/wt-b` (worktree B, prints
/// `VALUE_B`, committed on its own branch) and `<root>/dep` (path dependency outside the repo).
pub struct FakeRepo {
    pub sandbox: Sandbox,
    pub a: PathBuf,
    pub b: PathBuf,
    pub dep: PathBuf,
}

impl FakeRepo {
    pub fn new(test_name: &str) -> Self {
        Self::in_sandbox(Sandbox::new(test_name))
    }

    pub fn in_sandbox(sandbox: Sandbox) -> Self {
        let root = sandbox.root.clone();
        let dep = root.join("dep");
        write(&dep.join("Cargo.toml"), &package_manifest(DEP, ""));
        write(
            &dep.join("src/lib.rs"),
            &format!("pub const NAME: &str = \"{DEP}\";\n"),
        );

        let a = root.join("repo");
        write(
            &a.join("Cargo.toml"),
            &format!("[workspace]\nmembers = [\"{MEMBER}\"]\nresolver = \"2\"\n"),
        );
        let dependency = format!("[dependencies]\n{DEP} = {{ path = \"../../dep\" }}\n");
        write(
            &a.join(MEMBER).join("Cargo.toml"),
            &package_manifest(MEMBER, &dependency),
        );
        write(&a.join(MEMBER).join("src/main.rs"), MEMBER_MAIN);
        write_member_lib(&a, VALUE_A, "");
        sandbox
            .cargo(&a, ["generate-lockfile", "--offline"])
            .success();
        sandbox.git(&a, &["init", "-q"]);
        sandbox.git(&a, &["add", "-A"]);
        sandbox.git(&a, &["commit", "-q", "-m", "init"]);

        let b = root.join("wt-b");
        sandbox.git(&a, &["worktree", "add", "-q", b.to_str().unwrap()]);
        write_member_lib(&b, VALUE_B, "");
        sandbox.git(&b, &["commit", "-q", "-a", "-m", "bravo"]);

        FakeRepo {
            sandbox,
            a,
            b: real_path(&b),
            dep,
        }
    }

    /// Gives B's sources modification times older than A's build outputs.
    pub fn age_b(&self) {
        make_old(&self.b);
    }

    /// The member binary in `<worktree>/target/debug`.
    pub fn app(&self, worktree: &Path) -> PathBuf {
        worktree.join("target/debug").join(format!("{MEMBER}{EXE}"))
    }

    /// Runs the member binary of `worktree`'s `./target` and returns its stdout.
    pub fn run_app(&self, worktree: &Path) -> String {
        let app = self.app(worktree);
        assert!(app.exists(), "{} was not built", app.display());
        self.sandbox.program(&app, [] as [&str; 0]).success().stdout
    }

    pub fn lib_rs(&self, worktree: &Path) -> PathBuf {
        worktree.join(MEMBER).join("src/lib.rs")
    }
}

/// What the member binary prints for `value` (followed by the dependency's name).
pub fn value_line(value: &str) -> String {
    format!("value={value} dep={DEP}")
}

/// Writes the member's `lib.rs` in `worktree`: `value`, a doc line naming it, the env report.
pub fn write_member_lib(worktree: &Path, value: &str, extra: &str) {
    let lib = format!(
        "/// Worktree value: {value}\npub const VALUE: &str = \"{value}\";\n{MEMBER_LIB_REST}{extra}"
    );
    write(&worktree.join(MEMBER).join("src/lib.rs"), &lib);
}

fn package_manifest(name: &str, rest: &str) -> String {
    format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n{rest}")
}

const MEMBER_MAIN: &str = r#"fn main() {
    if std::env::args().any(|arg| arg == "--env") {
        print!("{}", app::env_report());
    } else {
        println!("value={} dep={}", app::VALUE, shareddep::NAME);
    }
}
"#;

const MEMBER_LIB_REST: &str = r#"
const LEAK_VARS: [&str; 5] = [
    "CARGO_BUILD_BUILD_DIR",
    "RUSTC_WORKSPACE_WRAPPER",
    "CARGO_BUILD_RUSTC_WORKSPACE_WRAPPER",
    "CLIPPY_ARGS",
    "CARGO_WTCACHE_CLIPPY_DRIVER",
];

/// One `ENV <name>=<value>` line per variable; empty value when unset.
pub fn env_report() -> String {
    LEAK_VARS
        .iter()
        .map(|name| {
            let value = std::env::var_os(name).unwrap_or_default();
            format!("ENV {name}={}\n", value.to_string_lossy())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn print_env() {
        print!("{}", super::env_report());
    }
}
"#;

/// A standalone package outside any git repo, printing `plain=<value>`.
pub fn write_plain_package(dir: &Path, value: &str) {
    write(&dir.join("Cargo.toml"), &package_manifest("plain", ""));
    write(
        &dir.join("src/main.rs"),
        &format!("fn main() {{\n    println!(\"plain={value}\");\n}}\n"),
    );
}
