//! Preparing a worktree's cache entry.

use crate::layout::WorktreePaths;
use crate::{Error, Result};
use std::fs;
use std::io;
use std::path::Path;

/// Creates the entry's dirs, records the worktree root, and installs the
/// wrapper copies of the running executable.
pub fn prepare(paths: &WorktreePaths, worktree_root: &Path) -> Result<()> {
    create_dir(&paths.build_dir)?;
    create_dir(&paths.isolated_dir)?;
    record_worktree_root(&paths.path_file, worktree_root)?;
    install_wrappers(&[&paths.rustc_wrapper, &paths.clippy_wrapper])
}

fn record_worktree_root(path_file: &Path, worktree_root: &Path) -> Result<()> {
    let root = worktree_root.to_string_lossy();
    if fs::read_to_string(path_file).is_ok_and(|recorded| recorded == root) {
        return Ok(());
    }
    replace_file(path_file, root.as_bytes(), |temp| {
        fs::write(temp, root.as_bytes())
    })
    .map_err(|e| cannot_write(path_file, e))
}

/// Copies the running executable to each of `wrappers` that differs from it.
fn install_wrappers(wrappers: &[&Path]) -> Result<()> {
    let exe = std::env::current_exe()
        .map_err(|e| Error::new(format_args!("cannot find the running executable: {e}")))?;
    let exe_bytes = fs::read(&exe)
        .map_err(|e| Error::new(format_args!("cannot read {}: {e}", exe.display())))?;
    for wrapper in wrappers {
        if let Some(dir) = wrapper.parent() {
            create_dir(dir)?;
        }
        // By content only: file times say nothing about which version a copy is.
        if fs::read(wrapper).is_ok_and(|bytes| bytes == exe_bytes) {
            continue;
        }
        replace_file(wrapper, &exe_bytes, |temp| fs::copy(&exe, temp).map(drop))
            .map_err(|e| cannot_write(wrapper, e))?;
    }
    Ok(())
}

/// Writes `dest` by filling a temp file next to it and renaming that over
/// `dest`, so neither a concurrent launcher nor a running copy ever sees a
/// half-written file. `expected` is what `fill` writes: if the rename fails
/// but `dest` already holds it (a racing launcher won, and on Windows a
/// running copy cannot be replaced), that counts as success.
fn replace_file(
    dest: &Path,
    expected: &[u8],
    fill: impl FnOnce(&Path) -> io::Result<()>,
) -> io::Result<()> {
    let mut temp_name = dest.file_name().unwrap_or_default().to_owned();
    temp_name.push(format!(".{}.tmp", std::process::id()));
    let temp = dest.with_file_name(temp_name);
    fill(&temp)
        .and_then(|()| fs::rename(&temp, dest))
        .or_else(|e| {
            let _ = fs::remove_file(&temp);
            if fs::read(dest).is_ok_and(|bytes| bytes == expected) {
                Ok(())
            } else {
                Err(e)
            }
        })
}

fn create_dir(dir: &Path) -> Result<()> {
    fs::create_dir_all(dir)
        .map_err(|e| Error::new(format_args!("cannot create {}: {e}", dir.display())))
}

fn cannot_write(path: &Path, error: io::Error) -> Error {
    Error::new(format_args!("cannot write {}: {error}", path.display()))
}
