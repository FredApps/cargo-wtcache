//! Spec section 4 (and launcher rules 2.3, 2.4): outside git, missing git, an existing
//! workspace wrapper, and an awkward cache path.

mod harness;

use harness::*;
use std::ffi::OsStr;
use std::path::Path;

// ---- outside git ----------------------------------------------------------------------

#[test]
fn outside_git_behaves_like_plain_cargo_and_creates_nothing_in_the_cache() {
    let sb = Sandbox::new("outside-git");
    let plain = sb.root.join("plain");
    write_plain_package(&plain, "outside");

    let out = sb.tool(&plain, ["run"]).success();
    assert!(out.stdout.contains("plain=outside"), "{out}");
    assert!(
        plain
            .join("target/debug")
            .join(format!("plain{EXE}"))
            .exists()
    );
    assert!(!sb.cache.exists(), "nothing may be created in the cache");
}

#[test]
fn manifest_path_outside_git_is_built_through_the_cache_and_never_stale() {
    // Two non-git copies of the same package; the second one's sources are older than the
    // first one's outputs, like worktree B in the isolation tests.
    let sb = Sandbox::new("standalone-manifest");
    let first = sb.root.join("first");
    let second = sb.root.join("second");
    write_plain_package(&first, "first");
    write_plain_package(&second, "second");
    let run_manifest = |dir: &Path| {
        let manifest = dir.join("Cargo.toml");
        let args = [
            OsStr::new("run"),
            OsStr::new("--manifest-path"),
            manifest.as_os_str(),
        ];
        sb.tool(&sb.root, args).success()
    };

    let out = run_manifest(&first);
    assert!(out.stdout.contains("plain=first"), "{out}");
    assert!(
        has_files(&sb.cache),
        "a --manifest-path build uses the cache"
    );

    make_old(&second);
    let out = run_manifest(&second);
    assert!(out.stdout.contains("plain=second"), "{out}");
}

#[test]
fn missing_git_is_a_clear_error() {
    let repo = FakeRepo::new("missing-git");
    let sb = &repo.sandbox;
    let empty_bin = sb.root.join("empty-bin");
    std::fs::create_dir_all(&empty_bin).unwrap();

    let out = run(sb.tool_command(&repo.a, ["build"]).env("PATH", &empty_bin)).failure();
    // Sandbox paths are left out: the checkout itself may live under e.g. `~/git/`.
    let message = out.stderr.replace(&*sb.root.to_string_lossy(), "");
    assert!(message.to_lowercase().contains("git"), "{out}");
    assert!(!repo.a.join("target").exists(), "cargo must not run\n{out}");
}

#[test]
fn cargo_from_the_cargo_env_var_that_cannot_start_is_a_clear_error() {
    let repo = FakeRepo::new("cargo-missing");
    let sb = &repo.sandbox;
    let no_cargo = sb.root.join("no-such-cargo");

    let out = run(sb.tool_command(&repo.a, ["build"]).env("CARGO", &no_cargo)).failure();
    assert!(out.stderr.contains("no-such-cargo"), "{out}");
    assert!(!repo.a.join("target").exists(), "cargo must not run\n{out}");
}

#[test]
fn toolchain_override_runs_cargo_from_path_not_the_cargo_env_var() {
    let repo = FakeRepo::new("toolchain-override");
    let sb = &repo.sandbox;
    let path_cargo = sb.fake_cargo(&sb.root.join("path-bin"));
    let env_cargo = sb.fake_cargo(&sb.root.join("env-bin"));
    let toolchain = "+nonexistent-tc";

    // A pass-through run and a shared run.
    for args in [[toolchain, "--version"], [toolchain, "build"]] {
        run(sb
            .tool_command(&repo.a, args)
            .env("PATH", path_with_first(path_cargo.parent().unwrap()))
            .env("CARGO", &env_cargo))
        .success();

        assert!(!was_run(&env_cargo), "$CARGO must not run with {toolchain}");
        let recorded = take_recorded_args(&path_cargo);
        assert_eq!(
            recorded.first().map(String::as_str),
            Some(toolchain),
            "{recorded:#?}"
        );
        assert_eq!(
            recorded.last().map(String::as_str),
            Some(args[1]),
            "{recorded:#?}"
        );
    }
}

// ---- an existing workspace wrapper ----------------------------------------------------

const WRAPPER_IN_CONFIG: &str = "[build]\nrustc-workspace-wrapper = \"/nonexistent/wrapper\"\n";

fn assert_refused(out: &Outcome, source: &str, worktree: &Path) {
    assert!(!out.status.success(), "expected a refusal\n{out}");
    assert!(
        out.stderr.contains(source),
        "message must name {source}\n{out}"
    );
    assert!(!compiled(&out.stderr, MEMBER), "cargo must not run\n{out}");
    assert!(
        !worktree.join("target").exists(),
        "cargo must not run\n{out}"
    );
}

#[test]
fn workspace_wrapper_in_env_is_refused_for_shared_and_clippy_runs() {
    let repo = FakeRepo::new("refuse-env");
    let sb = &repo.sandbox;

    for args in [&["build"][..], &["clippy"]] {
        let out = run(sb
            .tool_command(&repo.a, args)
            .env("RUSTC_WORKSPACE_WRAPPER", "/nonexistent/wrapper"));
        assert_refused(&out, "RUSTC_WORKSPACE_WRAPPER", &repo.a);
    }
}

#[test]
fn workspace_wrapper_in_a_config_file_is_refused() {
    let repo = FakeRepo::new("refuse-config");
    let sb = &repo.sandbox;
    let config = repo.a.join(".cargo").join("config.toml");
    write(&config, WRAPPER_IN_CONFIG);

    for args in [&["build"][..], &["clippy"]] {
        let out = sb.tool(&repo.a, args);
        assert_refused(&out, &config.display().to_string(), &repo.a);
    }
}

#[test]
fn guard_searches_config_from_the_manifest_dir() {
    // Cargo itself reads config from the current dir (A), so only the guard can see B's.
    let repo = FakeRepo::new("refuse-config-start-dir");
    let sb = &repo.sandbox;
    let config = repo.b.join(".cargo").join("config.toml");
    write(&config, WRAPPER_IN_CONFIG);
    let manifest = repo.b.join(MEMBER).join("Cargo.toml");
    let args = [
        OsStr::new("build"),
        OsStr::new("--manifest-path"),
        manifest.as_os_str(),
    ];

    let out = sb.tool(&repo.a, args);
    assert_refused(&out, &config.display().to_string(), &repo.b);
}

#[test]
fn guard_searches_config_above_the_repo() {
    let repo = FakeRepo::new("refuse-config-above-repo");
    let sb = &repo.sandbox;
    let config = sb.root.join(".cargo").join("config.toml");
    write(&config, WRAPPER_IN_CONFIG);

    let out = sb.tool(&repo.a, ["build"]);
    assert_refused(&out, &config.display().to_string(), &repo.a);
}

#[test]
fn isolated_subcommand_with_a_workspace_wrapper_is_not_refused() {
    // A user alias is an isolated subcommand; this one needs no compiler.
    let repo = FakeRepo::new("isolated-not-refused");
    let sb = &repo.sandbox;
    let config = repo.a.join(".cargo").join("config.toml");
    let alias = "[alias]\nwhereami = \"locate-project\"\n";

    write(&config, &format!("{alias}{WRAPPER_IN_CONFIG}"));
    let out = sb.tool(&repo.a, ["whereami"]).success();
    assert!(out.stdout.contains("Cargo.toml"), "{out}");

    write(&config, alias);
    let out = run(sb
        .tool_command(&repo.a, ["whereami"])
        .env("RUSTC_WORKSPACE_WRAPPER", "/nonexistent/wrapper"))
    .success();
    assert!(out.stdout.contains("Cargo.toml"), "{out}");
}

// ---- awkward cache path ---------------------------------------------------------------

#[test]
fn cache_path_with_a_space_and_a_single_quote_works_end_to_end() {
    // Needs clippy installed (`rustup component add clippy`) for the clippy step.
    let repo = FakeRepo::in_sandbox(Sandbox::with_cache_name("cache-quote", "cache dir's"));
    let sb = &repo.sandbox;
    sb.require_clippy();

    // Clippy first, so the shared build dir can only have been filled by it.
    sb.tool(&repo.a, ["clippy", "--", "-D", "warnings"])
        .success();
    assert!(has_files(&entry_for(&sb.cache, &repo.a).shared_build_dir()));

    let a_run = sb.tool(&repo.a, ["run"]).success();
    assert!(a_run.stdout.contains(&value_line(VALUE_A)), "{a_run}");

    repo.age_b();
    let b_run = sb.tool(&repo.b, ["run"]).success();
    assert!(b_run.stdout.contains(&value_line(VALUE_B)), "{b_run}");

    let b_entry = entry_for(&sb.cache, &repo.b);
    assert!(b_entry.dir.starts_with(&sb.cache));
    assert!(b_entry.clippy_wrapper().exists());
    assert!(has_files(&b_entry.shared_build_dir()));
}
