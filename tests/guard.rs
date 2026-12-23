mod common;

use cargo_wtcache::guard::{WrapperSource, config_sets_wrapper, find_wrapper};
use common::{env, os, scratch_dir};
use std::fs;
use std::path::{Path, PathBuf};

const BUILD_TABLE: &str = "[build]\nrustc-workspace-wrapper = \"/usr/local/bin/my-wrapper\"\n";

/// The parent walk stops at `<scratch>`, so host config files are never read.
struct Dirs {
    root: PathBuf,
    start: PathBuf,
    cargo_home: PathBuf,
}

impl Dirs {
    fn new(test_name: &str) -> Self {
        let root = scratch_dir(&format!("guard-{test_name}"));
        let start = root.join("repo/crates/app");
        let cargo_home = root.join("cargo-home");
        fs::create_dir_all(&start).unwrap();
        fs::create_dir_all(&cargo_home).unwrap();
        Dirs {
            root,
            start,
            cargo_home,
        }
    }

    fn write(&self, dir: &Path, rel: &str, contents: &str) -> PathBuf {
        let file = dir.join(rel);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, contents).unwrap();
        file
    }

    fn find(&self, args: &[&str], vars: &[(&str, &str)]) -> Option<WrapperSource> {
        self.find_below(&self.root, args, vars)
    }

    fn find_below(
        &self,
        ceiling: &Path,
        args: &[&str],
        vars: &[(&str, &str)],
    ) -> Option<WrapperSource> {
        find_wrapper(
            &os(args),
            env(vars),
            &self.start,
            &self.cargo_home,
            Some(ceiling),
        )
    }
}

#[test]
fn nothing_set_finds_nothing() {
    let d = Dirs::new("nothing");
    assert_eq!(d.find(&["build"], &[]), None);
}

#[test]
fn other_wrapper_settings_are_not_workspace_wrappers() {
    let d = Dirs::new("other-wrappers");
    d.write(
        &d.start,
        ".cargo/config.toml",
        "[build]\nrustc-wrapper = \"sccache\"\n",
    );
    let vars = [
        ("RUSTC_WRAPPER", "sccache"),
        ("CARGO_BUILD_RUSTC_WRAPPER", "sccache"),
    ];
    assert_eq!(
        d.find(
            &["--config", "build.rustc-wrapper=\"sccache\"", "build"],
            &vars
        ),
        None
    );
}

#[test]
fn rustc_workspace_wrapper_env() {
    let d = Dirs::new("env-rustc");
    let found = d.find(&["build"], &[("RUSTC_WORKSPACE_WRAPPER", "/w")]);
    assert_eq!(
        found,
        Some(WrapperSource::Env("RUSTC_WORKSPACE_WRAPPER".into()))
    );
}

#[test]
fn cargo_build_rustc_workspace_wrapper_env() {
    let d = Dirs::new("env-cargo-build");
    let found = d.find(&["build"], &[("CARGO_BUILD_RUSTC_WORKSPACE_WRAPPER", "/w")]);
    assert_eq!(
        found,
        Some(WrapperSource::Env(
            "CARGO_BUILD_RUSTC_WORKSPACE_WRAPPER".into()
        ))
    );
}

#[test]
fn empty_env_values_mean_unset() {
    let d = Dirs::new("env-empty");
    let vars = [
        ("RUSTC_WORKSPACE_WRAPPER", ""),
        ("CARGO_BUILD_RUSTC_WORKSPACE_WRAPPER", ""),
    ];
    assert_eq!(d.find(&["build"], &vars), None);
}

#[test]
fn env_message_names_the_variable() {
    let msg = WrapperSource::Env("RUSTC_WORKSPACE_WRAPPER".into()).to_string();
    assert!(msg.contains("RUSTC_WORKSPACE_WRAPPER"), "{msg}");
}

#[test]
fn config_arg_before_the_subcommand() {
    let d = Dirs::new("arg-global");
    let value = "build.rustc-workspace-wrapper=\"/w\"";
    assert_eq!(
        d.find(&["--config", value, "build"], &[]),
        Some(WrapperSource::ConfigArg(value.into()))
    );
}

#[test]
fn config_arg_equals_form() {
    let d = Dirs::new("arg-equals");
    let found = d.find(
        &["--config=build.rustc-workspace-wrapper='/w'", "check"],
        &[],
    );
    assert_eq!(
        found,
        Some(WrapperSource::ConfigArg(
            "build.rustc-workspace-wrapper='/w'".into()
        ))
    );
}

#[test]
fn config_arg_after_the_subcommand() {
    let d = Dirs::new("arg-after-sub");
    let found = d.find(
        &[
            "build",
            "--release",
            "--config",
            "build.rustc-workspace-wrapper = \"/w\"",
        ],
        &[],
    );
    assert!(
        matches!(found, Some(WrapperSource::ConfigArg(_))),
        "{found:?}"
    );
}

#[test]
fn config_arg_with_empty_value_means_unset() {
    let d = Dirs::new("arg-empty");
    assert_eq!(
        d.find(
            &["--config", "build.rustc-workspace-wrapper=\"\"", "build"],
            &[]
        ),
        None
    );
    assert_eq!(
        d.find(&["--config=build.rustc-workspace-wrapper=''", "build"], &[]),
        None
    );
}

#[test]
fn config_arg_after_double_dash_is_ignored() {
    let d = Dirs::new("arg-after-dashdash");
    let args = [
        "run",
        "--",
        "--config",
        "build.rustc-workspace-wrapper=\"/w\"",
    ];
    assert_eq!(d.find(&args, &[]), None);
}

#[test]
fn config_arg_message_mentions_config() {
    let msg = WrapperSource::ConfigArg("build.rustc-workspace-wrapper=\"/w\"".into()).to_string();
    assert!(msg.contains("--config"), "{msg}");
}

#[test]
fn config_toml_in_start_dir() {
    let d = Dirs::new("file-start");
    let file = d.write(&d.start, ".cargo/config.toml", BUILD_TABLE);
    assert_eq!(
        d.find(&["build"], &[]),
        Some(WrapperSource::ConfigFile(file))
    );
}

#[test]
fn config_toml_in_a_parent_dir() {
    let d = Dirs::new("file-parent");
    let file = d.write(&d.root.join("repo"), ".cargo/config.toml", BUILD_TABLE);
    assert_eq!(
        d.find(&["build"], &[]),
        Some(WrapperSource::ConfigFile(file))
    );
}

#[test]
fn config_toml_at_the_ceiling_is_found() {
    let d = Dirs::new("file-ceiling");
    let file = d.write(&d.root, ".cargo/config.toml", BUILD_TABLE);
    assert_eq!(
        d.find(&["build"], &[]),
        Some(WrapperSource::ConfigFile(file))
    );
}

#[test]
fn config_toml_above_the_ceiling_is_ignored() {
    let d = Dirs::new("file-above-ceiling");
    d.write(&d.root, ".cargo/config.toml", BUILD_TABLE);
    assert_eq!(d.find_below(&d.root.join("repo"), &["build"], &[]), None);
}

#[test]
fn legacy_config_without_extension() {
    let d = Dirs::new("file-legacy");
    let file = d.write(&d.start, ".cargo/config", BUILD_TABLE);
    assert_eq!(
        d.find(&["build"], &[]),
        Some(WrapperSource::ConfigFile(file))
    );
}

#[test]
fn config_toml_with_byte_order_mark() {
    // Cargo reads config files that start with a UTF-8 BOM (U+FEFF).
    let d = Dirs::new("file-bom");
    let file = d.write(
        &d.start,
        ".cargo/config.toml",
        &format!("\u{feff}{BUILD_TABLE}"),
    );
    assert_eq!(
        d.find(&["build"], &[]),
        Some(WrapperSource::ConfigFile(file))
    );
}

#[test]
fn config_toml_in_cargo_home() {
    let d = Dirs::new("file-home");
    let file = d.write(&d.cargo_home, "config.toml", BUILD_TABLE);
    assert_eq!(
        d.find(&["build"], &[]),
        Some(WrapperSource::ConfigFile(file))
    );
}

#[test]
fn legacy_config_in_cargo_home() {
    let d = Dirs::new("file-home-legacy");
    let file = d.write(&d.cargo_home, "config", BUILD_TABLE);
    assert_eq!(
        d.find(&["build"], &[]),
        Some(WrapperSource::ConfigFile(file))
    );
}

#[test]
fn empty_value_in_config_file_means_unset() {
    let d = Dirs::new("file-empty");
    d.write(
        &d.start,
        ".cargo/config.toml",
        "[build]\nrustc-workspace-wrapper = \"\"\n",
    );
    d.write(
        &d.cargo_home,
        "config.toml",
        "build.rustc-workspace-wrapper = ''\n",
    );
    assert_eq!(d.find(&["build"], &[]), None);
}

#[test]
fn unrelated_config_files_are_fine() {
    let d = Dirs::new("file-unrelated");
    d.write(
        &d.start,
        ".cargo/config.toml",
        "[build]\njobs = 4\n\n[alias]\nb = \"build\"\n",
    );
    d.write(&d.cargo_home, "config.toml", "[net]\noffline = true\n");
    assert_eq!(d.find(&["build"], &[]), None);
}

#[test]
fn file_message_names_the_file() {
    let file = PathBuf::from("/some/where/.cargo/config.toml");
    let msg = WrapperSource::ConfigFile(file).to_string();
    assert!(msg.contains("/some/where/.cargo/config.toml"), "{msg}");
}

#[test]
fn line_check_finds_the_key_in_any_form() {
    for contents in [
        BUILD_TABLE,
        "[alias]\nb = \"build\"\n\n[build]\njobs = 4\nrustc-workspace-wrapper='/w' # note\n",
        "build.rustc-workspace-wrapper = \"/w\"\n",
        "[build]\n\"rustc-workspace-wrapper\" = \"/w\"\n",
        "build = { jobs = 4, rustc-workspace-wrapper = \"/w\" }\n",
    ] {
        assert!(config_sets_wrapper(contents), "{contents:?}");
    }
}

#[test]
fn line_check_ignores_empty_values_comments_and_other_keys() {
    for contents in [
        "",
        "[build]\nrustc-workspace-wrapper = \"\"\n",
        "[build]\nrustc-workspace-wrapper = ''\n",
        "build.rustc-workspace-wrapper =\n",
        "[build]\n# rustc-workspace-wrapper = \"/w\"\n",
        "[build]\nrustc-wrapper = \"sccache\"\n",
    ] {
        assert!(!config_sets_wrapper(contents), "{contents:?}");
    }
}
