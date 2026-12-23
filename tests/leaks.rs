//! Spec section 4: programs started by `run` / `test` inherit none of the tool's settings,
//! so a nested plain `cargo` can't pick up the shared build dir or the wrapper.

mod harness;

use harness::*;
use std::path::Path;

/// The `<name>=<value>` part of each `ENV ` line the member program printed.
fn env_reports(stdout: &str) -> Vec<&str> {
    // libtest may print its own text before ours on the same line.
    stdout
        .lines()
        .filter_map(|line| line.find("ENV ").map(|i| &line[i + "ENV ".len()..]))
        .collect()
}

fn assert_no_cache_settings(stdout: &str, cache: &Path) {
    let reports = env_reports(stdout);
    assert_eq!(
        reports.len(),
        LEAK_VARS.len(),
        "env report missing:\n{stdout}"
    );
    let cache = cache.to_string_lossy();
    for report in reports {
        assert!(!report.contains(cache.as_ref()), "leaked: {report}");
    }
}

#[test]
fn program_started_by_run_sees_no_cache_settings() {
    let repo = FakeRepo::new("leaks-run");
    let sb = &repo.sandbox;

    let out = sb.tool(&repo.a, ["run", "--", "--env"]).success();
    assert_no_cache_settings(&out.stdout, &sb.cache);
    // The tool did run through the cache (not plain cargo).
    entry_for(&sb.cache, &repo.a);
}

#[test]
fn test_started_by_test_sees_no_cache_settings() {
    let repo = FakeRepo::new("leaks-test");
    let sb = &repo.sandbox;

    let out = sb
        .tool(&repo.a, ["test", "--lib", "--", "--nocapture"])
        .success();
    assert_no_cache_settings(&out.stdout, &sb.cache);
    entry_for(&sb.cache, &repo.a);
}
