//! Stable keys for repos and worktrees.
//!
//! FNV-1a is used instead of std's `DefaultHasher`, whose output may change
//! between Rust versions; keys name cache folders and must stay stable.

use std::path::Path;

const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

/// 64-bit FNV-1a.
pub fn fnv1a64(bytes: &[u8]) -> u64 {
    bytes.iter().fold(FNV_OFFSET, |hash, &b| {
        (hash ^ u64::from(b)).wrapping_mul(FNV_PRIME)
    })
}

/// FNV-1a of the path's (lossy UTF-8) string form, as 16 lowercase hex digits.
pub fn hash_path(path: &Path) -> String {
    format!("{:016x}", fnv1a64(path.to_string_lossy().as_bytes()))
}

/// `<main clone folder name>-<hash of the main clone's path>`.
pub fn repo_key(main_clone: &Path) -> String {
    let hash = hash_path(main_clone);
    match main_clone.file_name() {
        Some(name) => format!("{}-{hash}", name.to_string_lossy()),
        None => hash,
    }
}

/// Id of a worktree: the hash of its root path.
pub fn worktree_id(worktree_root: &Path) -> String {
    hash_path(worktree_root)
}

/// Key of a manifest or `-C` dir outside any git repo: the hash of its path.
pub fn standalone_key(dir: &Path) -> String {
    hash_path(dir)
}
