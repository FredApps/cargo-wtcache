//! Classifies the cargo args the tool was invoked with.

use std::ffi::{OsStr, OsString};
use std::path::PathBuf;

/// How a cargo invocation is run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Class {
    /// Uses the repo's shared build dir.
    Shared,
    /// Emulated as `cargo check` with the tool's clippy-driver wrapper.
    Clippy,
    /// Uses the worktree's own build dir.
    Isolated,
    /// Goes straight to the real cargo.
    PassThrough,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Route {
    pub class: Class,
    /// `+toolchain`, only if it is the first arg.
    pub toolchain: Option<OsString>,
    /// The subcommand as written (aliases are not expanded).
    pub subcommand: Option<OsString>,
    /// Value of `--manifest-path` after the subcommand, before `--`.
    pub manifest_path: Option<PathBuf>,
    /// Value of the global `-C` option.
    pub dir: Option<PathBuf>,
    /// The args to forward to cargo, verbatim.
    pub args: Vec<OsString>,
}

const SHARED: &[&str] = &[
    "build", "check", "test", "run", "bench", "doc", "b", "c", "t", "r", "d",
];
const PASS_THROUGH: &[&str] = &["--version", "-V", "--help", "-h"];
const BOOL_GLOBALS: &[&str] = &[
    "--verbose",
    "-q",
    "--quiet",
    "--frozen",
    "--locked",
    "--offline",
];
const VALUE_GLOBALS: &[&str] = &["--color", "--config", "-Z", "-C"];

/// Routes `args` (argv without argv[0]); a leading literal `wtcache` is dropped.
pub fn route(args: &[OsString]) -> Route {
    let args = match args.first() {
        Some(first) if first == "wtcache" => &args[1..],
        _ => args,
    };
    let toolchain = args.first().filter(|a| is_toolchain(a)).cloned();
    let prefix = scan_prefix(args);
    let suffix = prefix
        .subcommand
        .map(|i| scan_suffix(&args[i + 1..]))
        .unwrap_or_default();
    let subcommand = prefix.subcommand.map(|i| args[i].clone());

    let class = match &subcommand {
        _ if prefix.pass_through || suffix.pass_through => Class::PassThrough,
        None => Class::PassThrough,
        Some(sub) if SHARED.iter().any(|s| sub == *s) => Class::Shared,
        // The real `cargo clippy --explain <lint>` only prints the lint's docs.
        Some(sub) if sub == "clippy" && suffix.explain => Class::PassThrough,
        Some(sub) if sub == "clippy" && !suffix.fix => Class::Clippy,
        Some(_) => Class::Isolated,
    };

    Route {
        class,
        toolchain,
        subcommand,
        manifest_path: suffix.manifest_path,
        dir: prefix.dir,
        args: args.to_vec(),
    }
}

/// Index of the subcommand in `args` (`wtcache` already dropped).
pub(crate) fn subcommand_index(args: &[OsString]) -> Option<usize> {
    scan_prefix(args).subcommand
}

/// What the args before the subcommand say.
struct Prefix {
    subcommand: Option<usize>,
    dir: Option<PathBuf>,
    pass_through: bool,
}

fn scan_prefix(args: &[OsString]) -> Prefix {
    let mut prefix = Prefix {
        subcommand: None,
        dir: None,
        pass_through: false,
    };
    let mut i = usize::from(args.first().is_some_and(|a| is_toolchain(a)));
    while let Some(arg) = args.get(i) {
        if arg == "--" {
            break;
        } else if PASS_THROUGH.iter().any(|f| arg == *f) {
            prefix.pass_through = true;
        } else if VALUE_GLOBALS.iter().any(|f| arg == *f) {
            i += 1;
            if arg == "-C" {
                prefix.dir = args.get(i).map(PathBuf::from);
            }
        } else if let Some(dir) = strip_prefix(arg, "-C") {
            prefix.dir = Some(PathBuf::from(dir));
        } else if !is_bool_global(arg) && !is_attached_value_global(arg) {
            prefix.subcommand = Some(i);
            break;
        }
        i += 1;
    }
    prefix
}

fn is_toolchain(arg: &OsStr) -> bool {
    arg.as_encoded_bytes().starts_with(b"+")
}

/// `-v`, `-vv`, ... or another boolean global flag.
fn is_bool_global(arg: &OsStr) -> bool {
    let bytes = arg.as_encoded_bytes();
    let verbose = bytes.len() > 1 && bytes[0] == b'-' && bytes[1..].iter().all(|&b| b == b'v');
    verbose || BOOL_GLOBALS.iter().any(|f| arg == *f)
}

/// `--color=v`, `--config=v` or `-Zflag` (`-Cdir` is handled separately).
fn is_attached_value_global(arg: &OsStr) -> bool {
    ["--color=", "--config=", "-Z"]
        .iter()
        .any(|p| strip_prefix(arg, p).is_some())
}

/// What the args between the subcommand and `--` say.
#[derive(Default)]
struct Suffix {
    manifest_path: Option<PathBuf>,
    fix: bool,
    explain: bool,
    pass_through: bool,
}

fn scan_suffix(args: &[OsString]) -> Suffix {
    let mut suffix = Suffix::default();
    let mut args = args.iter().take_while(|a| *a != "--");
    while let Some(arg) = args.next() {
        if arg == "--manifest-path" {
            suffix.manifest_path = args.next().map(PathBuf::from);
        } else if let Some(path) = strip_prefix(arg, "--manifest-path=") {
            suffix.manifest_path = Some(PathBuf::from(path));
        } else if arg == "--fix" {
            suffix.fix = true;
        } else if arg == "--explain" || strip_prefix(arg, "--explain=").is_some() {
            suffix.explain = true;
        } else if PASS_THROUGH.iter().any(|f| arg == *f) {
            suffix.pass_through = true;
        }
    }
    suffix
}

/// The rest of `arg` after the ASCII `prefix`, if `arg` starts with it.
pub(crate) fn strip_prefix<'a>(arg: &'a OsStr, prefix: &str) -> Option<&'a OsStr> {
    debug_assert!(!prefix.is_empty() && prefix.is_ascii());
    let rest = arg.as_encoded_bytes().strip_prefix(prefix.as_bytes())?;
    // SAFETY: `rest` comes from `as_encoded_bytes` and is split right after a
    // non-empty ASCII (so valid UTF-8) substring.
    Some(unsafe { OsStr::from_encoded_bytes_unchecked(rest) })
}
