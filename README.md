# cargo-wtcache

Share one Cargo build cache safely across all git worktrees of a repo.

> **Status:** under development, not released yet.

## Why

With several git worktrees of one Rust repo, each worktree's own `target/` rebuilds every dependency. One shared build dir is unsafe: Cargo tracks the repo's own crates by relative path and file time, so a worktree can silently reuse another worktree's stale build. sccache can't cache build scripts or proc-macros, so it doesn't close the gap.

`cargo wtcache` keeps one build cache per repo. Dependencies build once and are shared by every worktree; the repo's own crates get a separate build per worktree, so builds are never stale. Final outputs stay in each worktree's normal `./target`, and your own target-dir settings are kept.

## Usage

```sh
cargo install cargo-wtcache
cargo wtcache build        # any cargo command and arguments
cargo wtcache clean        # rebuild this worktree's crates and delete their data
cargo wtcache prune        # delete data of worktrees that no longer exist
```

- **Shared cache:** `build`, `check`, `test`, `run`, `bench`, `doc`, `clippy`.
- **Own folder per worktree:** anything else (`nextest`, `fix`, `miri`, `clippy --fix`, other subcommands). Slower, never stale.
- Outside git it passes straight through to plain cargo. Works in any checkout, the main clone included.
- Cache location: `CARGO_WTCACHE_DIR`, otherwise the OS cache folder.

## Known limits

- Needs Cargo 1.91 or newer (`build.build-dir`).
- **One lock per profile:** while one worktree compiles, the others wait. A dependency rebuild after a `Cargo.lock` change blocks every worktree for its whole duration. Tests release the lock while they run.
- Path dependencies inside a worktree but excluded from the workspace are shared and can go stale.
- It relies on how Cargo hashes the workspace wrapper path, which isn't documented. A weekly nightly CI run watches for changes.
- Keep the cache and the worktrees on the same filesystem: Cargo hardlinks outputs into `./target` and copies them otherwise.
- Refuses to run if you already set a workspace wrapper (`RUSTC_WORKSPACE_WRAPPER` or `build.rustc-workspace-wrapper`).
- Shared dependency builds are never deleted automatically: every toolchain update or `Cargo.lock` change adds a new set. Deleting `<cache>/<repo>/build` (or the whole cache folder) is always safe and costs one dependency rebuild.
- When a rustc command line is too long, Cargo passes the arguments in an `@file`. Crates built that way aren't recorded, so `clean` and `prune` can't delete their data (deleting the cache folder still works). Builds stay correct.

## Compared with other tools

- **[cargo-berth](https://crates.io/crates/cargo-berth):** keeps a pool of build-dir slots seeded copy-on-write. Active worktrees don't share dependency builds; cargo-wtcache shares them while keeping each worktree's own crates separate.
- **[cargo-worktree](https://crates.io/crates/cargo-worktree):** isolates `target/` per worktree, the opposite trade-off.
- **sccache:** caches compiler calls, but not build scripts or proc-macros, and crates depending on outputs that differ per worktree miss.
- **Cargo's planned shared cache:** experimental, and its first version leaves out build scripts and proc-macros.

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or [MIT license](LICENSE-MIT) at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in this work by you, as defined in the Apache-2.0 license, shall be dual licensed as above, without any additional terms or conditions.
