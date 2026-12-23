//! Spec section 4: worktrees share one cache, but never reuse each other's builds.
//!
//! Every test builds worktree A first, then gives B's sources modification times older than
//! A's outputs: the condition under which a plain shared build dir serves A's build to B.

mod harness;

use harness::*;
use std::ffi::OsStr;
use std::fs::File;
use std::time::{Duration, SystemTime};

#[test]
fn control_plain_shared_build_dir_serves_stale_output() {
    // If plain Cargo ever stops reusing A's build here, the isolation tests prove nothing.
    let repo = FakeRepo::new("control-stale");
    let sb = &repo.sandbox;
    let build_dir = format!(
        "build.build-dir='{}'",
        sb.root.join("plain-shared").display()
    );

    sb.cargo(&repo.a, ["build", "--config", &build_dir])
        .success();
    repo.age_b();
    sb.cargo(&repo.b, ["build", "--config", &build_dir])
        .success();

    let b_output = repo.run_app(&repo.b);
    assert!(
        b_output.contains(&value_line(VALUE_A)),
        "expected B to print A's stale value, got: {b_output}"
    );
}

#[test]
fn each_worktree_gets_its_own_build_and_dependencies_are_shared() {
    let repo = FakeRepo::new("isolation");
    let sb = &repo.sandbox;

    let a_build = sb.tool(&repo.a, ["build", "-v"]).success();
    assert!(compiled(&a_build.stderr, DEP), "{a_build}");
    assert!(repo.run_app(&repo.a).contains(&value_line(VALUE_A)));

    repo.age_b();
    let b_build = sb.tool(&repo.b, ["build", "-v"]).success();
    assert!(compiled(&b_build.stderr, MEMBER), "{b_build}");
    assert!(
        fresh(&b_build.stderr, DEP) && !compiled(&b_build.stderr, DEP),
        "the dependency must be reused from the shared cache\n{b_build}"
    );
    let b_output = repo.run_app(&repo.b);
    assert!(b_output.contains(&value_line(VALUE_B)), "{b_output}");

    let a_run = sb.tool(&repo.a, ["run"]).success();
    assert!(a_run.stdout.contains(&value_line(VALUE_A)), "{a_run}");

    let a_entry = entry_for(&sb.cache, &repo.a);
    let b_entry = entry_for(&sb.cache, &repo.b);
    assert_ne!(a_entry.dir, b_entry.dir);
    assert_eq!(a_entry.repo_dir(), b_entry.repo_dir());
    assert!(has_files(&a_entry.shared_build_dir()));
    assert_wrapper_copies(&a_entry);
    assert_wrapper_copies(&b_entry);
}

/// The wrapper copies are byte copies of the tool's own binary.
fn assert_wrapper_copies(entry: &Entry) {
    let tool = std::fs::read(TOOL).unwrap();
    for wrapper in [entry.rustc_wrapper(), entry.clippy_wrapper()] {
        let copy = std::fs::read(&wrapper).unwrap_or_else(|e| panic!("{}: {e}", wrapper.display()));
        assert!(copy == tool, "{} differs from the tool", wrapper.display());
    }
}

#[test]
fn outdated_wrapper_copies_are_replaced_even_when_newer_than_the_tool() {
    let repo = FakeRepo::new("wrapper-refresh");
    let sb = &repo.sandbox;
    sb.tool(&repo.a, ["build"]).success();

    // Stand-ins for copies left by another tool version, with file times in the future:
    // one the same size as the tool (one byte changed), one of another size.
    let a_entry = entry_for(&sb.cache, &repo.a);
    let mut same_size = std::fs::read(TOOL).unwrap();
    let middle = same_size.len() / 2;
    same_size[middle] ^= 0xff;
    std::fs::write(a_entry.rustc_wrapper(), &same_size).unwrap();
    std::fs::copy(sb.real_rustc(), a_entry.clippy_wrapper()).unwrap();
    let future = SystemTime::now() + Duration::from_secs(3600);
    for wrapper in [a_entry.rustc_wrapper(), a_entry.clippy_wrapper()] {
        let file = File::options().write(true).open(&wrapper).unwrap();
        file.set_modified(future).unwrap();
    }

    sb.tool(&repo.a, ["build"]).success();
    assert_wrapper_copies(&a_entry);
}

/// Spec 2.5: a launcher must replace a copy that another build is running at that moment
/// (temp file, then rename). Linux only: there, writing in place to a running executable
/// always fails with "text file busy", so a copy written straight to its final path fails
/// every time. macOS allows that write, and Windows allows neither the write nor the rename.
#[cfg(target_os = "linux")]
#[test]
fn wrapper_copies_that_are_running_are_replaced() {
    use std::process::Stdio;

    const WAIT_FOR_STDIN: &str = "fn main() {\n    let _ = std::io::Read::read_to_end(&mut std::io::stdin(), &mut Vec::new());\n}\n";

    let repo = FakeRepo::new("wrapper-in-use");
    let sb = &repo.sandbox;
    sb.tool(&repo.a, ["build"]).success();
    let a_entry = entry_for(&sb.cache, &repo.a);

    // Copies from another tool version, still running: they exit when their stdin closes.
    let waiter = sb.compile_program(&sb.root.join("programs"), "waiter", WAIT_FOR_STDIN);
    let running: Vec<_> = [a_entry.rustc_wrapper(), a_entry.clippy_wrapper()]
        .iter()
        .map(|wrapper| {
            std::fs::copy(&waiter, wrapper).unwrap();
            spawn(sb.command(wrapper, &sb.root).stdin(Stdio::piped())).unwrap()
        })
        .collect();

    let out = sb.tool(&repo.a, ["build"]);
    for mut copy in running {
        drop(copy.stdin.take());
        copy.wait().unwrap();
    }
    out.success();
    assert_wrapper_copies(&a_entry);
}

#[test]
fn user_target_dir_is_kept() {
    let repo = FakeRepo::new("user-target-dir");
    let sb = &repo.sandbox;
    let target = sb.root.join("my-target");

    run(sb
        .tool_command(&repo.a, ["build"])
        .env("CARGO_TARGET_DIR", &target))
    .success();

    let app = target.join("debug").join(format!("{MEMBER}{EXE}"));
    assert!(app.exists(), "{} missing", app.display());
    assert!(!repo.a.join("target").exists());
    let output = sb.program(&app, [] as [&str; 0]).success().stdout;
    assert!(output.contains(&value_line(VALUE_A)), "{output}");
    assert!(has_files(&entry_for(&sb.cache, &repo.a).shared_build_dir()));
}

#[test]
fn doc_uses_the_shared_cache_and_shows_each_worktrees_code() {
    let repo = FakeRepo::new("doc");
    let sb = &repo.sandbox;
    let doc_page = |worktree: &std::path::Path| {
        let page = worktree
            .join("target/doc")
            .join(MEMBER)
            .join("constant.VALUE.html");
        std::fs::read_to_string(&page).unwrap_or_else(|e| panic!("{}: {e}", page.display()))
    };
    let marker = |value: &str| format!("Worktree value: {value}");

    sb.tool(&repo.a, ["doc"]).success();
    assert!(doc_page(&repo.a).contains(&marker(VALUE_A)));
    assert!(has_files(&entry_for(&sb.cache, &repo.a).shared_build_dir()));

    repo.age_b();
    sb.tool(&repo.b, ["doc"]).success();
    let b_page = doc_page(&repo.b);
    assert!(b_page.contains(&marker(VALUE_B)), "{b_page}");
    assert!(!b_page.contains(&marker(VALUE_A)));
    assert!(doc_page(&repo.a).contains(&marker(VALUE_A)));
    // B was documented under its own cache entry.
    entry_for(&sb.cache, &repo.b);
}

#[test]
fn manifest_path_builds_the_other_worktree_under_its_own_id() {
    let repo = FakeRepo::new("manifest-path");
    let sb = &repo.sandbox;
    sb.tool(&repo.a, ["build"]).success();

    // From a subfolder, A is still the same worktree (git's toplevel, not the start dir).
    let from_member = sb.tool(&repo.a.join(MEMBER), ["build", "-v"]).success();
    assert!(
        fresh(&from_member.stderr, MEMBER) && !compiled(&from_member.stderr, MEMBER),
        "a build from A's subfolder must reuse A's build\n{from_member}"
    );
    entry_for(&sb.cache, &repo.a);
    assert_eq!(entries(&sb.cache).len(), 1, "only A has an entry");

    repo.age_b();
    // The member's manifest: the start dir (`wt-b/app`) is below B's worktree root.
    let manifest = repo.b.join(MEMBER).join("Cargo.toml");
    let args = [
        OsStr::new("build"),
        OsStr::new("-v"),
        OsStr::new("--manifest-path"),
        manifest.as_os_str(),
    ];
    // Run from A's folder: the start dir must come from the manifest, not the current dir.
    sb.tool(&repo.a, args).success();
    assert!(repo.run_app(&repo.b).contains(&value_line(VALUE_B)));

    let second = sb.tool(&repo.a, args).success();
    assert!(
        fresh(&second.stderr, MEMBER) && !compiled(&second.stderr, MEMBER),
        "a second identical build must reuse B's own build\n{second}"
    );
    assert!(repo.run_app(&repo.b).contains(&value_line(VALUE_B)));

    let b_entry = entry_for(&sb.cache, &repo.b);
    assert!(b_entry.rustc_wrapper().exists());
    assert_eq!(entries(&sb.cache).len(), 2, "only A and B have entries");
}

#[test]
fn dash_c_dir_selects_the_worktree_absolute_or_relative_to_the_current_dir() {
    // `-C` is unstable in cargo: a fake cargo stands in and records the args it gets.
    let repo = FakeRepo::new("dash-c");
    let sb = &repo.sandbox;
    let fake = sb.fake_cargo(&sb.root.join("fake-bin"));
    let b_absolute = repo.b.to_str().unwrap();
    // From A's member folder, this reaches B only when resolved against the current dir.
    let a_member = repo.a.join(MEMBER);
    let b_relative = "../../wt-b";

    for (current_dir, c_dir) in [(&repo.a, b_absolute), (&a_member, b_relative)] {
        run(sb
            .tool_command(current_dir, ["-C", c_dir, "build"])
            .env("CARGO", &fake))
        .success();

        let recorded = take_recorded_args(&fake);
        let args: Vec<&str> = recorded.iter().map(String::as_str).collect();
        assert!(args.ends_with(&["-C", c_dir, "build"]), "{args:#?}");
        let b_entry = entry_for(&sb.cache, &repo.b);
        assert_eq!(entries(&sb.cache).len(), 1, "only B has an entry");
        let b_id = b_entry.dir.file_name().unwrap().to_str().unwrap();
        assert!(
            args.iter()
                .any(|arg| arg.contains("rustc-workspace-wrapper") && arg.contains(b_id)),
            "the wrapper must be B's copy\n{args:#?}"
        );
    }
}
