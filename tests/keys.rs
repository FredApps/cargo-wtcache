//! Spec section 4: FNV-1a hash, repo key, worktree id.
//!
//! Expected public API (`cargo_wtcache::key`):
//!
//! ```ignore
//! pub fn fnv1a64(bytes: &[u8]) -> u64;
//! pub fn hash_path(path: &Path) -> String;       // fnv1a64 of the lossy UTF-8 string form, 16 lowercase hex digits
//! pub fn repo_key(main_clone: &Path) -> String;  // "<main clone folder name>-<hash_path(main_clone)>"
//! pub fn worktree_id(worktree_root: &Path) -> String;  // hash_path(worktree_root)
//! pub fn standalone_key(dir: &Path) -> String;   // key of a manifest/-C dir outside any git repo: hash_path(dir)
//! ```
//!
//! Hash values: "", "a" and "foobar" are the published FNV-1a 64 test vectors
//! (http://www.isthe.com/chongo/tech/comp/fnv/). The path hashes were computed with an
//! independent Python FNV-1a 64 (offset 0xcbf29ce484222325, prime 0x100000001b3) over the
//! UTF-8 bytes of the path.

use cargo_wtcache::key::{fnv1a64, hash_path, repo_key, standalone_key, worktree_id};
use std::path::Path;

#[test]
fn fnv1a64_published_vectors() {
    assert_eq!(fnv1a64(b""), 0xcbf29ce484222325);
    assert_eq!(fnv1a64(b"a"), 0xaf63dc4c8601ec8c);
    assert_eq!(fnv1a64(b"foobar"), 0x85944171f73967e8);
}

#[test]
fn hash_path_is_16_lowercase_hex_digits() {
    assert_eq!(
        hash_path(Path::new("/home/user/projects/my-repo")),
        "15e871f4b121395a"
    );
}

#[test]
fn hash_path_keeps_leading_zeros() {
    assert_eq!(hash_path(Path::new("/srv/repo29100")), "0068186b6f1dc31c");
}

#[test]
fn hash_path_of_empty_path_is_the_offset_basis() {
    assert_eq!(hash_path(Path::new("")), "cbf29ce484222325");
}

#[test]
fn hash_path_hashes_utf8_bytes() {
    assert_eq!(
        hash_path(Path::new("/home/user/caf\u{e9}")),
        "fd6ad9a514b84ec4"
    );
}

#[test]
fn hash_path_hashes_backslashes_as_written() {
    assert_eq!(
        hash_path(Path::new(r"C:\Users\me\repo")),
        "8cbf63c559a4c19a"
    );
}

#[cfg(unix)]
#[test]
fn hash_path_converts_non_utf8_lossily() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    // b"\xff" becomes U+FFFD (bytes EF BF BD) before hashing.
    let path = Path::new(OsStr::from_bytes(b"/tmp/bad-\xff"));
    assert_eq!(hash_path(path), "5e400785009d6ac3");
    assert_eq!(hash_path(path), hash_path(Path::new("/tmp/bad-\u{fffd}")));
}

#[test]
fn repo_key_is_folder_name_dash_hash() {
    assert_eq!(
        repo_key(Path::new("/home/user/projects/my-repo")),
        "my-repo-15e871f4b121395a"
    );
    assert_eq!(
        repo_key(Path::new("/srv/repo29100")),
        "repo29100-0068186b6f1dc31c"
    );
}

#[test]
fn repo_key_with_non_ascii_folder_name() {
    assert_eq!(
        repo_key(Path::new("/home/user/caf\u{e9}")),
        "caf\u{e9}-fd6ad9a514b84ec4"
    );
}

#[cfg(windows)]
#[test]
fn repo_key_of_windows_path() {
    assert_eq!(
        repo_key(Path::new(r"C:\Users\me\repo")),
        "repo-8cbf63c559a4c19a"
    );
}

#[test]
fn worktree_id_is_hash_of_worktree_root() {
    assert_eq!(
        worktree_id(Path::new(
            "/home/user/projects/my-repo/.worktrees/feature-x"
        )),
        "22a24b24dada38af"
    );
    assert_eq!(
        worktree_id(Path::new("/home/user/projects/my-repo")),
        "15e871f4b121395a"
    );
}

#[test]
fn standalone_key_is_hash_of_the_folder() {
    assert_eq!(
        standalone_key(Path::new("/tmp/standalone-crate")),
        "5468fe5b5eac0659"
    );
}
