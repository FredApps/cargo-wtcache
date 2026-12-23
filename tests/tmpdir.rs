mod harness;

use harness::*;
use std::path::{Path, PathBuf};

const TMPDIR_TEST: &str = "tmpdir";
// Cargo sets `CARGO_TARGET_TMPDIR` only while compiling, so the test reads it with `env!`.
const TMPDIR_TEST_SOURCE: &str = r#"#[test]
fn print_tmpdir() {
    println!("TMPDIR={}", env!("CARGO_TARGET_TMPDIR"));
}
"#;

fn add_tmpdir_test(worktree: &Path) {
    write(
        &worktree
            .join(MEMBER)
            .join("tests")
            .join(format!("{TMPDIR_TEST}.rs")),
        TMPDIR_TEST_SOURCE,
    );
}

fn test_tmpdir(sb: &Sandbox, worktree: &Path, verbose: bool) -> (PathBuf, Outcome) {
    let mut args = vec!["test"];
    if verbose {
        args.push("-v");
    }
    args.extend(["--test", TMPDIR_TEST, "--", "--nocapture"]);
    let out = sb.tool(worktree, args).success();
    let line = out
        .stdout
        .lines()
        .find_map(|line| line.strip_prefix("TMPDIR="))
        .unwrap_or_else(|| panic!("the test printed no TMPDIR\n{out}"));
    (PathBuf::from(line), out)
}

#[test]
fn each_worktree_gets_its_own_target_tmpdir_and_stays_fresh() {
    let repo = FakeRepo::new("tmpdir");
    let sb = &repo.sandbox;
    add_tmpdir_test(&repo.a);
    add_tmpdir_test(&repo.b);

    let (tmp_a, _) = test_tmpdir(sb, &repo.a, false);
    let (tmp_b, _) = test_tmpdir(sb, &repo.b, false);

    let entry_a = entry_for(&sb.cache, &repo.a);
    let entry_b = entry_for(&sb.cache, &repo.b);
    assert!(tmp_a.is_dir(), "{}", tmp_a.display());
    assert!(tmp_b.is_dir(), "{}", tmp_b.display());
    assert!(same_path(&tmp_a, &entry_a.tmp_dir()), "{}", tmp_a.display());
    assert!(same_path(&tmp_b, &entry_b.tmp_dir()), "{}", tmp_b.display());

    let (again, out) = test_tmpdir(sb, &repo.a, true);
    assert!(fresh(&out.stderr, MEMBER), "{out}");
    assert!(!compiled(&out.stderr, MEMBER), "{out}");
    assert_eq!(again, tmp_a);
}
