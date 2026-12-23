//! Spec section 6: refusing an existing workspace wrapper.
//!
//! Expected public API (`cargo_wtcache::guard`):
//!
//! ```ignore
//! #[derive(Debug, Clone, PartialEq, Eq)]
//! pub enum WrapperSource {
//!     Env(String),         // name of the env var that is set
//!     ConfigArg(String),   // the `--config` value that sets it, e.g. `build.rustc-workspace-wrapper="/w"`
//!     ConfigFile(PathBuf), // the config file that sets it
//! }
//! impl std::fmt::Display for WrapperSource { /* the refusal message; names where it was found */ }
//!
//! // `args` = the routed args (`Route::args`). Config files: `.cargo/config.toml` / `.cargo/config`
//! // in `start_dir` and each parent dir, then `config.toml` / `config` in `cargo_home`.
//! // `ceiling`: the last dir the parent walk visits (inclusive). The launcher passes `None`
//! // (walk to the filesystem root); tests pass their scratch dir so host config files are never read.
//! pub fn find_wrapper(
//!     args: &[OsString],
//!     env: impl Fn(&str) -> Option<OsString>,
//!     start_dir: &Path,
//!     cargo_home: &Path,
//!     ceiling: Option<&Path>,
//! ) -> Option<WrapperSource>;
//!
//! // Whether the contents of one Cargo config file set a non-empty build.rustc-workspace-wrapper.
//! pub fn config_sets_wrapper(contents: &str) -> bool;
//! ```

mod common;

use cargo_wtcache::guard::{WrapperSource, config_sets_wrapper, find_wrapper};
use common::{env, os, scratch_dir};
use std::fs;
use std::path::{Path, PathBuf};

const BUILD_TABLE: &str = "[build]\nrustc-workspace-wrapper = \"/usr/local/bin/my-wrapper\"\n";

/// A start dir (`<scratch>/repo/crates/app`) and a cargo home (`<scratch>/cargo-home`),
/// both existing and free of config files. The parent walk stops at `<scratch>`.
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

    /// Writes `contents` to `<dir>/<rel>` and returns the file's path.
    fn write(&self, dir: &Path, rel: &str, contents: &str) -> PathBuf {
        let file = dir.join(rel);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, contents).unwrap();
        file
    }

    fn find(&self, args: &[&str], vars: &[(&str, &str)]) -> Option<WrapperSource> {
        self.find_below(&self.root, args, vars)
    }

    /// Like `find`, but the parent walk stops at `ceiling` instead of `<scratch>`.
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

// ---- nothing set --------------------------------------------------------------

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

// ---- environment ----------------------------------------------------------------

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

// ---- --config args --------------------------------------------------------------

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

// ---- config files ---------------------------------------------------------------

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
fn dotted_key_in_config_file() {
    let d = Dirs::new("file-dotted");
    let file = d.write(
        &d.start,
        ".cargo/config.toml",
        "build.rustc-workspace-wrapper = \"/w\"\n",
    );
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
fn any_source_is_found_when_several_are_set() {
    let d = Dirs::new("several");
    d.write(&d.start, ".cargo/config.toml", BUILD_TABLE);
    let found = d.find(
        &["--config", "build.rustc-workspace-wrapper=\"/a\"", "build"],
        &[("RUSTC_WORKSPACE_WRAPPER", "/b")],
    );
    assert!(found.is_some());
}

// ---- parsing one config file ------------------------------------------------------

#[test]
fn key_under_build_table() {
    assert!(config_sets_wrapper(BUILD_TABLE));
    assert!(config_sets_wrapper(
        "[build]\nrustc-workspace-wrapper='/w'\n"
    ));
}

#[test]
fn key_under_build_table_after_byte_order_mark() {
    assert!(config_sets_wrapper(&format!("\u{feff}{BUILD_TABLE}")));
}

#[test]
fn key_under_build_table_among_other_keys_and_tables() {
    let contents = "\
[alias]
b = \"build\"

[build]
jobs = 4
rustc-workspace-wrapper = \"/w\" # trailing comment
target-dir = \"target\"

[profile.dev]
debug = 1
";
    assert!(config_sets_wrapper(contents));
}

#[test]
fn dotted_key_at_top_level() {
    assert!(config_sets_wrapper(
        "build.rustc-workspace-wrapper = \"/w\"\n"
    ));
    assert!(config_sets_wrapper(
        "build.rustc-workspace-wrapper = \"/w\"\n[alias]\nb = \"build\"\n"
    ));
}

#[test]
fn empty_values_are_unset() {
    assert!(!config_sets_wrapper(
        "[build]\nrustc-workspace-wrapper = \"\"\n"
    ));
    assert!(!config_sets_wrapper(
        "[build]\nrustc-workspace-wrapper = ''\n"
    ));
    assert!(!config_sets_wrapper(
        "build.rustc-workspace-wrapper = \"\"\n"
    ));
}

#[test]
fn key_in_another_table_does_not_count() {
    assert!(!config_sets_wrapper(
        "[target.x86_64-unknown-linux-gnu]\nrustc-workspace-wrapper = \"/w\"\n"
    ));
    assert!(!config_sets_wrapper(
        "[build]\njobs = 4\n[env]\nrustc-workspace-wrapper = \"/w\"\n"
    ));
    // TOML 1.0: a dotted key is relative to the current table, so this is alias.build.…
    assert!(!config_sets_wrapper(
        "[alias]\nbuild.rustc-workspace-wrapper = \"/w\"\n"
    ));
}

#[test]
fn other_keys_do_not_count() {
    assert!(!config_sets_wrapper(
        "[build]\nrustc-wrapper = \"sccache\"\n"
    ));
    assert!(!config_sets_wrapper("build.rustc-wrapper = \"sccache\"\n"));
    assert!(!config_sets_wrapper(""));
}

#[test]
fn commented_out_key_does_not_count() {
    assert!(!config_sets_wrapper(
        "[build]\n# rustc-workspace-wrapper = \"/w\"\n"
    ));
    assert!(!config_sets_wrapper(
        "# build.rustc-workspace-wrapper = \"/w\"\n"
    ));
}

// ---- more TOML forms (step 2b) ----------------------------------------------------------

#[test]
fn inline_build_table() {
    assert!(config_sets_wrapper(
        "build = { rustc-workspace-wrapper = \"/w\" }\n"
    ));
    assert!(config_sets_wrapper(
        "build = { jobs = 4, rustc-workspace-wrapper = '/w' }\n"
    ));
}

#[test]
fn quoted_key_under_build_table() {
    assert!(config_sets_wrapper(
        "[build]\n\"rustc-workspace-wrapper\" = \"/w\"\n"
    ));
    assert!(config_sets_wrapper(
        "[build]\n'rustc-workspace-wrapper' = \"/w\"\n"
    ));
}

#[test]
fn quoted_parts_of_a_dotted_key() {
    assert!(config_sets_wrapper(
        "build.\"rustc-workspace-wrapper\" = \"/w\"\n"
    ));
    assert!(config_sets_wrapper(
        "\"build\".\"rustc-workspace-wrapper\" = \"/w\"\n"
    ));
    assert!(config_sets_wrapper(
        "\"build\".rustc-workspace-wrapper = \"/w\"\n"
    ));
}

#[test]
fn quoted_table_header() {
    assert!(config_sets_wrapper(
        "[\"build\"]\nrustc-workspace-wrapper = \"/w\"\n"
    ));
    assert!(config_sets_wrapper(
        "[\"build\"]\n\"rustc-workspace-wrapper\" = \"/w\"\n"
    ));
}

#[test]
fn new_forms_with_empty_values_are_unset() {
    for contents in [
        "build = { rustc-workspace-wrapper = \"\" }\n",
        "build = { jobs = 4, rustc-workspace-wrapper = '' }\n",
        "[build]\n\"rustc-workspace-wrapper\" = \"\"\n",
        "build.\"rustc-workspace-wrapper\" = ''\n",
        "\"build\".\"rustc-workspace-wrapper\" = \"\"\n",
        "[\"build\"]\nrustc-workspace-wrapper = \"\"\n",
    ] {
        assert!(!config_sets_wrapper(contents), "{contents:?}");
    }
}

#[test]
fn key_in_an_inline_table_of_another_table_does_not_count() {
    for contents in [
        "env = { rustc-workspace-wrapper = \"/w\" }\n",
        "[alias]\nbuild = { rustc-workspace-wrapper = \"/w\" }\n",
        "[target.x86_64-unknown-linux-gnu]\nbuild = { rustc-workspace-wrapper = \"/w\" }\n",
        "build = { rustc-wrapper = \"sccache\" }\n",
    ] {
        assert!(!config_sets_wrapper(contents), "{contents:?}");
    }
}

#[test]
fn quoted_forms_in_another_table_do_not_count() {
    for contents in [
        "[\"alias\"]\nbuild.rustc-workspace-wrapper = \"/w\"\n",
        "[env]\n\"rustc-workspace-wrapper\" = \"/w\"\n",
        "[alias]\n\"build\".\"rustc-workspace-wrapper\" = \"/w\"\n",
    ] {
        assert!(!config_sets_wrapper(contents), "{contents:?}");
    }
}

#[test]
fn one_quoted_key_containing_a_dot_is_not_the_build_table() {
    // TOML: a quoted key is a single key, so this names a top-level key "build.rustc-…".
    assert!(!config_sets_wrapper(
        "\"build.rustc-workspace-wrapper\" = \"/w\"\n"
    ));
}

#[test]
fn new_forms_in_a_config_file() {
    let d = Dirs::new("file-new-forms");
    let file = d.write(
        &d.start,
        ".cargo/config.toml",
        "build = { rustc-workspace-wrapper = \"/w\" }\n",
    );
    assert_eq!(
        d.find(&["build"], &[]),
        Some(WrapperSource::ConfigFile(file))
    );
}

#[test]
fn new_forms_in_config_args() {
    let d = Dirs::new("arg-new-forms");
    for value in [
        "build = { rustc-workspace-wrapper = \"/w\" }",
        "build.\"rustc-workspace-wrapper\"=\"/w\"",
        "\"build\".\"rustc-workspace-wrapper\"='/w'",
    ] {
        assert_eq!(
            d.find(&["--config", value, "build"], &[]),
            Some(WrapperSource::ConfigArg(value.into())),
            "{value}"
        );
    }
}

#[test]
fn new_forms_in_config_args_with_empty_values_are_unset() {
    let d = Dirs::new("arg-new-forms-empty");
    for value in [
        "build = { rustc-workspace-wrapper = \"\" }",
        "build.\"rustc-workspace-wrapper\"=''",
    ] {
        assert_eq!(d.find(&["--config", value, "build"], &[]), None, "{value}");
    }
}
