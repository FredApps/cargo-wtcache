//! `clean` and `prune` delete only what the wrapper recorded, never by guessing Cargo's build
//! dir layout, which is going to change.

use crate::layout::{
    BUILD_DIR, GENERATION_FILE, INCREMENTAL_DIR, PATH_FILE, TMP_DIR, UNITS_FILE, WORKTREES_DIR,
    is_generation_dir, worktree_dir,
};
use crate::records::{UnitRecord, parse_units};
use crate::{Error, Result, cache, key};
use std::ffi::OsStr;
use std::fs;
use std::path::{Component, Path, PathBuf};

/// Records are plain text anyone can edit, so a path must lie strictly inside the build dir.
/// `..` is refused before making the path absolute, which on Windows would resolve it.
/// Lexical on purpose: Cargo puts no links in the build dir, so a link there is the user's own
/// (e.g. a folder moved to another disk) and deleting through it is intended.
pub fn may_delete(path: &Path, build_dir: &Path) -> bool {
    if path.components().any(|c| c == Component::ParentDir) {
        return false;
    }
    match (std::path::absolute(path), std::path::absolute(build_dir)) {
        (Ok(path), Ok(build_dir)) => path != build_dir && path.starts_with(build_dir),
        _ => false,
    }
}

/// Without an extra filename, the name alone would also match other builds of the crate.
pub fn matches(record: &UnitRecord, file_name: &OsStr) -> bool {
    !record.extra_filename.is_empty()
        && file_name
            .to_string_lossy()
            .contains(&format!("{}{}", record.name, record.extra_filename))
}

/// Only a worktree folder known to be gone counts: without a readable `path` file the entry
/// may be mid-creation, and a folder that can't be checked may still exist.
pub fn is_dead(worktree_dir: &Path) -> bool {
    match fs::read_to_string(worktree_dir.join(PATH_FILE)) {
        Ok(path) if !path.is_empty() => matches!(Path::new(&path).try_exists(), Ok(false)),
        _ => false,
    }
}

/// `CARGO_WTCACHE_DIR` is used as-is, so a misconfigured root may hold the user's own folders.
pub fn is_repo_folder(dir: &Path) -> bool {
    dir.file_name()
        .and_then(OsStr::to_str)
        .is_some_and(key::is_repo_key)
        && dir.join(BUILD_DIR).is_dir()
        && dir.join(WORKTREES_DIR).is_dir()
}

pub(crate) fn clean(root: &Path, repo_key: &str, worktree_id: &str) -> Result<String> {
    let worktree = worktree_dir(root, repo_key, worktree_id);
    if !worktree.is_dir() {
        return Ok("nothing to clean: this worktree has no cached data".to_owned());
    }
    // First: if anything below fails, the next build still rebuilds the own crates.
    let generation_file = worktree.join(GENERATION_FILE);
    let generation = cache::read_generation(&generation_file)? + 1;
    cache::write_generation(&generation_file, generation)?;

    let mut freed = delete_records(&worktree, &root.join(repo_key).join(BUILD_DIR));
    let units_file = worktree.join(UNITS_FILE);
    fs::write(&units_file, "").map_err(|e| {
        Error::new(format_args!(
            "cannot truncate {}: {e}",
            units_file.display()
        ))
    })?;
    freed += remove(&worktree.join(INCREMENTAL_DIR)) + remove(&worktree.join(TMP_DIR));
    let current = format!("g{generation}");
    freed += entries(&worktree)
        .filter(|path| {
            path.file_name()
                .is_some_and(|name| is_generation_dir(name) && name != current.as_str())
        })
        .map(|old| remove(&old))
        .sum::<u64>();
    Ok(format!(
        "cleaned this worktree's own crates, incremental data and temp files: {freed} bytes freed"
    ))
}

pub(crate) fn prune(root: &Path) -> String {
    let (mut worktrees, mut repos, mut freed) = (0, 0, 0);
    for repo in entries(root).filter(|dir| is_repo_folder(dir)) {
        let all_worktrees = repo.join(WORKTREES_DIR);
        let build_dir = repo.join(BUILD_DIR);
        for worktree in entries(&all_worktrees).filter(|dir| is_dead(dir)) {
            freed += delete_records(&worktree, &build_dir);
            // `path` goes last: without it a half-deleted worktree is never retried.
            freed += entries(&worktree)
                .filter(|entry| !entry.ends_with(PATH_FILE))
                .map(|entry| remove(&entry))
                .sum::<u64>();
            if entries(&worktree).all(|entry| entry.ends_with(PATH_FILE)) {
                freed += remove(&worktree);
            }
            if !worktree.exists() {
                worktrees += 1;
            }
        }
        if entries(&all_worktrees).next().is_none() {
            freed += remove(&repo);
            repos += 1;
        }
    }
    if worktrees == 0 && repos == 0 {
        return "nothing to prune: every cached worktree still exists".to_owned();
    }
    format!("pruned {worktrees} worktree(s) and {repos} repo folder(s): {freed} bytes freed")
}

/// A missing `units` file means nothing was recorded.
fn delete_records(worktree: &Path, build_dir: &Path) -> u64 {
    let units = fs::read_to_string(worktree.join(UNITS_FILE)).unwrap_or_default();
    parse_units(&units)
        .iter()
        .map(|record| delete_record(record, build_dir))
        .sum()
}

fn delete_record(record: &UnitRecord, build_dir: &Path) -> u64 {
    let outputs = entries(&record.out_dir)
        .filter(|path| path.file_name().is_some_and(|name| matches(record, name)));
    // The build script's run folder: OUT_DIR is only its `out` subfolder.
    let run_dir = record.out_dir_env.as_deref().and_then(Path::parent);
    outputs
        .chain(run_dir.map(Path::to_path_buf))
        .filter(|path| may_delete(path, build_dir))
        .map(|path| remove(&path))
        .sum()
}

fn entries(dir: &Path) -> impl Iterator<Item = PathBuf> {
    fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
}

/// Bytes of the files actually deleted. Failures are skipped (e.g. a wrapper copy still running
/// on Windows) and retried by the next `clean` or `prune`.
fn remove(path: &Path) -> u64 {
    let Ok(metadata) = fs::symlink_metadata(path) else {
        return 0;
    };
    if metadata.is_dir() {
        let freed = entries(path).map(|entry| remove(&entry)).sum();
        let _ = fs::remove_dir(path);
        freed
    // Windows sees a directory link or junction as a link but deletes it only with `remove_dir`,
    // which removes the link, never its target.
    } else if fs::remove_file(path)
        .or_else(|_| fs::remove_dir(path))
        .is_ok()
    {
        metadata.len()
    } else {
        0
    }
}
