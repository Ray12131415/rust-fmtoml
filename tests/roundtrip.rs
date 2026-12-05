//! Semantic invariant: formatting only touches whitespace, so the parsed value
//! must be identical before and after.

use cargo_fmtoml::{format_str, Options};

fn assert_preserves(src: &str) {
    let opt = Options::default();
    let out = format_str(src, &opt).expect("parse failed");

    let before: toml::Value = toml::from_str(src).expect("input is valid toml");
    let after: toml::Value = toml::from_str(&out)
        .unwrap_or_else(|e| panic!("formatted output is invalid toml: {e}\n---\n{out}"));

    assert_eq!(before, after, "semantics changed:\n--- output ---\n{out}");

    // Idempotence
    let again = format_str(&out, &opt).expect("reparse failed");
    assert_eq!(
        out, again,
        "not idempotent:\n--- first ---\n{out}\n--- second ---\n{again}"
    );
}

#[test]
fn realistic_manifest() {
    assert_preserves(
        r#"
[package]
name = "demo"
version = "0.1.0"
edition = "2024"
description = "a description with # and = in it"
readme = "README.md"

[workspace]
members = ["crates/a", "crates/b"]

[dependencies]
serde = { version = "1", features = ["derive"] }
tokio = { version = "1", features = [
    "rt-multi-thread",
    "macros",
    "net",
    "io-util",
    "sync",
    "time",
    "signal",
    "fs",
    "process",
    "parking_lot",
] }
anyhow = "1"

[dev-dependencies]
criterion = { version = "0.5", features = ["html_reports"] }

[target.'cfg(unix)'.dependencies]
libc = "0.2"

[[bin]]
name = "demo"
path = "src/main.rs"

[features]
default = ["extra"]
extra = ["dep:tokio"]
"#,
    );
}

#[test]
fn comments_and_strings() {
    assert_preserves(
        r#"
# file level comment
[a]
# above an entry
s = "a # sign inside a string"
arr = ["x", # element comment
       "y"]
ml = """
key = "not a real key"
"""
lit = 'raw # string'
empty = []
inline = { a = { b = 1 }, c = [1, 2] }
"#,
    );
}

#[test]
fn escapes_and_numbers() {
    assert_preserves(
        r#"
[a]
esc = "tab\tnewline\nquote\""
uni = "unicode ✓ emoji 🎉"
f = 1.5e10
i = -42
h = 0xDEAD_BEEF
d = 2024-01-02T03:04:05Z
b = true
"#,
    );
}
