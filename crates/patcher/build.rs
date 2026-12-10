//! Collects the licence notices of the Rust crates linked into the patcher.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::{env, fs};

use serde_json::Value;

const LICENCE_FILE_PREFIXES: [&str; 6] = [
    "LICENSE",
    "LICENCE",
    "COPYING",
    "COPYRIGHT",
    "NOTICE",
    "UNLICENSE",
];

fn main() {
    let manifest_dir = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("set by cargo"));
    let lock = manifest_dir.join("../../Cargo.lock");
    println!("cargo::rerun-if-changed={}", lock.display());
    let metadata = metadata(&manifest_dir.join("Cargo.toml"));

    // Crates sharing a notice word for word share one section.
    let mut notices: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for package in linked_crates(&metadata) {
        let name = format!("{} {}", text(package, "name"), text(package, "version"));
        let dir = Path::new(text(package, "manifest_path"))
            .parent()
            .expect("a manifest path has a folder");
        let files = licence_files(dir);
        if files.is_empty() {
            let licence = package["license"].as_str().unwrap_or("no licence stated");
            let notice = format!("Licensed {licence}. The crate ships no licence file.");
            notices.entry(notice).or_default().insert(name);
            continue;
        }
        for file in files {
            let notice = fs::read(&file).expect("reading a crate's licence file");
            let notice = String::from_utf8_lossy(&notice).trim_end().to_owned();
            notices.entry(notice).or_default().insert(name.clone());
        }
    }

    let mut out = String::new();
    for (notice, crates) in &notices {
        let crates: Vec<&str> = crates.iter().map(String::as_str).collect();
        out.push_str("==== Rust crates: ");
        out.push_str(&crates.join(", "));
        out.push_str(" ====\n\n");
        out.push_str(notice);
        out.push_str("\n\n");
    }
    let out_dir = PathBuf::from(env::var_os("OUT_DIR").expect("set by cargo"));
    fs::write(out_dir.join("rust_licenses.txt"), out).expect("writing the crate notices");
}

fn metadata(manifest: &Path) -> Value {
    let cargo = env::var_os("CARGO").expect("set by cargo");
    let target = env::var("TARGET").expect("set by cargo");
    let output = Command::new(cargo)
        .args(["metadata", "--format-version", "1", "--offline", "--locked"])
        .args(["--filter-platform", &target, "--manifest-path"])
        .arg(manifest)
        .output()
        .expect("running cargo metadata");
    assert!(
        output.status.success(),
        "cargo metadata failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).expect("cargo metadata prints JSON")
}

/// The non-workspace packages the patcher links: its normal dependencies, transitively, without
/// proc macros, which run only at compile time.
fn linked_crates(metadata: &Value) -> Vec<&Value> {
    let packages: BTreeMap<&str, &Value> = list(metadata, "packages")
        .iter()
        .map(|package| (text(package, "id"), package))
        .collect();
    let nodes: BTreeMap<&str, &Value> = list(&metadata["resolve"], "nodes")
        .iter()
        .map(|node| (text(node, "id"), node))
        .collect();
    let workspace: BTreeSet<&str> = list(metadata, "workspace_members")
        .iter()
        .filter_map(Value::as_str)
        .collect();

    let mut linked = Vec::new();
    let mut seen = BTreeSet::new();
    let mut pending = vec![text(&metadata["resolve"], "root")];
    while let Some(id) = pending.pop() {
        if !seen.insert(id) {
            continue;
        }
        let package = packages[id];
        let proc_macro = list(package, "targets").iter().any(|target| {
            list(target, "kind")
                .iter()
                .any(|kind| kind.as_str() == Some("proc-macro"))
        });
        if proc_macro {
            continue;
        }
        if !workspace.contains(id) {
            linked.push(package);
        }
        for dependency in list(nodes[id], "deps") {
            let normal = list(dependency, "dep_kinds")
                .iter()
                .any(|kind| kind["kind"].is_null());
            if normal {
                pending.push(text(dependency, "pkg"));
            }
        }
    }
    linked
}

fn licence_files(dir: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = fs::read_dir(dir)
        .expect("listing a crate's folder")
        .map(|entry| entry.expect("listing a crate's folder").path())
        .filter(|path| {
            path.is_file()
                && path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| {
                        let name = name.to_ascii_uppercase();
                        LICENCE_FILE_PREFIXES
                            .iter()
                            .any(|prefix| name.starts_with(prefix))
                    })
        })
        .collect();
    files.sort();
    files
}

fn list<'a>(value: &'a Value, key: &str) -> &'a [Value] {
    value[key].as_array().map_or(&[], Vec::as_slice)
}

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key]
        .as_str()
        .unwrap_or_else(|| panic!("cargo metadata lacks {key}"))
}
