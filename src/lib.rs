//! Share one Cargo build cache safely across all git worktrees of a repo.

pub mod clippy;
pub mod guard;
pub mod key;
pub mod layout;
pub mod route;
pub mod toml;
