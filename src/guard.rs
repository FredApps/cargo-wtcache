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
/// A line-based reading of the TOML: enough for `[build]` tables, dotted and
/// quoted keys, and inline tables written on one line.
pub fn config_sets_wrapper(contents: &str) -> bool {
    // Cargo accepts a leading UTF-8 BOM, which `str::trim` does not remove.
    let contents = contents.strip_prefix('\u{feff}').unwrap_or(contents);
    let mut table = Vec::new();
    for line in contents.lines().map(str::trim) {
        if line.starts_with('#') {
            continue;
        } else if let Some(header) = line.strip_prefix('[') {
            // `[[array]]` headers too; whatever follows the key is ignored.
            let header = header.trim_start_matches('[');
            table = parse_key(header).map(|(key, _)| key).unwrap_or_default();
        } else if let Some((key, value)) = parse_key_value(line)
            && sets_wrapper(&[table.as_slice(), &key].concat(), value)
        {
            return true;
        }
    }
    false
}

const WRAPPER_KEY: [&str; 2] = ["build", "rustc-workspace-wrapper"];

/// Whether giving the full `key` the TOML `value` sets the wrapper, directly
/// or through (nested) inline tables.
fn sets_wrapper(key: &[String], value: &str) -> bool {
    if key == WRAPPER_KEY {
        return !is_empty_string(value);
    }
    let leads_to_wrapper =
        key.len() < WRAPPER_KEY.len() && key.iter().zip(WRAPPER_KEY).all(|(a, b)| a == b);
    match value.strip_prefix('{') {
        Some(body) if leads_to_wrapper => inline_table_entries(body)
            .into_iter()
            .any(|(sub_key, value)| sets_wrapper(&[key, &sub_key].concat(), value)),
        _ => false,
    }
}

/// The `key = value` entries of an inline table, `body` starting after its `{`.
fn inline_table_entries(mut body: &str) -> Vec<(Vec<String>, &str)> {
    let mut entries = Vec::new();
    while let Some((key, value)) = parse_key_value(body) {
        let end = value_end(value);
        entries.push((key, &value[..end]));
        match value[end..].strip_prefix(',') {
            Some(rest) => body = rest,
            None => break,
        }
    }
    entries
}

/// Length of the TOML value at the start of `value`: up to the `,` or `}`
/// that ends it, skipping over strings, arrays and inline tables.
fn value_end(value: &str) -> usize {
    let mut depth = 0usize;
    let mut quote = None;
    let mut escaped = false;
    for (i, c) in value.char_indices() {
        match quote {
            Some(_) if escaped => escaped = false,
            Some('"') if c == '\\' => escaped = true,
            Some(q) if c == q => quote = None,
            Some(_) => {}
            None => match c {
                ',' | '}' if depth == 0 => return i,
                '"' | '\'' => quote = Some(c),
                '[' | '{' => depth += 1,
                ']' | '}' => depth = depth.saturating_sub(1),
                _ => {}
            },
        }
    }
    value.len()
}

/// `key = value` -> the key's parts and the value (with any text after it).
fn parse_key_value(line: &str) -> Option<(Vec<String>, &str)> {
    let (key, rest) = parse_key(line)?;
    Some((key, rest.strip_prefix('=')?.trim_start()))
}

/// The unquoted parts of the dotted TOML key at the start of `s`, and the rest
/// of `s`.
fn parse_key(s: &str) -> Option<(Vec<String>, &str)> {
    let mut parts = Vec::new();
    let mut rest = s;
    loop {
        let (part, after) = parse_key_part(rest.trim_start())?;
        parts.push(part);
        rest = after.trim_start();
        match rest.strip_prefix('.') {
            Some(after_dot) => rest = after_dot,
            None => return Some((parts, rest)),
        }
    }
}

/// The bare, `"basic"` or `'literal'` key part at the start of `s`, and the
/// rest of `s`.
fn parse_key_part(s: &str) -> Option<(String, &str)> {
    if let Some(quoted) = s.strip_prefix('"') {
        parse_basic_string(quoted)
    } else if let Some(quoted) = s.strip_prefix('\'') {
        let (part, rest) = quoted.split_once('\'')?;
        Some((part.to_owned(), rest))
    } else {
        let is_bare = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
        let end = s.find(|c| !is_bare(c)).unwrap_or(s.len());
        (end > 0).then(|| (s[..end].to_owned(), &s[end..]))
    }
}

/// The contents of a basic string, `s` starting after its opening `"`, and the
/// rest of `s`. An escape keeps just the escaped character: exact for `\"` and
/// `\\`, the only escapes that matter for the keys looked for here.
fn parse_basic_string(s: &str) -> Option<(String, &str)> {
    let mut contents = String::new();
    let mut chars = s.char_indices();
    while let Some((i, c)) = chars.next() {
        match c {
            '"' => return Some((contents, &s[i + 1..])),
            '\\' => contents.push(chars.next()?.1),
            c => contents.push(c),
        }
    }
    None
}

/// Whether a TOML value starts with an empty single-line string.
fn is_empty_string(value: &str) -> bool {
    (value.starts_with("\"\"") && !value.starts_with("\"\"\""))
        || (value.starts_with("''") && !value.starts_with("'''"))
}
