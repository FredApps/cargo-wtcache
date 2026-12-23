//! Cargo runs a workspace wrapper as `<wrapper> <path of real rustc> <rustc args...>`.

use crate::exec::exec;
use crate::layout::wrapper_outputs;
use crate::{Error, Never, Result, records};
use std::env;
use std::ffi::OsString;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::process::Command;

pub const CLIPPY_DRIVER_VAR: &str = "CARGO_WTCACHE_CLIPPY_DRIVER";

pub fn rustc(args: &[OsString]) -> Never {
    let (rustc, rustc_args) = split_rustc(args)?;
    let mut cmd = Command::new(rustc);
    cmd.args(prepare(rustc_args)?);
    exec(cmd)
}

/// The real clippy-driver takes the rustc path as its first arg itself.
pub fn clippy_driver(args: &[OsString]) -> Never {
    let driver = env::var_os(CLIPPY_DRIVER_VAR)
        .filter(|v| !v.is_empty())
        .ok_or_else(|| {
            Error::new(format_args!(
                "{CLIPPY_DRIVER_VAR} is not set; this clippy-driver wrapper is meant to be run \
                 by `cargo wtcache clippy`"
            ))
        })?;
    let (rustc, rustc_args) = split_rustc(args)?;
    let mut cmd = Command::new(driver);
    cmd.arg(rustc).args(prepare(rustc_args)?);
    exec(cmd)
}

fn split_rustc(args: &[OsString]) -> Result<(&OsString, &[OsString])> {
    args.split_first().ok_or_else(|| {
        Error::new("this is a rustc workspace wrapper; Cargo runs it with the path of rustc first")
    })
}

/// Done before the compiler runs, so an interrupted compile is still recorded.
fn prepare(rustc_args: &[OsString]) -> Result<Vec<OsString>> {
    let exe = env::current_exe()
        .map_err(|e| Error::new(format_args!("cannot find the running executable: {e}")))?;
    let Some(outputs) = wrapper_outputs(&exe) else {
        return Ok(rustc_args.to_vec());
    };
    let args = records::redirect_incremental(rustc_args, &outputs.incremental_dir);
    if args != rustc_args {
        fs::create_dir_all(&outputs.incremental_dir).map_err(|e| {
            Error::new(format_args!(
                "cannot create {}: {e}",
                outputs.incremental_dir.display()
            ))
        })?;
    }
    let out_dir_env = env::var_os("OUT_DIR");
    if let Some(line) =
        records::unit_line(rustc_args, out_dir_env.as_deref()).map_err(Error::new)?
    {
        append(&outputs.units_file, &line)?;
    }
    Ok(args)
}

/// Append mode and a single write, so lines of parallel compiles don't interleave. A missing
/// record would make later cleanup leak, so failing is an error.
fn append(file: &Path, line: &str) -> Result<()> {
    OpenOptions::new()
        .create(true)
        .append(true)
        .open(file)
        .and_then(|mut f| f.write_all(line.as_bytes()))
        .map_err(|e| {
            Error::new(format_args!(
                "cannot record the unit in {}: {e}",
                file.display()
            ))
        })
}
