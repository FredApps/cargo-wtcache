//! Helpers shared by the test files (not part of the public API).
#![allow(dead_code)]

use std::ffi::OsString;
use std::path::PathBuf;

/// `["a", "b"]` -> `vec![OsString::from("a"), OsString::from("b")]`.
pub fn os(args: &[&str]) -> Vec<OsString> {
    args.iter().map(OsString::from).collect()
}

/// A fake environment holding only `vars`; every other variable is unset.
pub fn env(vars: &[(&str, &str)]) -> impl Fn(&str) -> Option<OsString> + use<> {
    let vars: Vec<(String, OsString)> = vars
        .iter()
        .map(|(k, v)| (k.to_string(), OsString::from(v)))
        .collect();
    move |name| vars.iter().find(|(k, _)| k == name).map(|(_, v)| v.clone())
}

/// A fresh, empty directory under cargo's per-target tmp dir, unique per `name`.
pub fn scratch_dir(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}
