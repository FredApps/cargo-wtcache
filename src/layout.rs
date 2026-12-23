use std::ffi::OsString;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Os {
    Linux,
    MacOs,
    Windows,
}

impl Os {
    /// Other Unixes follow the Linux rules.
    pub fn current() -> Os {
        if cfg!(target_os = "macos") {
            Os::MacOs
        } else if cfg!(windows) {
            Os::Windows
        } else {
            Os::Linux
        }
    }
}

pub fn cache_root(os: Os, env: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    let var = |name: &str| env(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    if let Some(dir) = var("CARGO_WTCACHE_DIR") {
        return Some(dir);
    }
    let os_cache = match os {
        Os::Linux => var("XDG_CACHE_HOME")
            .filter(|dir| dir.is_absolute())
            .or_else(|| var("HOME").map(|home| home.join(".cache"))),
        Os::MacOs => var("HOME").map(|home| home.join("Library/Caches")),
        Os::Windows => var("LOCALAPPDATA"),
    };
    os_cache.map(|dir| dir.join("cargo-wtcache"))
}

const INCREMENTAL_DIR: &str = "incremental";
const UNITS_FILE: &str = "units";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorktreePaths {
    pub build_dir: PathBuf,
    pub path_file: PathBuf,
    pub generation_file: PathBuf,
    pub rustc_wrapper: PathBuf,
    pub clippy_wrapper: PathBuf,
    pub incremental_dir: PathBuf,
    pub units_file: PathBuf,
    pub isolated_dir: PathBuf,
}

pub fn worktree_paths(
    root: &Path,
    repo_key: &str,
    worktree_id: &str,
    generation: u32,
    os: Os,
) -> WorktreePaths {
    let worktree = worktree_dir(root, repo_key, worktree_id);
    // A new generation means new wrapper paths, which Cargo mixes into the own crates'
    // build identity: they rebuild while dependencies stay fresh.
    let wrappers = worktree.join(format!("g{generation}"));
    let exe = if os == Os::Windows { ".exe" } else { "" };
    WorktreePaths {
        build_dir: root.join(repo_key).join("build"),
        path_file: worktree.join("path"),
        generation_file: generation_file(root, repo_key, worktree_id),
        rustc_wrapper: wrappers.join(format!("rustc{exe}")),
        clippy_wrapper: wrappers.join(format!("clippy-driver{exe}")),
        incremental_dir: worktree.join(INCREMENTAL_DIR),
        units_file: worktree.join(UNITS_FILE),
        isolated_dir: worktree.join("isolated"),
    }
}

/// Known before the generation, which it holds.
pub(crate) fn generation_file(root: &Path, repo_key: &str, worktree_id: &str) -> PathBuf {
    worktree_dir(root, repo_key, worktree_id).join("generation")
}

fn worktree_dir(root: &Path, repo_key: &str, worktree_id: &str) -> PathBuf {
    root.join(repo_key).join("wt").join(worktree_id)
}

pub(crate) struct WrapperOutputs {
    pub incremental_dir: PathBuf,
    pub units_file: PathBuf,
}

/// Found from the path of a wrapper copy, `wt/<id>/g<N>/<name>`. Any other copy is not ours
/// to manage, and writing next to it would litter an arbitrary folder, so it gets `None`.
pub(crate) fn wrapper_outputs(wrapper: &Path) -> Option<WrapperOutputs> {
    let generation = wrapper.parent()?;
    let digits = generation.file_name()?.to_str()?.strip_prefix('g')?;
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let worktree = generation.parent()?;
    Some(WrapperOutputs {
        incremental_dir: worktree.join(INCREMENTAL_DIR),
        units_file: worktree.join(UNITS_FILE),
    })
}
