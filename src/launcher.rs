//! `cargo wtcache <cargo args>`: runs cargo with the worktree's cache settings.

use crate::exec::exec;
use crate::layout::{self, Os, WorktreePaths};
use crate::route::{Class, Route, route};
use crate::wrapper::CLIPPY_DRIVER_VAR;
use crate::{Error, Never, Result, cache, clippy, git, guard, key, toml};
use std::env;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

pub fn launch(args: &[OsString]) -> Never {
    let route = route(args);
    if route.class == Class::PassThrough {
        return exec(plain_cargo(&route));
    }
    let current_dir = env::current_dir()
        .map_err(|e| Error::new(format_args!("cannot read the current dir: {e}")))?;
    let start_dir = start_dir(&route, &current_dir);
    let (repo_key, worktree_root) = match git::worktree_of(&start_dir)? {
        Some(worktree) => (key::repo_key(&worktree.main_clone), worktree.root),
        // Explicitly named, so built through the cache, under its own key.
        None if route.manifest_path.is_some() || route.dir.is_some() => {
            (key::standalone_key(&start_dir), start_dir.clone())
        }
        None => return exec(plain_cargo(&route)),
    };
    if route.class != Class::Isolated {
        refuse_existing_wrapper(&route, &start_dir)?;
    }

    let os = Os::current();
    let root = layout::cache_root(os, |name| env::var_os(name)).ok_or_else(|| {
        Error::new("cannot find a cache folder for this OS; set CARGO_WTCACHE_DIR")
    })?;
    let root = current_dir.join(root);
    let worktree_id = key::worktree_id(&worktree_root);
    let paths = layout::worktree_paths(&root, &repo_key, &worktree_id, os);
    cache::prepare(&paths, &worktree_root)?;
    exec(cargo_command(&route, &paths)?)
}

/// Where cargo looks for the workspace: the `--manifest-path` folder, else the
/// `-C` dir, else the current dir (a relative manifest path is relative to the
/// `-C` dir, as cargo changes to it first).
fn start_dir(route: &Route, current_dir: &Path) -> PathBuf {
    let base = match &route.dir {
        Some(dir) => current_dir.join(dir),
        None => current_dir.to_path_buf(),
    };
    match route.manifest_path.as_deref().and_then(Path::parent) {
        Some(manifest_dir) if !manifest_dir.as_os_str().is_empty() => base.join(manifest_dir),
        _ => base,
    }
}

fn refuse_existing_wrapper(route: &Route, start_dir: &Path) -> Result<()> {
    let cargo_home = env::var_os("CARGO_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| env::home_dir().map(|home| home.join(".cargo")))
        .ok_or_else(|| Error::new("cannot find the Cargo home folder; set CARGO_HOME"))?;
    let env = |name: &str| env::var_os(name);
    match guard::find_wrapper(&route.args, env, start_dir, &cargo_home, None) {
        Some(source) => Err(source.into()),
        None => Ok(()),
    }
}

fn cargo_command(route: &Route, paths: &WorktreePaths) -> Result<Command> {
    Ok(match route.class {
        Class::Shared => cargo_with_cache(route, &route.args, paths, &paths.rustc_wrapper)?,
        Class::Clippy => {
            let split = clippy::split(&route.args);
            let mut cmd = cargo_with_cache(route, &split.cargo_args, paths, &paths.clippy_wrapper)?;
            cmd.env("CLIPPY_ARGS", split.clippy_args)
                .env(CLIPPY_DRIVER_VAR, real_clippy_driver(route)?);
            cmd
        }
        Class::Isolated => {
            // External subcommands don't get cargo's `--config`, but do get its env.
            let mut cmd = plain_cargo(route);
            cmd.env("CARGO_BUILD_BUILD_DIR", &paths.isolated_dir);
            cmd
        }
        Class::PassThrough => plain_cargo(route),
    })
}

/// The cargo to run: with `+toolchain`, the rustup proxy on `PATH` resolves it;
/// otherwise `$CARGO`, which cargo sets for subcommands.
fn cargo(route: &Route) -> Command {
    let program = match route.toolchain {
        Some(_) => None,
        None => env::var_os("CARGO").filter(|v| !v.is_empty()),
    };
    Command::new(program.unwrap_or_else(|| "cargo".into()))
}

fn plain_cargo(route: &Route) -> Command {
    let mut cmd = cargo(route);
    cmd.args(&route.args);
    cmd
}

/// `cargo [+tc] --config <build dir> --config <wrapper> <args>`, where `args`
/// start with `+tc` when the route has one.
///
/// Passed as `--config`, not env vars, so programs run by `run` and `test`
/// don't inherit them.
fn cargo_with_cache(
    route: &Route,
    args: &[OsString],
    paths: &WorktreePaths,
    wrapper: &Path,
) -> Result<Command> {
    let mut cmd = cargo(route);
    let args = match &route.toolchain {
        Some(toolchain) => {
            cmd.arg(toolchain);
            &args[1..]
        }
        None => args,
    };
    cmd.arg("--config")
        .arg(config("build.build-dir", &paths.build_dir)?)
        .arg("--config")
        .arg(config("build.rustc-workspace-wrapper", wrapper)?)
        .args(args);
    Ok(cmd)
}

/// `key="path"`, the path as a TOML string.
fn config(key: &str, path: &Path) -> Result<String> {
    let path = path.to_str().ok_or_else(|| {
        Error::new(format_args!(
            "the cache path {} is not valid UTF-8; set CARGO_WTCACHE_DIR to another folder",
            path.display()
        ))
    })?;
    Ok(format!("{key}={}", toml::basic_string(path)))
}

/// `<sysroot>/bin/clippy-driver` of the toolchain cargo will use.
fn real_clippy_driver(route: &Route) -> Result<PathBuf> {
    let rustc = env::var_os("RUSTC")
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "rustc".into());
    let mut cmd = Command::new(&rustc);
    cmd.args(&route.toolchain).args(["--print", "sysroot"]);
    let failed = |reason: String| {
        Error::new(format_args!(
            "cannot find the toolchain's sysroot with `{} --print sysroot`: {reason}",
            rustc.display()
        ))
    };
    let output = cmd.output().map_err(|e| failed(e.to_string()))?;
    if !output.status.success() {
        return Err(failed(
            String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        ));
    }
    let sysroot = String::from_utf8_lossy(&output.stdout);
    let driver = Path::new(sysroot.trim())
        .join("bin")
        .join(format!("clippy-driver{}", env::consts::EXE_SUFFIX));
    if !driver.is_file() {
        return Err(Error::new(format_args!(
            "clippy is not installed for this toolchain ({} not found); \
             install it with `rustup component add clippy`",
            driver.display()
        )));
    }
    Ok(driver)
}
