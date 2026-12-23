//! Finding the git worktree a dir belongs to, by running `git`.

use crate::{Error, Result};
use std::path::{Path, PathBuf};
use std::process::Command;

pub struct Worktree {
    /// The worktree's top-level dir.
    pub root: PathBuf,
    /// The repo's main clone: shared by all its worktrees.
    pub main_clone: PathBuf,
}

/// The worktree containing `dir`, or `None` when `dir` is not in a git repo.
pub fn worktree_of(dir: &Path) -> Result<Option<Worktree>> {
    let output = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["rev-parse", "--path-format=absolute"])
        .args(["--show-toplevel", "--git-common-dir"])
        // English messages, to recognize "not a git repository".
        .env("LC_ALL", "C")
        .output()
        .map_err(|e| Error::new(format_args!("cannot run git: {e}")))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        if stderr.contains("not a git repository") {
            return Ok(None);
        }
        return Err(Error::new(format_args!(
            "git failed to find the repo of {}: {}",
            dir.display(),
            stderr.trim()
        )));
    }
    // The paths only name cache entries, so a lossy reading is enough.
    let stdout = String::from_utf8_lossy(&output.stdout);
    let mut lines = stdout.lines();
    match (lines.next(), lines.next()) {
        (Some(root), Some(common_dir)) => Ok(Some(Worktree {
            root: PathBuf::from(root),
            main_clone: main_clone(Path::new(common_dir)),
        })),
        _ => Err(Error::new(format_args!(
            "unexpected output from git rev-parse: {stdout}"
        ))),
    }
}

/// The parent of a `.git` common dir; a bare repo's common dir itself.
fn main_clone(common_dir: &Path) -> PathBuf {
    match common_dir.parent() {
        Some(parent) if common_dir.file_name().is_some_and(|name| name == ".git") => {
            parent.to_path_buf()
        }
        _ => common_dir.to_path_buf(),
    }
}
