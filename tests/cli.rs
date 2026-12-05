//! CLI behaviour: default is the root manifest, `--all` walks the workspace.

use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_cargo-fmtoml")
}

/// Build a workspace tree and return its root.
fn make_ws(name: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("cargo-fmtoml-test-{name}"));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("crates/a")).unwrap();
    fs::create_dir_all(root.join("crates/b")).unwrap();
    fs::create_dir_all(root.join("target/gen")).unwrap();

    fs::write(
        root.join("Cargo.toml"),
        "[workspace]\nmembers = [\"crates/a\",\"crates/b\"]\n",
    )
    .unwrap();
    fs::write(
        root.join("crates/a/Cargo.toml"),
        "[package]\nname=\"a\"\nversion = \"0.1.0\"\n",
    )
    .unwrap();
    fs::write(
        root.join("crates/b/Cargo.toml"),
        "[package]\nname=\"b\"\n",
    )
    .unwrap();
    fs::write(
        root.join("target/gen/Cargo.toml"),
        "[package]\nname=\"skip\"\n",
    )
    .unwrap();
    root
}

/// Without arguments only `./Cargo.toml` is touched; members are left alone.
#[test]
fn default_formats_only_root_manifest() {
    let root = make_ws("root-only");
    let out = Command::new(bin()).current_dir(&root).output().unwrap();
    assert!(out.status.success(), "{out:?}");

    let ws = fs::read_to_string(root.join("Cargo.toml")).unwrap();
    assert!(ws.contains("members = [\"crates/a\", \"crates/b\"]"), "{ws}");

    let a = fs::read_to_string(root.join("crates/a/Cargo.toml")).unwrap();
    assert_eq!(a, "[package]\nname=\"a\"\nversion = \"0.1.0\"\n");
    let b = fs::read_to_string(root.join("crates/b/Cargo.toml")).unwrap();
    assert_eq!(b, "[package]\nname=\"b\"\n");

    let _ = fs::remove_dir_all(&root);
}

/// `--all` recurses over every manifest and still skips `target`.
#[test]
fn all_recurses_and_skips_target() {
    let root = make_ws("recurse");
    let out = Command::new(bin())
        .current_dir(&root)
        .arg("--all")
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");

    let ws = fs::read_to_string(root.join("Cargo.toml")).unwrap();
    assert!(ws.contains("members = [\"crates/a\", \"crates/b\"]"), "{ws}");

    let a = fs::read_to_string(root.join("crates/a/Cargo.toml")).unwrap();
    assert!(a.contains("name    = \"a\""), "{a}");

    // Whatever lives under target must stay byte-for-byte identical
    let skipped = fs::read_to_string(root.join("target/gen/Cargo.toml")).unwrap();
    assert_eq!(skipped, "[package]\nname=\"skip\"\n");

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn check_exits_one_when_changes_needed() {
    let root = make_ws("check");
    let code = |extra: &[&str]| {
        Command::new(bin())
            .current_dir(&root)
            .args(extra)
            .output()
            .unwrap()
            .status
            .code()
            .unwrap()
    };

    assert_eq!(code(&["--check"]), 1, "should exit 1 when changes are needed");
    assert_eq!(code(&[]), 0, "writing should succeed");
    assert_eq!(code(&["--check"]), 0, "should exit 0 once formatted");

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn explicit_file_is_not_a_directory_walk() {
    let root = make_ws("single");
    let out = Command::new(bin())
        .current_dir(&root)
        .arg("crates/b/Cargo.toml")
        .output()
        .unwrap();
    assert!(out.status.success());

    // Only the named file is processed; the root manifest is untouched
    let ws = fs::read_to_string(root.join("Cargo.toml")).unwrap();
    assert_eq!(ws, "[workspace]\nmembers = [\"crates/a\",\"crates/b\"]\n");

    let _ = fs::remove_dir_all(&root);
}

/// `tomlfmt.toml` in the project root supplies the options.
#[test]
fn project_root_config_is_applied() {
    let root = make_ws("root-config");
    fs::write(root.join("tomlfmt.toml"), "[format]\nsort_keys = true\n").unwrap();
    fs::write(
        root.join("Cargo.toml"),
        "[package]\nversion = \"0.1.0\"\nname=\"x\"\n",
    )
    .unwrap();

    let out = Command::new(bin()).current_dir(&root).output().unwrap();
    assert!(out.status.success(), "{out:?}");

    // sort_keys from tomlfmt.toml reordered the keys
    let ws = fs::read_to_string(root.join("Cargo.toml")).unwrap();
    assert_eq!(ws, "[package]\nname    = \"x\"\nversion = \"0.1.0\"\n");

    let _ = fs::remove_dir_all(&root);
}

/// `[order] sections` decides the section order.
#[test]
fn section_order_from_config_is_applied() {
    let root = make_ws("order");
    fs::write(
        root.join("tomlfmt.toml"),
        "[order]\nsections = [\"features\", \"package\"]\n",
    )
    .unwrap();
    fs::write(
        root.join("Cargo.toml"),
        "[package]\nname = \"x\"\n\n[features]\ndefault = []\n",
    )
    .unwrap();

    let out = Command::new(bin()).current_dir(&root).output().unwrap();
    assert!(out.status.success(), "{out:?}");

    let ws = fs::read_to_string(root.join("Cargo.toml")).unwrap();
    assert_eq!(
        ws,
        "[features]\ndefault = []\n\n[package]\nname = \"x\"\n"
    );

    let _ = fs::remove_dir_all(&root);
}

/// `[workspace]` and `[crates]` are kept apart: the root never inherits the
/// crate rules, and a member never inherits the workspace ones.
#[test]
fn scopes_apply_per_manifest() {
    let root = make_ws("scopes");
    fs::write(
        root.join("tomlfmt.toml"),
        "[workspace]\nsort_keys = false\n\n[crates]\nsort_keys = true\n",
    )
    .unwrap();
    fs::write(
        root.join("Cargo.toml"),
        "[package]\nversion = \"0.1.0\"\nname = \"x\"\n\n[workspace]\nmembers = [\"crates/a\"]\n",
    )
    .unwrap();

    let out = Command::new(bin())
        .current_dir(&root)
        .arg("--all")
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");

    // Root: not sorted (workspace scope)
    let ws = fs::read_to_string(root.join("Cargo.toml")).unwrap();
    assert!(ws.contains("version = \"0.1.0\"\nname"), "{ws}");

    // Member: sorted (crates scope)
    let a = fs::read_to_string(root.join("crates/a/Cargo.toml")).unwrap();
    assert!(a.contains("name    = \"a\"\nversion"), "{a}");

    let _ = fs::remove_dir_all(&root);
}

/// `[crate.<name>]` overrides `[crates]` for one manifest only.
#[test]
fn single_crate_override_wins() {
    let root = make_ws("crate-override");
    fs::write(
        root.join("tomlfmt.toml"),
        "[crates]\nsort_keys = true\n\n[crate.b]\nsort_keys = false\n",
    )
    .unwrap();

    let out = Command::new(bin())
        .current_dir(&root)
        .arg("--all")
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");

    let a = fs::read_to_string(root.join("crates/a/Cargo.toml")).unwrap();
    assert!(a.contains("name    = \"a\"\nversion"), "{a}");

    let b = fs::read_to_string(root.join("crates/b/Cargo.toml")).unwrap();
    assert_eq!(b, "[package]\nname = \"b\"\n", "b keeps its own order");

    let _ = fs::remove_dir_all(&root);
}

/// Running inside a member still finds the workspace config above it.
#[test]
fn config_is_found_upwards() {
    let root = make_ws("upward");
    fs::write(
        root.join("tomlfmt.toml"),
        "[crates]\nsort_keys = true\n",
    )
    .unwrap();

    let out = Command::new(bin())
        .current_dir(root.join("crates/a"))
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");

    let a = fs::read_to_string(root.join("crates/a/Cargo.toml")).unwrap();
    assert!(a.contains("name    = \"a\"\nversion"), "{a}");

    let _ = fs::remove_dir_all(&root);
}

/// `package = [...]` fixes the key order inside a section, and keys outside the
/// list are reported without failing `--check`.
#[test]
fn section_key_order_from_config() {
    let root = make_ws("key-order");
    fs::write(
        root.join("tomlfmt.toml"),
        "[workspace]\nsections = [\"package\"]\npackage = [\"name\", \"version\"]\n",
    )
    .unwrap();
    fs::write(
        root.join("Cargo.toml"),
        "[workspace]\nmembers = [\"crates/a\"]\n\n[package]\npublish = false\nversion = \"0.1.0\"\nname = \"x\"\n",
    )
    .unwrap();

    let out = Command::new(bin()).current_dir(&root).output().unwrap();
    assert!(out.status.success(), "{out:?}");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("key `publish` in [package]"), "{stderr}");

    let ws = fs::read_to_string(root.join("Cargo.toml")).unwrap();
    assert_eq!(
        ws,
        "[package]\nname    = \"x\"\nversion = \"0.1.0\"\npublish = false\n\n[workspace]\nmembers = [\"crates/a\"]\n"
    );

    let _ = fs::remove_dir_all(&root);
}

/// An unknown section is reported on stderr but does not fail `--check`.
#[test]
fn unknown_section_warns_without_failing() {
    let root = make_ws("warn");
    fs::write(
        root.join("Cargo.toml"),
        "[odd]\nx = 1\n\n[package]\nname = \"x\"\n",
    )
    .unwrap();

    // First run rewrites the file and reports the section
    let out = Command::new(bin()).current_dir(&root).output().unwrap();
    assert!(out.status.success(), "{out:?}");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("section [odd] is not in the configured order"),
        "{stderr}"
    );

    // The warning survives on a clean run, and --check still exits 0
    let check = Command::new(bin())
        .current_dir(&root)
        .arg("--check")
        .output()
        .unwrap();
    assert_eq!(check.status.code(), Some(0), "{check:?}");
    let stderr = String::from_utf8_lossy(&check.stderr);
    assert!(stderr.contains("section [odd]"), "{stderr}");

    // --quiet silences it
    let quiet = Command::new(bin())
        .current_dir(&root)
        .args(["--check", "--quiet"])
        .output()
        .unwrap();
    assert_eq!(quiet.status.code(), Some(0));
    assert!(quiet.stderr.is_empty(), "{:?}", quiet.stderr);

    let _ = fs::remove_dir_all(&root);
}
