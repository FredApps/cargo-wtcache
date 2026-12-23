//! Cargo runs a workspace wrapper as `<wrapper> <path of real rustc> <rustc args...>`.

use crate::cache::create_dir;
use crate::exec::exec;
use crate::layout::wrapper_outputs;
use crate::{Error, Never, Result, records};
use std::env;
use std::ffi::OsString;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::Path;
use std::process::Command;

pub const CLIPPY_DRIVER_VAR: &str = "CARGO_WTCACHE_CLIPPY_DRIVER";
const TARGET_TMPDIR_VAR: &str = "CARGO_TARGET_TMPDIR";

pub fn rustc(args: &[OsString]) -> Never {
    let (rustc, rustc_args) = split_rustc(args)?;
    let mut cmd = Command::new(rustc);
    // Windows looks a bare program name up in the running executable's directory before PATH,
    // so Cargo's `rustc` would find this wrapper copy itself. Std searches the child's PATH
    // first when it is set explicitly.
    #[cfg(windows)]
    if let Some(path) = env::var_os("PATH") {
        cmd.env("PATH", path);
    }
    prepare(&mut cmd, rustc_args)?;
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
    cmd.arg(rustc);
    prepare(&mut cmd, rustc_args)?;
    exec(cmd)
}

fn split_rustc(args: &[OsString]) -> Result<(&OsString, &[OsString])> {
    args.split_first().ok_or_else(|| {
        Error::new("this is a rustc workspace wrapper; Cargo runs it with the path of rustc first")
    })
}

/// Done before the compiler runs, so an interrupted compile is still recorded.
fn prepare(cmd: &mut Command, rustc_args: &[OsString]) -> Result<()> {
    let exe = env::current_exe()
        .map_err(|e| Error::new(format_args!("cannot find the running executable: {e}")))?;
    let Some(outputs) = wrapper_outputs(&exe) else {
        cmd.args(rustc_args);
        return Ok(());
    };
    let args = records::redirect_incremental(rustc_args, &outputs.incremental_dir);
    if args != rustc_args {
        create_dir(&outputs.incremental_dir)?;
    }
    // Cargo points every worktree at the shared build dir's `tmp`, where their tests would
    // clobber each other's scratch files.
    if env::var_os(TARGET_TMPDIR_VAR).is_some() {
        create_dir(&outputs.tmp_dir)?;
        cmd.env(TARGET_TMPDIR_VAR, &outputs.tmp_dir);
    }
    let out_dir_env = env::var_os("OUT_DIR");
    if let Some(line) =
        records::unit_line(rustc_args, out_dir_env.as_deref()).map_err(Error::new)?
    {
        append(&outputs.units_file, &line)?;
    }
    cmd.args(args);
    Ok(())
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
