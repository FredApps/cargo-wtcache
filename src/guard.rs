//! Refuses to run when the user already has a rustc workspace wrapper: the
//! tool's own wrapper would silently replace it.

use crate::route::strip_prefix;
use std::ffi::OsString;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

const ENV_VARS: &[&str] = &[
    "RUSTC_WORKSPACE_WRAPPER",
    "CARGO_BUILD_RUSTC_WORKSPACE_WRAPPER",
];

/// Where an existing workspace wrapper was found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WrapperSource {
    /// Name of the env var that is set.
    Env(String),
    /// The `--config` value that sets it.
    ConfigArg(String),
    /// The config file that sets it.
    ConfigFile(PathBuf),
}

impl fmt::Display for WrapperSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "cargo-wtcache: a rustc workspace wrapper is already set by "
        )?;
        match self {
            WrapperSource::Env(name) => write!(f, "the environment variable {name}")?,
            WrapperSource::ConfigArg(value) => write!(f, "the argument --config {value}")?,
            WrapperSource::ConfigFile(file) => write!(f, "{}", file.display())?,
        }
        write!(
            f,
            "; cargo-wtcache needs its own workspace wrapper and would replace it. \
             Remove that setting to use cargo-wtcache."
        )
    }
}

/// Finds a non-empty `build.rustc-workspace-wrapper` in the env, the routed
/// `args`, or the Cargo config files seen from `start_dir`.
///
/// The parent walk stops at `ceiling` (inclusive), or at the filesystem root.
pub fn find_wrapper(
    args: &[OsString],
    env: impl Fn(&str) -> Option<OsString>,
    start_dir: &Path,
    cargo_home: &Path,
    ceiling: Option<&Path>,
) -> Option<WrapperSource> {
    env_wrapper(env)
        .or_else(|| config_arg_wrapper(args))
        .or_else(|| config_file_wrapper(start_dir, cargo_home, ceiling))
}

fn env_wrapper(env: impl Fn(&str) -> Option<OsString>) -> Option<WrapperSource> {
    ENV_VARS
        .iter()
        .find(|name| env(name).is_some_and(|v| !v.is_empty()))
        .map(|name| WrapperSource::Env(name.to_string()))
}

fn config_arg_wrapper(args: &[OsString]) -> Option<WrapperSource> {
    let mut args = args.iter().take_while(|a| *a != "--");
    while let Some(arg) = args.next() {
        let value = if arg == "--config" {
            args.next().map(|v| v.as_os_str())
        } else {
            strip_prefix(arg, "--config=")
        };
        if let Some(value) = value.map(|v| v.to_string_lossy())
            && config_sets_wrapper(&value)
        {
            return Some(WrapperSource::ConfigArg(value.into_owned()));
        }
    }
    None
}

fn config_file_wrapper(
    start_dir: &Path,
    cargo_home: &Path,
    ceiling: Option<&Path>,
) -> Option<WrapperSource> {
    let mut files = Vec::new();
    for dir in start_dir.ancestors() {
        files.push(dir.join(".cargo/config.toml"));
        files.push(dir.join(".cargo/config"));
        if Some(dir) == ceiling {
            break;
        }
    }
    files.push(cargo_home.join("config.toml"));
    files.push(cargo_home.join("config"));

    files
        .into_iter()
        .find(|file| fs::read_to_string(file).is_ok_and(|c| config_sets_wrapper(&c)))
        .map(WrapperSource::ConfigFile)
}

/// Whether one Cargo config file sets a non-empty `build.rustc-workspace-wrapper`.
///
/// A line-based reading of the TOML: enough for `[build]` tables and dotted keys.
pub fn config_sets_wrapper(contents: &str) -> bool {
    // Cargo accepts a leading UTF-8 BOM, which `str::trim` does not remove.
    let contents = contents.strip_prefix('\u{feff}').unwrap_or(contents);
    let mut table = String::new();
    for line in contents.lines().map(str::trim) {
        if line.starts_with('#') {
            continue;
        } else if line.starts_with('[') {
            let header = line.trim_start_matches('[').split(']').next();
            table = normalize_key(header.unwrap_or_default());
        } else if let Some((key, value)) = line.split_once('=') {
            let key = normalize_key(key);
            let full_key = if table.is_empty() {
                key
            } else {
                format!("{table}.{key}")
            };
            if full_key == "build.rustc-workspace-wrapper" && !is_empty_string(value.trim()) {
                return true;
            }
        }
    }
    false
}

/// `build . x` -> `build.x`.
fn normalize_key(key: &str) -> String {
    key.split('.').map(str::trim).collect::<Vec<_>>().join(".")
}

/// Whether a TOML value starts with an empty single-line string.
fn is_empty_string(value: &str) -> bool {
    (value.starts_with("\"\"") && !value.starts_with("\"\"\""))
        || (value.starts_with("''") && !value.starts_with("'''"))
}
