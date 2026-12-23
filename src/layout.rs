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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorktreePaths {
    pub build_dir: PathBuf,
    pub path_file: PathBuf,
    pub rustc_wrapper: PathBuf,
    pub clippy_wrapper: PathBuf,
    pub isolated_dir: PathBuf,
}

pub fn worktree_paths(root: &Path, repo_key: &str, worktree_id: &str, os: Os) -> WorktreePaths {
    let repo = root.join(repo_key);
    let worktree = repo.join("wt").join(worktree_id);
    // Generation 0; `clean` bumps generations in a later step.
    let generation = worktree.join("g0");
    let exe = if os == Os::Windows { ".exe" } else { "" };
    WorktreePaths {
        build_dir: repo.join("build"),
        path_file: worktree.join("path"),
        rustc_wrapper: generation.join(format!("rustc{exe}")),
        clippy_wrapper: generation.join(format!("clippy-driver{exe}")),
        isolated_dir: worktree.join("isolated"),
    }
}
