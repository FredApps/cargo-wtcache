//! Running a program in place of this process.

use crate::{Error, Never};
use std::io;
use std::process::Command;

/// Replaces this process with `cmd`; returns only if it can't be started.
#[cfg(unix)]
pub fn exec(mut cmd: Command) -> Never {
    use std::os::unix::process::CommandExt;
    let error = cmd.exec();
    Err(cannot_run(&cmd, error))
}

/// Runs `cmd` as a child and exits with its exit code (Windows has no `exec`);
/// returns only if it can't be started.
#[cfg(windows)]
pub fn exec(mut cmd: Command) -> Never {
    let mut child = cmd.spawn().map_err(|e| cannot_run(&cmd, e))?;
    // After the spawn: children inherit the ignore flag. Ctrl-C still reaches
    // the child, which decides how to stop; this process then reports its code.
    ignore_ctrl_c();
    match child.wait() {
        Ok(status) => std::process::exit(status.code().unwrap_or(1)),
        Err(e) => Err(Error::new(format_args!(
            "cannot wait for {}: {e}",
            cmd.get_program().display()
        ))),
    }
}

#[cfg(windows)]
fn ignore_ctrl_c() {
    type HandlerRoutine = unsafe extern "system" fn(ctrl_type: u32) -> i32;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn SetConsoleCtrlHandler(handler: Option<HandlerRoutine>, add: i32) -> i32;
    }
    // SAFETY: with no handler, TRUE makes the process ignore Ctrl-C; nothing
    // else is passed. Failure only means Ctrl-C keeps its default behaviour.
    unsafe {
        SetConsoleCtrlHandler(None, 1);
    }
}

fn cannot_run(cmd: &Command, error: io::Error) -> Error {
    Error::new(format_args!(
        "cannot run {}: {error}",
        cmd.get_program().display()
    ))
}
