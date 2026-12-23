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

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WrapperSource {
    Env(String),
    ConfigArg(String),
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
        let cargo_dir = dir.join(".cargo");
        files.push(cargo_dir.join("config.toml"));
        files.push(cargo_dir.join("config"));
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

/// A deliberate line check, not a TOML parser: it covers `[build]` tables, dotted keys, quoted
/// keys and inline tables alike. The key under an unrelated table is a false positive, accepted
/// because the refusal names where it was found and such configs are not realistic.
pub fn config_sets_wrapper(contents: &str) -> bool {
    contents.lines().any(|line| {
        let line = line.split_once('#').map_or(line, |(code, _)| code);
        line.split_once("rustc-workspace-wrapper")
            .and_then(|(_, after)| {
                let after = after.strip_prefix(['"', '\'']).unwrap_or(after);
                after.trim_start().strip_prefix('=')
            })
            .is_some_and(|value| {
                let value = value.trim();
                !(value.is_empty() || value.starts_with("\"\"") || value.starts_with("''"))
            })
    })
}
