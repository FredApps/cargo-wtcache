//! What the wrapper records about the worktree's own crates, so they can be found and deleted
//! later without guessing Cargo's build dir layout, which is going to change.

use crate::route::strip_prefix;
use std::collections::BTreeSet;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct UnitRecord {
    pub name: String,
    /// `-C extra-filename`, which tells apart builds of one crate in a shared out dir.
    pub extra_filename: String,
    pub out_dir: PathBuf,
    /// The output folder of the package's build script.
    pub out_dir_env: Option<PathBuf>,
}

/// Replaces the folder of `-C incremental=<dir>` and `-Cincremental=<dir>` with `dir`.
pub fn redirect_incremental(args: &[OsString], dir: &Path) -> Vec<OsString> {
    let mut redirected = Vec::with_capacity(args.len());
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        if arg == "-C" {
            redirected.push(arg.clone());
            redirected.extend(
                args.next()
                    .map(|value| redirect(value, "incremental=", dir)),
            );
        } else {
            redirected.push(redirect(arg, "-Cincremental=", dir));
        }
    }
    redirected
}

fn redirect(arg: &OsStr, prefix: &str, dir: &Path) -> OsString {
    if strip_prefix(arg, prefix).is_none() {
        return arg.to_owned();
    }
    let mut arg = OsString::from(prefix);
    arg.push(dir);
    arg
}

/// The `units` line for a compiler call, or `None` if it builds nothing to record. A field that
/// can't be written as a tab-separated line is an error: skipping the record would leak data.
pub fn unit_line(args: &[OsString], out_dir_env: Option<&OsStr>) -> Result<Option<String>, String> {
    let Some(name) = flag_values(args, "--crate-name", "--crate-name=").next() else {
        return Ok(None);
    };
    // Cargo's target probes name a crate but have no out dir and produce nothing.
    let Some(out_dir) = flag_values(args, "--out-dir", "--out-dir=").next() else {
        return Ok(None);
    };
    let extra_filename = flag_values(args, "-C", "-C")
        .find_map(|value| strip_prefix(value, "extra-filename="))
        .unwrap_or_default();
    let fields = [
        name,
        extra_filename,
        out_dir,
        out_dir_env.unwrap_or_default(),
    ]
    .map(OsStr::to_string_lossy);
    if let Some(field) = fields.iter().find(|field| field.contains(['\t', '\n'])) {
        return Err(format!(
            "cannot record the unit: {field:?} contains a tab or newline"
        ));
    }
    Ok(Some(format!("{}\n", fields.join("\t"))))
}

/// Values of `flag` given as two args, or as one arg starting with `attached`.
fn flag_values<'a>(
    args: &'a [OsString],
    flag: &'a str,
    attached: &'a str,
) -> impl Iterator<Item = &'a OsStr> {
    let mut args = args.iter();
    std::iter::from_fn(move || {
        loop {
            let arg = args.next()?;
            if arg == flag {
                if let Some(value) = args.next() {
                    return Some(value.as_os_str());
                }
            } else if let Some(value) = strip_prefix(arg, attached) {
                return Some(value);
            }
        }
    })
}

/// Each record once, as the wrapper appends one line per compile.
pub fn parse_units(contents: &str) -> Vec<UnitRecord> {
    let records: BTreeSet<UnitRecord> = contents
        .split_terminator('\n')
        .filter_map(parse_unit)
        .collect();
    records.into_iter().collect()
}

fn parse_unit(line: &str) -> Option<UnitRecord> {
    let fields: Vec<&str> = line.split('\t').collect();
    let [name, extra_filename, out_dir, out_dir_env] = fields[..] else {
        return None;
    };
    Some(UnitRecord {
        name: name.to_owned(),
        extra_filename: extra_filename.to_owned(),
        out_dir: PathBuf::from(out_dir),
        out_dir_env: (!out_dir_env.is_empty()).then(|| PathBuf::from(out_dir_env)),
    })
}

/// An empty file is generation 0.
pub fn parse_generation(contents: &str) -> Option<u32> {
    let contents = contents.trim();
    if contents.is_empty() {
        return Some(0);
    }
    // `str::parse` also takes a leading `+`.
    if !contents.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    contents.parse().ok()
}
