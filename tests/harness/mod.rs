#![allow(dead_code)]

use std::collections::BTreeSet;
use std::ffi::{OsStr, OsString};
use std::fmt;
use std::fs::{self, File};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Output, Stdio};
use std::time::{Duration, SystemTime};

pub const TOOL: &str = env!("CARGO_BIN_EXE_cargo-wtcache");
pub const EXE: &str = std::env::consts::EXE_SUFFIX;

pub const VALUE_A: &str = "alpha";
pub const VALUE_B: &str = "bravo";
pub const MEMBER: &str = "app";
pub const DEP: &str = "shareddep";

/// Added to a member's `lib.rs` to trigger `clippy::needless_return` (warn by default).
pub const LINT: &str = "\npub fn lint_me() -> i32 {\n    return 1;\n}\n";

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
    "OUT_DIR",
    // Cargo turns incremental compilation off by default when `CI` is set.
    "CI",
];
const STRIPPED_PREFIXES: &[&str] = &["CARGO_BUILD_", "GIT_"];

fn is_stripped(name: &OsStr) -> bool {
    let name = name.to_string_lossy();
    STRIPPED_VARS.contains(&name.as_ref()) || STRIPPED_PREFIXES.iter().any(|p| name.starts_with(p))
}

pub struct Sandbox {
    pub root: PathBuf,
    /// Not created by the harness.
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

    /// Prepends `wtcache`, as cargo does when it runs the subcommand.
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

    pub fn real_rustc(&self) -> PathBuf {
        self.toolchain_bin("rustc")
    }

    /// A toolchain program whose output differs from rustc's.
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

    pub fn fake_cargo(&self, dir: &Path) -> PathBuf {
        self.compile_program(dir, "cargo", FAKE_CARGO)
    }

    pub fn require_clippy(&self) {
        let out = self.cargo(&self.root, ["clippy", "--version"]);
        assert!(
            out.status.success(),
            "this test needs clippy: `rustup component add clippy`\n{out}"
        );
    }
}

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

pub fn compiled(cargo_stderr: &str, krate: &str) -> bool {
    has_status_line(cargo_stderr, "Compiling", krate)
}

/// Needs `-v`: cargo prints `Fresh` lines only then.
pub fn fresh(cargo_stderr: &str, krate: &str) -> bool {
    has_status_line(cargo_stderr, "Fresh", krate)
}

pub fn checked(cargo_stderr: &str, krate: &str) -> bool {
    has_status_line(cargo_stderr, "Checking", krate)
}

fn has_status_line(cargo_stderr: &str, status: &str, krate: &str) -> bool {
    let prefix = format!("{status} {krate} v");
    cargo_stderr
        .lines()
        .any(|line| line.trim_start().starts_with(&prefix))
}

pub fn write(path: &Path, contents: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, contents).unwrap();
}

/// One hour back: older than any build output made during the test.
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

/// Every file under `dir` at any depth; empty when `dir` doesn't exist.
pub fn files_under(dir: &Path) -> BTreeSet<PathBuf> {
    let mut files = BTreeSet::new();
    let Ok(entries) = fs::read_dir(dir) else {
        return files;
    };
    for entry in entries {
        let path = entry.unwrap().path();
        if path.is_dir() {
            files.extend(files_under(&path));
        } else {
            files.insert(path);
        }
    }
    files
}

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

pub fn rust_literal(path: &Path) -> String {
    format!("{:?}", path.to_str().unwrap())
}

const FAKE_CARGO: &str = r#"use std::io::Write;

fn main() {
    let record = std::env::current_exe().unwrap().with_extension("args");
    let mut file = std::fs::File::create(record).unwrap();
    for arg in std::env::args_os().skip(1) {
        writeln!(file, "{}", arg.to_string_lossy()).unwrap();
    }
}
"#;

/// Removes the record, so the next call sees only a later run.
pub fn take_recorded_args(fake: &Path) -> Vec<String> {
    let record = fake.with_extension("args");
    let contents =
        fs::read_to_string(&record).unwrap_or_else(|_| panic!("{} was not run", fake.display()));
    fs::remove_file(&record).unwrap();
    contents.lines().map(str::to_owned).collect()
}

pub fn was_run(fake: &Path) -> bool {
    fake.with_extension("args").exists()
}

pub struct Entry {
    pub dir: PathBuf,
    pub worktree: PathBuf,
}

impl Entry {
    pub fn repo_dir(&self) -> &Path {
        self.dir.parent().unwrap().parent().unwrap()
    }

    pub fn shared_build_dir(&self) -> PathBuf {
        self.repo_dir().join("build")
    }

    pub fn rustc_wrapper(&self) -> PathBuf {
        self.rustc_wrapper_in(0)
    }

    pub fn clippy_wrapper(&self) -> PathBuf {
        self.clippy_wrapper_in(0)
    }

    pub fn rustc_wrapper_in(&self, generation: u32) -> PathBuf {
        self.dir
            .join(format!("g{generation}"))
            .join(format!("rustc{EXE}"))
    }

    pub fn clippy_wrapper_in(&self, generation: u32) -> PathBuf {
        self.dir
            .join(format!("g{generation}"))
            .join(format!("clippy-driver{EXE}"))
    }

    pub fn generation_file(&self) -> PathBuf {
        self.dir.join("generation")
    }

    pub fn units_file(&self) -> PathBuf {
        self.dir.join("units")
    }

    pub fn incremental_dir(&self) -> PathBuf {
        self.dir.join("incremental")
    }

    pub fn isolated_dir(&self) -> PathBuf {
        self.dir.join("isolated")
    }

    pub fn tmp_dir(&self) -> PathBuf {
        self.dir.join("tmp")
    }
}

#[derive(Debug)]
pub struct Unit {
    pub name: String,
    pub extra_filename: String,
    pub out_dir: String,
    pub out_dir_env: String,
}

pub fn units(entry: &Entry) -> Vec<Unit> {
    let path = entry.units_file();
    let contents = fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    assert!(contents.ends_with('\n'), "{contents:?}");
    contents
        .lines()
        .map(|line| {
            let fields: Vec<&str> = line.split('\t').collect();
            let [name, extra_filename, out_dir, out_dir_env] = fields[..] else {
                panic!("not 4 tab-separated fields: {line:?}");
            };
            Unit {
                name: name.to_owned(),
                extra_filename: extra_filename.to_owned(),
                out_dir: out_dir.to_owned(),
                out_dir_env: out_dir_env.to_owned(),
            }
        })
        .collect()
}

/// The files the spec says `clean` and `prune` delete for `entry`'s records: in each out dir,
/// whatever is named `*<name><extra filename>*` (records without an extra filename name
/// nothing there), and all of the folder containing OUT_DIR.
pub fn recorded_files(entry: &Entry) -> BTreeSet<PathBuf> {
    let mut files = BTreeSet::new();
    for unit in units(entry) {
        if !unit.extra_filename.is_empty() {
            let stem = format!("{}{}", unit.name, unit.extra_filename);
            for item in fs::read_dir(&unit.out_dir).unwrap() {
                let path = item.unwrap().path();
                if path.file_name().unwrap().to_string_lossy().contains(&stem) {
                    if path.is_dir() {
                        files.extend(files_under(&path));
                    } else {
                        files.insert(path);
                    }
                }
            }
        }
        if !unit.out_dir_env.is_empty() {
            files.extend(files_under(Path::new(&unit.out_dir_env).parent().unwrap()));
        }
    }
    assert!(
        !files.is_empty(),
        "{} records no files",
        entry.dir.display()
    );
    files
}

pub const BUILD_SCRIPT_MARKER: &str = "build-script-ran";
const BUILD_SCRIPT: &str = r#"fn main() {
    let out_dir = std::env::var_os("OUT_DIR").unwrap();
    std::fs::write(std::path::Path::new(&out_dir).join("build-script-ran"), "").unwrap();
}
"#;

pub fn add_build_script(worktree: &Path) {
    write(&worktree.join(MEMBER).join("build.rs"), BUILD_SCRIPT);
}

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

    pub fn app(&self, worktree: &Path) -> PathBuf {
        worktree.join("target/debug").join(format!("{MEMBER}{EXE}"))
    }

    pub fn run_app(&self, worktree: &Path) -> String {
        let app = self.app(worktree);
        assert!(app.exists(), "{} was not built", app.display());
        self.sandbox.program(&app, [] as [&str; 0]).success().stdout
    }

    pub fn lib_rs(&self, worktree: &Path) -> PathBuf {
        worktree.join(MEMBER).join("src/lib.rs")
    }
}

pub fn value_line(value: &str) -> String {
    format!("value={value} dep={DEP}")
}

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

pub fn write_plain_package(dir: &Path, value: &str) {
    write(&dir.join("Cargo.toml"), &package_manifest("plain", ""));
    write(
        &dir.join("src/main.rs"),
        &format!("fn main() {{\n    println!(\"plain={value}\");\n}}\n"),
    );
}
