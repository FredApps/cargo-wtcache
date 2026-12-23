mod harness;

use harness::*;
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

/// The spec leaves the wording open, so the count is read as the number right before `bytes`.
fn bytes_freed(out: &Outcome) -> u64 {
    let text = format!("{}\n{}", out.stdout, out.stderr);
    let words: Vec<&str> = text.split_whitespace().collect();
    words
        .windows(2)
        .find(|pair| pair[1].starts_with("bytes"))
        .and_then(|pair| pair[0].parse().ok())
        .unwrap_or_else(|| panic!("no `<n> bytes` in the output\n{out}"))
}

fn says(out: &Outcome, phrase: &str) -> bool {
    format!("{}\n{}", out.stdout, out.stderr)
        .to_lowercase()
        .contains(phrase)
}

fn dependency_files(entry: &Entry) -> BTreeSet<PathBuf> {
    let files: BTreeSet<PathBuf> = files_under(&entry.shared_build_dir())
        .into_iter()
        .filter(|path| path.to_string_lossy().contains(DEP))
        .collect();
    assert!(!files.is_empty(), "no {DEP} output in the shared build dir");
    files
}

fn assert_all_exist(paths: &BTreeSet<PathBuf>) {
    for path in paths {
        assert!(path.exists(), "{} was deleted", path.display());
    }
}

fn assert_none_exist(paths: &BTreeSet<PathBuf>) {
    for path in paths {
        assert!(!path.exists(), "{} was not deleted", path.display());
    }
}

fn assert_fresh(sb: &Sandbox, worktree: &Path) {
    let out = sb.tool(worktree, ["build", "-v"]).success();
    assert!(fresh(&out.stderr, MEMBER), "{out}");
    assert!(!compiled(&out.stderr, MEMBER), "{out}");
    assert!(fresh(&out.stderr, DEP), "{out}");
}

fn built_repo(test_name: &str) -> FakeRepo {
    let repo = FakeRepo::new(test_name);
    add_build_script(&repo.a);
    add_build_script(&repo.b);
    repo.sandbox.tool(&repo.a, ["build"]).success();
    repo.sandbox.tool(&repo.b, ["build"]).success();
    repo
}

fn remove_worktree(repo: &FakeRepo, worktree: &Path) {
    // `--force`: the worktree holds untracked build outputs in `./target`.
    repo.sandbox.git(
        &repo.a,
        &["worktree", "remove", "--force", worktree.to_str().unwrap()],
    );
}

#[test]
fn clean_and_prune_help_print_one_usage_line() {
    let sb = Sandbox::new("cleanup-help");
    for args in [["clean", "--help"], ["prune", "--help"]] {
        let out = sb.tool(&sb.root, args).success();
        assert_eq!(out.stdout.trim().lines().count(), 1, "{out}");
        assert!(out.stdout.contains(args[0]), "{out}");
    }
}

#[test]
fn clean_outside_git_is_an_error() {
    let sb = Sandbox::new("clean-outside-git");
    let dir = sb.root.join("plain");
    write_plain_package(&dir, "x");

    let out = sb.tool(&dir, ["clean"]).failure();
    assert!(out.stderr.contains("not in a git worktree"), "{out}");
}

#[test]
fn clean_rebuilds_only_this_worktrees_crates() {
    let repo = FakeRepo::new("clean");
    let sb = &repo.sandbox;
    add_build_script(&repo.a);

    let out = sb.tool(&repo.a, ["clean"]).success();
    assert!(says(&out, "nothing to clean"), "{out}");

    sb.tool(&repo.a, ["build"]).success();
    sb.tool(&repo.b, ["build"]).success();
    let a = entry_for(&sb.cache, &repo.a);
    let b = entry_for(&sb.cache, &repo.b);
    let a_files = recorded_files(&a);
    let b_files = recorded_files(&b);
    let dep_files = dependency_files(&a);
    write(&a.tmp_dir().join("scratch"), "");

    let cache = files_under(&sb.cache);
    let out = sb.tool(&repo.a, ["clean", "-p", MEMBER]).failure();
    assert!(out.stderr.contains("cargo-wtcache:"), "{out}");
    assert_eq!(
        files_under(&sb.cache),
        cache,
        "a usage error must delete nothing"
    );

    let out = sb.tool(&repo.a, ["clean"]).success();
    assert!(bytes_freed(&out) > 0, "{out}");

    assert_none_exist(&a_files);
    assert!(!has_files(&a.incremental_dir()));
    assert!(!a.tmp_dir().exists());
    assert!(!a.dir.join("g0").exists());
    assert_eq!(fs::read_to_string(a.generation_file()).unwrap().trim(), "1");
    assert_eq!(fs::read_to_string(a.units_file()).unwrap(), "");
    assert_all_exist(&b_files);
    assert_all_exist(&dep_files);
    assert!(repo.app(&repo.a).exists(), "./target must be untouched");

    let rebuild = sb.tool(&repo.a, ["build", "-v"]).success();
    assert!(compiled(&rebuild.stderr, MEMBER), "{rebuild}");
    assert!(fresh(&rebuild.stderr, DEP), "{rebuild}");
    assert!(repo.run_app(&repo.a).contains(&value_line(VALUE_A)));
    assert_fresh(sb, &repo.b);
}

#[test]
fn prune_deletes_exactly_a_removed_worktrees_data() {
    let repo = built_repo("prune");
    let sb = &repo.sandbox;
    let a = entry_for(&sb.cache, &repo.a);
    let b = entry_for(&sb.cache, &repo.b);
    let a_files = recorded_files(&a);
    let b_files = recorded_files(&b);
    let dep_files = dependency_files(&a);
    let build_before = files_under(&a.shared_build_dir());

    remove_worktree(&repo, &repo.b);
    let out = sb.tool(&sb.root, ["prune"]).success();
    assert!(bytes_freed(&out) > 0, "{out}");

    let deleted: BTreeSet<PathBuf> = build_before
        .difference(&files_under(&a.shared_build_dir()))
        .cloned()
        .collect();
    assert_eq!(deleted, b_files);
    assert!(!b.dir.exists());
    assert_all_exist(&a_files);
    assert_all_exist(&dep_files);
    assert_fresh(sb, &repo.a);

    let out = sb.tool(&sb.root, ["prune"]).success();
    assert!(says(&out, "nothing to prune"), "{out}");
}

#[test]
fn prune_leaves_live_worktrees_and_unknown_entries_alone() {
    let repo = FakeRepo::new("prune-alive");
    let sb = &repo.sandbox;
    sb.tool(&repo.a, ["build"]).success();
    sb.tool(&repo.b, ["build"]).success();
    let a = entry_for(&sb.cache, &repo.a);
    write(
        &a.repo_dir()
            .join("wt")
            .join("0123456789abcdef")
            .join("units"),
        "",
    );
    write(&sb.cache.join("stray-file"), "");
    write(&sb.cache.join("stray-folder").join("file"), "");
    let before = files_under(&sb.cache);

    let out = sb.tool(&sb.root, ["prune"]).success();
    assert!(says(&out, "nothing to prune"), "{out}");
    assert_eq!(files_under(&sb.cache), before);
}

#[test]
fn prune_removes_a_repo_with_no_worktree_left() {
    let repo = FakeRepo::new("prune-repo");
    let sb = &repo.sandbox;
    sb.tool(&repo.a, ["build"]).success();
    sb.tool(&repo.b, ["build"]).success();
    let other = sb.root.join("other");
    write_plain_package(&other, "other");
    sb.git(&other, &["init", "-q"]);
    sb.git(&other, &["add", "-A"]);
    sb.git(&other, &["commit", "-q", "-m", "init"]);
    sb.tool(&other, ["build"]).success();
    let doomed = entry_for(&sb.cache, &repo.a).repo_dir().to_path_buf();
    let live = entry_for(&sb.cache, &other).repo_dir().to_path_buf();
    let live_before = files_under(&live);

    fs::remove_dir_all(&repo.b).unwrap();
    fs::remove_dir_all(&repo.a).unwrap();
    sb.tool(&sb.root, ["prune"]).success();

    assert!(!doomed.exists(), "{} is still there", doomed.display());
    assert_eq!(files_under(&live), live_before);
}

#[test]
fn odd_records_delete_nothing_they_do_not_own() {
    let repo = built_repo("cleanup-safety");
    let sb = &repo.sandbox;
    let a = entry_for(&sb.cache, &repo.a);
    let b = entry_for(&sb.cache, &repo.b);
    let build = a.shared_build_dir();
    let extra = "-0123456789abcdef";
    let victim = format!("libvictim{extra}.rlib");
    let scratch = sb.root.join("scratch");
    // Reached from a record as `build/../outside`.
    let escaped = a.repo_dir().join("outside");
    let survivors = BTreeSet::from([scratch.join(&victim), escaped.join(&victim)]);
    for file in &survivors {
        write(file, "");
    }
    let dep_files = dependency_files(&a);
    let deps = build.join("debug").join("deps");
    let lines = [
        format!("victim\t{extra}\t{}\t", scratch.display()),
        format!(
            "victim\t{extra}\t{}\t",
            build.join("..").join("outside").display()
        ),
        // The folder containing this OUT_DIR is the build dir itself.
        format!(
            "victim\t{extra}\t{}\t{}",
            deps.display(),
            build.join("out").display()
        ),
        // Matching on the name alone would take the dependency's files.
        format!("{DEP}\t\t{}\t", deps.display()),
        // A wiped build dir must not make the command fail.
        format!(
            "victim\t{extra}\t{}\t{}",
            build.join("gone").display(),
            build.join("gone-run").join("out").display()
        ),
    ]
    .map(|line| line + "\n")
    .concat();
    for entry in [&a, &b] {
        let mut units = fs::read_to_string(entry.units_file()).unwrap();
        units.push_str(&lines);
        write(&entry.units_file(), &units);
    }

    remove_worktree(&repo, &repo.b);
    sb.tool(&sb.root, ["prune"]).success();
    assert!(!b.dir.exists());
    assert_all_exist(&survivors);
    assert_all_exist(&dep_files);

    sb.tool(&repo.a, ["clean"]).success();
    assert_all_exist(&survivors);
    assert_all_exist(&dep_files);
}

#[cfg(unix)]
#[test]
fn prune_deletes_links_in_a_dead_worktrees_folders_but_not_their_targets() {
    let repo = built_repo("prune-link");
    let sb = &repo.sandbox;
    let b = entry_for(&sb.cache, &repo.b);
    let out_dir = units(&b)
        .into_iter()
        .find(|unit| !unit.out_dir_env.is_empty())
        .expect("the build script's unit records its OUT_DIR")
        .out_dir_env;
    let link = Path::new(&out_dir).parent().unwrap().join("link");
    let target = sb.root.join("linked");
    let kept = target.join("kept");
    write(&kept, "");
    std::os::unix::fs::symlink(&target, &link).unwrap();

    remove_worktree(&repo, &repo.b);
    sb.tool(&sb.root, ["prune"]).success();

    assert!(kept.exists(), "the link was followed");
    assert!(
        fs::symlink_metadata(&link).is_err(),
        "the link is still there"
    );
}

#[test]
fn prune_leaves_user_folders_in_a_misconfigured_root_alone() {
    let sb = Sandbox::new("prune-misconfigured");
    let user = sb.cache.join("projects");
    let lookalike = sb.cache.join("app-0123456789abcdef");
    for dir in [&user, &lookalike] {
        fs::create_dir_all(dir.join("wt")).unwrap();
        write(&dir.join("notes.txt"), "");
    }
    fs::create_dir_all(user.join("build")).unwrap();
    let before = files_under(&sb.cache);

    sb.tool(&sb.root, ["prune"]).success();

    assert_eq!(files_under(&sb.cache), before);
    for dir in [user.join("wt"), user.join("build"), lookalike.join("wt")] {
        assert!(dir.is_dir(), "{} was deleted", dir.display());
    }
}

#[cfg(unix)]
#[test]
fn prune_keeps_the_path_file_of_a_worktree_it_could_not_empty() {
    use std::os::unix::fs::PermissionsExt;

    let sb = Sandbox::new("prune-stranded");
    let repo_dir = sb.cache.join("app-0123456789abcdef");
    fs::create_dir_all(repo_dir.join("build")).unwrap();
    let wt = repo_dir.join("wt").join("fedcba9876543210");
    write(&wt.join("path"), sb.root.join("removed").to_str().unwrap());
    write(&wt.join("units"), "");
    let stuck = wt.join("stuck");
    write(&stuck.join("file"), "");
    let set_mode = |mode| fs::set_permissions(&stuck, fs::Permissions::from_mode(mode)).unwrap();
    set_mode(0o555);
    // Root ignores permissions, so the failing deletion can't be forced.
    if fs::write(stuck.join("probe"), "").is_ok() {
        set_mode(0o755);
        return;
    }

    // The outcome is not checked: the spec doesn't say how a failed deletion is reported.
    sb.tool(&sb.root, ["prune"]);
    let path_kept = wt.join("path").exists();
    // Restored before asserting so a failure doesn't leave a folder the next run can't wipe.
    set_mode(0o755);
    // Without `path` the leftover would look mid-creation and never be pruned.
    assert!(path_kept, "the stranded worktree lost its path file");

    sb.tool(&sb.root, ["prune"]).success();
    assert!(!wt.exists(), "{} is still there", wt.display());
}
