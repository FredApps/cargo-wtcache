//! Spec section 5: cache root and per-repo / per-worktree paths.
//!
//! Expected public API (`cargo_wtcache::layout`):
//!
//! ```ignore
//! #[derive(Debug, Clone, Copy, PartialEq, Eq)]
//! pub enum Os { Linux, MacOs, Windows }
//! impl Os { pub fn current() -> Os; }
//!
//! // None when no cache folder can be determined (e.g. HOME / LOCALAPPDATA unset).
//! pub fn cache_root(os: Os, env: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf>;
//!
//! pub fn worktree_paths(root: &Path, repo_key: &str, worktree_id: &str, os: Os) -> WorktreePaths;
//!
//! #[derive(Debug, Clone, PartialEq, Eq)]
//! pub struct WorktreePaths {
//!     pub build_dir: PathBuf,      // <root>/<repo-key>/build
//!     pub path_file: PathBuf,      // <root>/<repo-key>/wt/<id>/path
//!     pub rustc_wrapper: PathBuf,  // <root>/<repo-key>/wt/<id>/g0/rustc[.exe]
//!     pub clippy_wrapper: PathBuf, // <root>/<repo-key>/wt/<id>/g0/clippy-driver[.exe]
//!     pub isolated_dir: PathBuf,   // <root>/<repo-key>/wt/<id>/isolated
//! }
//! ```
//!
//! The OS is a parameter so the macOS and Windows rules are tested on every host.

mod common;

use cargo_wtcache::key::{standalone_key, worktree_id};
use cargo_wtcache::layout::{Os, WorktreePaths, cache_root, worktree_paths};
use common::env;
use std::path::{Path, PathBuf};

// ---- cache root -------------------------------------------------------------

#[test]
fn cargo_wtcache_dir_is_used_as_is() {
    let vars = [
        ("CARGO_WTCACHE_DIR", "/big/disk/wtcache"),
        ("HOME", "/home/u"),
        ("XDG_CACHE_HOME", "/xdg"),
    ];
    for os in [Os::Linux, Os::MacOs, Os::Windows] {
        assert_eq!(
            cache_root(os, env(&vars)),
            Some(PathBuf::from("/big/disk/wtcache")),
            "{os:?}"
        );
    }
}

#[test]
fn relative_cargo_wtcache_dir_is_used_as_is() {
    let vars = [("CARGO_WTCACHE_DIR", "rel/cache"), ("HOME", "/home/u")];
    assert_eq!(
        cache_root(Os::Linux, env(&vars)),
        Some(PathBuf::from("rel/cache"))
    );
}

#[test]
fn empty_cargo_wtcache_dir_means_unset() {
    let vars = [("CARGO_WTCACHE_DIR", ""), ("HOME", "/home/u")];
    assert_eq!(
        cache_root(Os::Linux, env(&vars)),
        Some(PathBuf::from("/home/u/.cache/cargo-wtcache"))
    );
}

#[cfg(unix)] // "/xdg/cache" is not absolute on a Windows host
#[test]
fn linux_uses_absolute_xdg_cache_home() {
    let vars = [("XDG_CACHE_HOME", "/xdg/cache"), ("HOME", "/home/u")];
    assert_eq!(
        cache_root(Os::Linux, env(&vars)),
        Some(PathBuf::from("/xdg/cache/cargo-wtcache"))
    );
}

#[cfg(unix)] // "/xdg/cache" is not absolute on a Windows host
#[test]
fn linux_xdg_cache_home_does_not_need_home() {
    let vars = [("XDG_CACHE_HOME", "/xdg/cache")];
    assert_eq!(
        cache_root(Os::Linux, env(&vars)),
        Some(PathBuf::from("/xdg/cache/cargo-wtcache"))
    );
}

#[test]
fn linux_ignores_relative_xdg_cache_home() {
    for xdg in ["rel/cache", "~/.cache", ".cache"] {
        let vars = [("XDG_CACHE_HOME", xdg), ("HOME", "/home/u")];
        assert_eq!(
            cache_root(Os::Linux, env(&vars)),
            Some(PathBuf::from("/home/u/.cache/cargo-wtcache")),
            "XDG_CACHE_HOME={xdg}"
        );
    }
}

#[test]
fn linux_ignores_empty_xdg_cache_home() {
    let vars = [("XDG_CACHE_HOME", ""), ("HOME", "/home/u")];
    assert_eq!(
        cache_root(Os::Linux, env(&vars)),
        Some(PathBuf::from("/home/u/.cache/cargo-wtcache"))
    );
}

#[test]
fn linux_falls_back_to_home_cache() {
    let vars = [("HOME", "/home/u")];
    assert_eq!(
        cache_root(Os::Linux, env(&vars)),
        Some(PathBuf::from("/home/u/.cache/cargo-wtcache"))
    );
}

#[test]
fn linux_without_home_or_xdg_has_no_root() {
    assert_eq!(cache_root(Os::Linux, env(&[])), None);
}

#[test]
fn macos_uses_library_caches() {
    let vars = [("HOME", "/Users/u")];
    assert_eq!(
        cache_root(Os::MacOs, env(&vars)),
        Some(PathBuf::from("/Users/u/Library/Caches/cargo-wtcache"))
    );
}

#[test]
fn macos_ignores_xdg_cache_home() {
    let vars = [("XDG_CACHE_HOME", "/xdg/cache"), ("HOME", "/Users/u")];
    assert_eq!(
        cache_root(Os::MacOs, env(&vars)),
        Some(PathBuf::from("/Users/u/Library/Caches/cargo-wtcache"))
    );
}

#[test]
fn windows_uses_localappdata() {
    let vars = [
        ("LOCALAPPDATA", r"C:\Users\u\AppData\Local"),
        ("HOME", "/home/u"),
    ];
    assert_eq!(
        cache_root(Os::Windows, env(&vars)),
        Some(Path::new(r"C:\Users\u\AppData\Local").join("cargo-wtcache"))
    );
}

#[test]
fn windows_without_localappdata_has_no_root() {
    assert_eq!(cache_root(Os::Windows, env(&[])), None);
    assert_eq!(cache_root(Os::Windows, env(&[("LOCALAPPDATA", "")])), None);
}

#[cfg(target_os = "linux")]
#[test]
fn current_os_is_linux() {
    assert_eq!(Os::current(), Os::Linux);
}

#[cfg(target_os = "macos")]
#[test]
fn current_os_is_macos() {
    assert_eq!(Os::current(), Os::MacOs);
}

#[cfg(windows)]
#[test]
fn current_os_is_windows() {
    assert_eq!(Os::current(), Os::Windows);
}

// ---- per-repo / per-worktree paths ------------------------------------------

const KEY: &str = "my-repo-15e871f4b121395a";
const ID: &str = "22a24b24dada38af";

#[test]
fn worktree_paths_on_unix() {
    let expected = WorktreePaths {
        build_dir: PathBuf::from("/c/my-repo-15e871f4b121395a/build"),
        path_file: PathBuf::from("/c/my-repo-15e871f4b121395a/wt/22a24b24dada38af/path"),
        rustc_wrapper: PathBuf::from("/c/my-repo-15e871f4b121395a/wt/22a24b24dada38af/g0/rustc"),
        clippy_wrapper: PathBuf::from(
            "/c/my-repo-15e871f4b121395a/wt/22a24b24dada38af/g0/clippy-driver",
        ),
        isolated_dir: PathBuf::from("/c/my-repo-15e871f4b121395a/wt/22a24b24dada38af/isolated"),
    };
    assert_eq!(
        worktree_paths(Path::new("/c"), KEY, ID, Os::Linux),
        expected
    );
    assert_eq!(
        worktree_paths(Path::new("/c"), KEY, ID, Os::MacOs),
        expected
    );
}

#[test]
fn windows_wrappers_have_exe_suffix() {
    let p = worktree_paths(Path::new("/c"), KEY, ID, Os::Windows);
    assert_eq!(
        p.rustc_wrapper,
        PathBuf::from("/c/my-repo-15e871f4b121395a/wt/22a24b24dada38af/g0/rustc.exe")
    );
    assert_eq!(
        p.clippy_wrapper,
        PathBuf::from("/c/my-repo-15e871f4b121395a/wt/22a24b24dada38af/g0/clippy-driver.exe")
    );
    assert_eq!(
        p.build_dir,
        PathBuf::from("/c/my-repo-15e871f4b121395a/build")
    );
    assert_eq!(
        p.path_file,
        PathBuf::from("/c/my-repo-15e871f4b121395a/wt/22a24b24dada38af/path")
    );
    assert_eq!(
        p.isolated_dir,
        PathBuf::from("/c/my-repo-15e871f4b121395a/wt/22a24b24dada38af/isolated")
    );
}

#[test]
fn worktrees_of_one_repo_share_the_build_dir_only() {
    let a = worktree_paths(Path::new("/c"), KEY, "1111111111111111", Os::Linux);
    let b = worktree_paths(Path::new("/c"), KEY, "2222222222222222", Os::Linux);
    assert_eq!(a.build_dir, b.build_dir);
    assert_ne!(a.rustc_wrapper, b.rustc_wrapper);
    assert_ne!(a.clippy_wrapper, b.clippy_wrapper);
    assert_ne!(a.isolated_dir, b.isolated_dir);
    assert_ne!(a.path_file, b.path_file);
}

#[test]
fn dir_outside_git_gets_its_own_folder_keyed_by_its_hash() {
    // hash of "/tmp/standalone-crate" = 5468fe5b5eac0659 (see tests/keys.rs)
    let dir = Path::new("/tmp/standalone-crate");
    let p = worktree_paths(
        Path::new("/c"),
        &standalone_key(dir),
        &worktree_id(dir),
        Os::Linux,
    );
    assert_eq!(p.build_dir, PathBuf::from("/c/5468fe5b5eac0659/build"));
    assert_eq!(
        p.rustc_wrapper,
        PathBuf::from("/c/5468fe5b5eac0659/wt/5468fe5b5eac0659/g0/rustc")
    );
}
