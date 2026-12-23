mod harness;

use harness::*;
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

const BUILD_SCRIPT_CRATE: &str = "build_script_build";
const MARKER: &str = "build-script-ran";
const BUILD_SCRIPT: &str = r#"fn main() {
    let out_dir = std::env::var_os("OUT_DIR").unwrap();
    std::fs::write(std::path::Path::new(&out_dir).join("build-script-ran"), "").unwrap();
}
"#;

fn add_build_script(worktree: &Path) {
    write(&worktree.join(MEMBER).join("build.rs"), BUILD_SCRIPT);
}

#[derive(Debug)]
struct Unit {
    name: String,
    extra_filename: String,
    out_dir: String,
    out_dir_env: String,
}

fn units(entry: &Entry) -> Vec<Unit> {
    let path = entry.units_file();
    let contents = fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    assert!(contents.ends_with('\n'), "{contents:?}");
    contents
        .lines()
        .map(|line| {
            let fields: Vec<&str> = line.split('\t').collect();
            let [name, extra_filename, out_dir, out_dir_env] = fields[..] else {
                panic!("not 4 tab-separated fields: {line:?}");
            };
            Unit {
                name: name.to_owned(),
                extra_filename: extra_filename.to_owned(),
                out_dir: out_dir.to_owned(),
                out_dir_env: out_dir_env.to_owned(),
            }
        })
        .collect()
}

fn names(units: &[Unit]) -> BTreeSet<&str> {
    units.iter().map(|unit| unit.name.as_str()).collect()
}

fn inside(path: &Path, dir: &Path) -> bool {
    let canonical =
        |p: &Path| fs::canonicalize(p).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
    canonical(path).starts_with(canonical(dir))
}

fn assert_no_dependency_recorded(entry: &Entry) {
    let all = units(entry);
    assert!(
        all.iter().all(|unit| unit.name != DEP),
        "dependencies are shared and must not be recorded: {all:#?}"
    );
}

fn assert_outputs_are_in_the_shared_build_dir(entry: &Entry, units: &[Unit]) {
    let build_dir = entry.shared_build_dir();
    for unit in units {
        let out_dir = PathBuf::from(&unit.out_dir);
        assert!(inside(&out_dir, &build_dir), "{unit:#?}");
        let stem = format!("{}{}", unit.name, unit.extra_filename);
        let has_output = fs::read_dir(&out_dir)
            .unwrap()
            .any(|e| e.unwrap().file_name().to_string_lossy().contains(&stem));
        assert!(
            has_output,
            "no file containing {stem} in {}",
            out_dir.display()
        );
    }
}

fn incremental_dirs(dir: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            if path.file_name().unwrap() == "incremental" {
                found.push(path.clone());
            }
            found.extend(incremental_dirs(&path));
        }
    }
    found
}

fn assert_incremental_data_is_the_worktrees_own(entry: &Entry) {
    assert!(
        has_files(&entry.incremental_dir()),
        "{} holds no incremental data",
        entry.incremental_dir().display()
    );
    let shared = incremental_dirs(&entry.shared_build_dir());
    // The path dependency is still built incrementally in the shared build dir, so finding no
    // folder there means this check looks in the wrong place.
    assert!(
        !shared.is_empty(),
        "no incremental folder in the shared build dir"
    );
    for dir in shared {
        for item in fs::read_dir(&dir).unwrap() {
            let name = item.unwrap().file_name().to_string_lossy().into_owned();
            assert!(
                !name.starts_with(&format!("{MEMBER}-"))
                    && !name.starts_with(&format!("{BUILD_SCRIPT_CRATE}-")),
                "member incremental data {name} in {}",
                dir.display()
            );
        }
    }
}

#[test]
fn build_records_the_members_crates_and_no_dependency() {
    let repo = FakeRepo::new("records-units");
    let sb = &repo.sandbox;
    add_build_script(&repo.a);

    sb.tool(&repo.a, ["build"]).success();

    let entry = entry_for(&sb.cache, &repo.a);
    assert_no_dependency_recorded(&entry);
    let recorded = units(&entry);
    assert_eq!(
        names(&recorded),
        BTreeSet::from([MEMBER, BUILD_SCRIPT_CRATE]),
        "{recorded:#?}"
    );
    let member_builds: BTreeSet<_> = recorded
        .iter()
        .filter(|unit| unit.name == MEMBER)
        .map(|unit| &unit.extra_filename)
        .collect();
    assert!(
        member_builds.len() >= 2,
        "the member's lib and bin must both be recorded: {recorded:#?}"
    );
    assert_outputs_are_in_the_shared_build_dir(&entry, &recorded);
}

#[test]
fn build_script_output_dir_is_recorded() {
    let repo = FakeRepo::new("records-out-dir");
    let sb = &repo.sandbox;
    add_build_script(&repo.a);

    sb.tool(&repo.a, ["build"]).success();

    let entry = entry_for(&sb.cache, &repo.a);
    let member_units: Vec<Unit> = units(&entry)
        .into_iter()
        .filter(|unit| unit.name == MEMBER)
        .collect();
    assert!(!member_units.is_empty());
    for unit in &member_units {
        assert!(!unit.out_dir_env.is_empty(), "{unit:#?}");
        let out_dir = PathBuf::from(&unit.out_dir_env);
        assert!(inside(&out_dir, &entry.shared_build_dir()), "{unit:#?}");
        assert!(
            out_dir.join(MARKER).exists(),
            "{} is not the build script's output folder",
            out_dir.display()
        );
    }
}

#[test]
fn incremental_data_lives_in_the_worktrees_own_folder() {
    let repo = FakeRepo::new("records-incremental");
    let sb = &repo.sandbox;
    add_build_script(&repo.a);

    sb.tool(&repo.a, ["build"]).success();
    assert!(repo.run_app(&repo.a).contains(&value_line(VALUE_A)));

    assert_incremental_data_is_the_worktrees_own(&entry_for(&sb.cache, &repo.a));
}

#[test]
fn new_generation_rebuilds_the_members_and_keeps_dependencies_fresh() {
    let repo = FakeRepo::new("records-generation");
    let sb = &repo.sandbox;
    sb.tool(&repo.a, ["build", "-v"]).success();
    let entry = entry_for(&sb.cache, &repo.a);

    write(&entry.generation_file(), "1\n");
    let rebuild = sb.tool(&repo.a, ["build", "-v"]).success();

    assert!(compiled(&rebuild.stderr, MEMBER), "{rebuild}");
    assert!(
        fresh(&rebuild.stderr, DEP) && !compiled(&rebuild.stderr, DEP),
        "{rebuild}"
    );
    let tool = fs::read(TOOL).unwrap();
    for wrapper in [entry.rustc_wrapper_in(1), entry.clippy_wrapper_in(1)] {
        let copy = fs::read(&wrapper).unwrap_or_else(|e| panic!("{}: {e}", wrapper.display()));
        assert!(copy == tool, "{} differs from the tool", wrapper.display());
    }
    assert!(repo.run_app(&repo.a).contains(&value_line(VALUE_A)));
}

#[test]
fn invalid_generation_is_a_clear_error_and_cargo_does_not_run() {
    let repo = FakeRepo::new("records-bad-generation");
    let sb = &repo.sandbox;
    sb.tool(&repo.a, ["build"]).success();
    let entry = entry_for(&sb.cache, &repo.a);
    let target = repo.a.join("target");
    fs::remove_dir_all(&target).unwrap();

    // `+1` would pass `str::parse::<u32>`, so it guards the digits-only rule end to end.
    for contents in ["two\n", "+1\n"] {
        write(&entry.generation_file(), contents);
        let out = sb.tool(&repo.a, ["build"]).failure();

        assert!(out.stderr.contains("cargo-wtcache:"), "{contents:?}\n{out}");
        assert!(out.stderr.contains("generation"), "{contents:?}\n{out}");
        assert!(!target.exists(), "cargo must not run\n{out}");
    }
}

#[test]
fn clippy_records_units_and_redirects_incremental_data() {
    let repo = FakeRepo::new("records-clippy");
    let sb = &repo.sandbox;
    sb.require_clippy();
    add_build_script(&repo.a);

    sb.tool(&repo.a, ["clippy"]).success();

    let entry = entry_for(&sb.cache, &repo.a);
    assert_no_dependency_recorded(&entry);
    let recorded = units(&entry);
    assert_eq!(
        names(&recorded),
        BTreeSet::from([MEMBER, BUILD_SCRIPT_CRATE]),
        "{recorded:#?}"
    );
    assert_outputs_are_in_the_shared_build_dir(&entry, &recorded);
    assert_incremental_data_is_the_worktrees_own(&entry);
}
