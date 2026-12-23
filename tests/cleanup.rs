mod common;

use cargo_wtcache::cleanup::{is_dead, matches, may_delete};
use cargo_wtcache::records::UnitRecord;
use common::scratch_dir;
use std::ffi::OsStr;
use std::fs;
use std::path::PathBuf;

fn build_dir() -> PathBuf {
    std::env::temp_dir()
        .join("cache")
        .join("repo")
        .join("build")
}

#[test]
fn paths_inside_the_build_dir_may_be_deleted() {
    let build = build_dir();
    assert!(may_delete(&build.join("debug").join("deps"), &build));
    assert!(may_delete(
        &build
            .join("debug")
            .join("build")
            .join("app-0123456789abcdef"),
        &build
    ));
}

#[test]
fn the_build_dir_itself_and_paths_outside_it_may_not_be_deleted() {
    let build = build_dir();
    let repo = build.parent().unwrap();
    for path in [
        build.clone(),
        repo.to_path_buf(),
        repo.join("wt").join("0123456789abcdef"),
        // Shares the build dir's name as a text prefix only.
        repo.join("build2").join("debug"),
        std::env::temp_dir().join("elsewhere"),
    ] {
        assert!(!may_delete(&path, &build), "{}", path.display());
    }
}

#[test]
fn a_path_with_a_parent_component_may_not_be_deleted() {
    let build = build_dir();
    for path in [
        build.join("..").join("wt"),
        build.join("debug").join("..").join("deps"),
    ] {
        assert!(!may_delete(&path, &build), "{}", path.display());
    }
}

fn record(name: &str, extra_filename: &str) -> UnitRecord {
    UnitRecord {
        name: name.to_owned(),
        extra_filename: extra_filename.to_owned(),
        out_dir: build_dir().join("debug").join("deps"),
        out_dir_env: None,
    }
}

#[test]
fn files_containing_the_name_and_extra_filename_belong_to_the_record() {
    let app = record("app", "-c82f41ec4708e271");
    for name in [
        "libapp-c82f41ec4708e271.rlib",
        "libapp-c82f41ec4708e271.rmeta",
        "app-c82f41ec4708e271.d",
        "app-c82f41ec4708e271",
        "app-c82f41ec4708e271.exe",
        "app-c82f41ec4708e271.pdb",
    ] {
        assert!(matches(&app, OsStr::new(name)), "{name}");
    }
}

#[test]
fn files_of_another_build_do_not_belong_to_the_record() {
    let app = record("app", "-c82f41ec4708e271");
    for name in [
        "libapp-0000000000000000.rlib",
        "app.d",
        "libother-c82f41ec4708e271.rlib",
    ] {
        assert!(!matches(&app, OsStr::new(name)), "{name}");
    }
}

#[test]
fn a_record_without_extra_filename_owns_no_file() {
    let app = record("app", "");
    for name in [
        "app",
        "app.d",
        "libapp.rlib",
        "libapp-c82f41ec4708e271.rlib",
    ] {
        assert!(!matches(&app, OsStr::new(name)), "{name}");
    }
}

#[test]
fn a_worktree_whose_folder_is_gone_is_dead() {
    let dir = scratch_dir("cleanup-dead");
    let wt = dir.join("wt");
    fs::create_dir(&wt).unwrap();
    fs::write(wt.join("path"), dir.join("gone").to_str().unwrap()).unwrap();
    assert!(is_dead(&wt));
}

#[test]
fn a_worktree_whose_folder_exists_is_alive() {
    let dir = scratch_dir("cleanup-alive");
    let wt = dir.join("wt");
    fs::create_dir(&wt).unwrap();
    fs::write(wt.join("path"), dir.to_str().unwrap()).unwrap();
    assert!(!is_dead(&wt));
}

#[test]
fn a_worktree_without_a_path_file_is_left_alone() {
    // It may be mid-creation by a launcher that hasn't written the file yet.
    let wt = scratch_dir("cleanup-no-path");
    assert!(!is_dead(&wt));
}
