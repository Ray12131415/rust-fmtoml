//! Corpus regression: run against the real `Cargo.toml` files in the local
//! cargo registry.
//!
//! Asserts four things: no panic, output is still valid TOML, semantics are
//! unchanged, and formatting is idempotent. Skips itself when no registry source
//! directory is present.

use std::path::{Path, PathBuf};

use rust_fmtoml::{Options, format_str};

fn registry_srcs() -> Vec<PathBuf> {
    let home = match std::env::var_os("CARGO_HOME") {
        Some(h) => PathBuf::from(h),
        None => {
            let u = std::env::var_os("USERPROFILE")
                .or_else(|| std::env::var_os("HOME"))
                .unwrap_or_default();
            PathBuf::from(u).join(".cargo")
        }
    };
    let mut out = Vec::new();
    let Ok(rd) = std::fs::read_dir(home.join("registry").join("src")) else {
        return out;
    };
    for e in rd.flatten() {
        if e.path().is_dir() {
            out.push(e.path());
        }
    }
    out
}

fn collect(dir: &Path, out: &mut Vec<PathBuf>, limit: usize) {
    if out.len() >= limit {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        if out.len() >= limit {
            return;
        }
        let p = e.path();
        let Ok(ft) = e.file_type() else { continue };
        if ft.is_dir() {
            collect(&p, out, limit);
        } else if p.file_name().is_some_and(|n| n == "Cargo.toml") {
            out.push(p);
        }
    }
}

#[test]
fn real_world_manifests() {
    let limit = std::env::var("CORPUS_LIMIT")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(400);

    let mut files = Vec::new();
    for root in registry_srcs() {
        collect(&root, &mut files, limit);
        if files.len() >= limit {
            break;
        }
    }
    if files.is_empty() {
        eprintln!("skipped: no cargo registry source directory found");
        return;
    }

    // Default config, grouped sorting, and one-block sections: every path must hold
    let configs = [
        Options::default(),
        Options {
            sort_keys: true,
            ..Options::default()
        },
        Options {
            sort_keys: true,
            blank_line_groups: false,
            ..Options::default()
        },
    ];
    let mut checked = 0;
    for f in &files {
        let Ok(src) = std::fs::read_to_string(f) else {
            continue;
        };
        let Ok(before) = toml::from_str::<toml::Value>(&src) else {
            continue; // the corpus contains genuinely invalid manifests too
        };
        for opt in &configs {
            let out = match std::panic::catch_unwind(|| format_str(&src, opt)) {
                Ok(Ok(o)) => o,
                Ok(Err(_)) => continue,
                Err(_) => panic!("panicked while formatting {}", f.display()),
            };
            let after: toml::Value = toml::from_str(&out)
                .unwrap_or_else(|e| panic!("{} produced invalid TOML: {e}\n{out}", f.display()));
            assert_eq!(before, after, "{} changed semantics", f.display());

            let again = format_str(&out, opt).expect("output could not be reparsed");
            assert_eq!(
                out,
                again,
                "{} is not idempotent (sort_keys={}, blank_line_groups={})",
                f.display(),
                opt.sort_keys,
                opt.blank_line_groups
            );
            checked += 1;
        }
    }

    eprintln!("corpus checked: {checked} files");
}
