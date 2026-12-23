//! The wrapper copies. Cargo runs a workspace wrapper as
//! `<wrapper> <path of real rustc> <rustc args...>`.

use crate::exec::exec;
use crate::{Error, Never};
use std::ffi::OsString;
use std::process::Command;

/// Names the real clippy-driver for the `clippy-driver` copy.
pub const CLIPPY_DRIVER_VAR: &str = "CARGO_WTCACHE_CLIPPY_DRIVER";

/// The `rustc` copy: runs the compiler cargo gave it.
pub fn rustc(args: &[OsString]) -> Never {
    let Some((compiler, args)) = args.split_first() else {
        return Err(Error::new(
            "this is a rustc workspace wrapper; Cargo runs it with the path of rustc first",
        ));
    };
    let mut cmd = Command::new(compiler);
    cmd.args(args);
    exec(cmd)
}

/// The `clippy-driver` copy: runs the real clippy-driver, which takes the
/// rustc path as its first arg itself.
pub fn clippy_driver(args: &[OsString]) -> Never {
    let driver = std::env::var_os(CLIPPY_DRIVER_VAR)
        .filter(|v| !v.is_empty())
        .ok_or_else(|| {
            Error::new(format_args!(
                "{CLIPPY_DRIVER_VAR} is not set; this clippy-driver wrapper is meant to be run \
                 by `cargo wtcache clippy`"
            ))
        })?;
    let mut cmd = Command::new(driver);
    cmd.args(args);
    exec(cmd)
}
