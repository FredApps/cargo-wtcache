mod harness;

use harness::*;

const VERSION_LINE: &str = concat!("cargo-wtcache ", env!("CARGO_PKG_VERSION"));

const HELP: &str = concat!(
    "cargo-wtcache ",
    env!("CARGO_PKG_VERSION"),
    "
Share one Cargo build cache safely across all git worktrees of a repo.

Usage:
  cargo wtcache <cargo command> [args]   run cargo with the shared cache
  cargo wtcache clean                    delete this worktree's own build outputs from the cache
  cargo wtcache prune                    delete the cached data of worktrees that no longer exist

Cache location: $CARGO_WTCACHE_DIR, otherwise the OS cache folder.
"
);

#[test]
fn version_flags_print_the_tools_own_version() {
    let sb = Sandbox::new("own-version");
    for flag in ["--version", "-V"] {
        let out = sb.tool(&sb.root, [flag]).success();
        assert_eq!(out.stdout.trim_end(), VERSION_LINE, "{out}");
    }
    assert!(!sb.cache.exists(), "the cache must not be touched");
}

#[test]
fn help_flags_print_the_tools_own_help() {
    let sb = Sandbox::new("own-help");
    for flag in ["--help", "-h"] {
        let out = sb.tool(&sb.root, [flag]).success();
        assert_eq!(out.stdout.trim_end(), HELP.trim_end(), "{out}");
    }
    assert!(!sb.cache.exists(), "the cache must not be touched");
}
