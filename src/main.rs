//! Command-line entry point for `cargo fmtoml`.

use std::env;
use std::fs;
use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use rust_fmtoml::config::{self, ManifestInfo};
use rust_fmtoml::format_with_warnings;

const HELP: &str = "\
cargo-fmtoml - format TOML with whole-table key alignment

Usage:
    cargo fmtoml [options] [path...]

Without arguments, only ./Cargo.toml is formatted.
With --all, every Cargo.toml under the current directory is formatted
(skipping target / .git / node_modules / vendor).
Given a file, only that file is formatted; given a directory, it is walked.

Config:
    tomlfmt.toml is looked up from the current directory upwards, stopping at
    the workspace root. Scopes, each overriding the previous one key by key:

        [global]        every manifest
        [workspace]     the workspace root manifest
        [crates]        every crate in the workspace, root excluded
        [crate.<name>]  one crate, by package name or by relative path

    Inside any scope, `sections` sets the section order and `package = [...]`
    sets the key order within that section.

Options:
    --all             format every Cargo.toml in the workspace
    --check           report only, do not write; exit code 1 if changes are needed
    --diff            print the changes (implies --check)
    --config <path>   use the given config file
    -q, --quiet       only print errors
    -h, --help        show this help
    -V, --version     show the version
";

#[derive(Default)]
struct Args {
    all: bool,
    check: bool,
    diff: bool,
    quiet: bool,
    help: bool,
    version: bool,
    config: Option<PathBuf>,
    paths: Vec<PathBuf>,
}

fn parse_args(argv: &[String]) -> Result<Args, String> {
    let mut a = Args::default();
    let mut it = argv.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--all" => a.all = true,
            "--check" => a.check = true,
            "--diff" => {
                a.diff = true;
                a.check = true;
            }
            "-q" | "--quiet" => a.quiet = true,
            "-h" | "--help" => a.help = true,
            "-V" | "--version" => a.version = true,
            "--config" => {
                let p = it.next().ok_or("--config requires a value")?;
                a.config = Some(PathBuf::from(p));
            }
            s if s.starts_with('-') && s.len() > 1 => {
                return Err(format!("unknown option: {s}"));
            }
            s => a.paths.push(PathBuf::from(s)),
        }
    }
    Ok(a)
}

fn main() -> ExitCode {
    let mut argv: Vec<String> = env::args().skip(1).collect();
    // `cargo fmtoml` passes the subcommand name as the first argument
    if argv.first().is_some_and(|s| s == "fmtoml") {
        argv.remove(0);
    }

    let args = match parse_args(&argv) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("error: {e}\n\n{HELP}");
            return ExitCode::from(2);
        }
    };
    if args.help {
        print!("{HELP}");
        return ExitCode::SUCCESS;
    }
    if args.version {
        println!("cargo-fmtoml {}", env!("CARGO_PKG_VERSION"));
        return ExitCode::SUCCESS;
    }

    let files = match collect_files(&args) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("error: failed to collect files: {e}");
            return ExitCode::from(2);
        }
    };
    if files.is_empty() {
        if !args.quiet {
            eprintln!("no Cargo.toml found");
        }
        return ExitCode::SUCCESS;
    }

    // One config for the whole run: which scope applies is decided per manifest
    let cwd = env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let loaded = match &args.config {
        Some(p) => {
            let l = config::load_file(p, &cwd);
            if let Some(e) = &l.error {
                eprintln!("error: {e}");
                return ExitCode::from(2);
            }
            l
        }
        None => config::discover(&cwd),
    };
    if let Some(e) = &loaded.error
        && !args.quiet
    {
        eprintln!("warning: {e}");
    }

    let color = std::io::stdout().is_terminal();
    let mut changed = 0usize;
    let mut failed = 0usize;

    for file in &files {
        let src = match fs::read_to_string(file) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("error: failed to read {}: {e}", file.display());
                failed += 1;
                continue;
            }
        };

        let (package, has_workspace) = config::manifest_info(&src);
        // `absolute` keeps the path in the same form as the workspace root
        // (`canonicalize` adds a `\\?\` prefix on Windows, which breaks the
        // parent comparison and with it the root/crate distinction).
        let abs = std::path::absolute(file).unwrap_or_else(|_| cwd.join(file));
        let info = ManifestInfo {
            rel_dir: config::rel_dir(&abs, &loaded.base),
            package,
            is_workspace_root: has_workspace && abs.parent() == Some(loaded.base.as_path()),
        };
        let opt = loaded.config.options_for(&info);

        let (out, warnings) = match format_with_warnings(&src, &opt) {
            Ok(v) => v,
            Err(e) => {
                eprintln!("error: failed to parse {}: {e}", file.display());
                failed += 1;
                continue;
            }
        };

        // Notices are informational: they never change the exit code
        if !args.quiet {
            for w in &warnings {
                eprintln!("warning: {}: {w}", file.display());
            }
        }

        if out == src {
            continue;
        }
        changed += 1;

        if args.diff {
            print_diff(file, &src, &out, color);
        } else if !args.quiet {
            let verb = if args.check {
                "would reformat"
            } else {
                "reformatted"
            };
            println!("{verb}: {}", file.display());
        }

        if !args.check
            && let Err(e) = fs::write(file, &out)
        {
            eprintln!("error: failed to write {}: {e}", file.display());
            failed += 1;
        }
    }

    if failed > 0 {
        return ExitCode::from(2);
    }
    if args.check && changed > 0 {
        if !args.quiet {
            eprintln!("\n{changed} file(s) need formatting");
        }
        return ExitCode::from(1);
    }
    if !args.quiet && !args.diff && !args.check && changed > 0 {
        println!("formatted {changed} file(s)");
    }
    ExitCode::SUCCESS
}

fn collect_files(args: &Args) -> std::io::Result<Vec<PathBuf>> {
    let mut out = Vec::new();
    if args.paths.is_empty() {
        if args.all {
            // Whole workspace: a single run at the root covers every member
            walk(Path::new("."), &mut out)?;
        } else {
            // Default: only the manifest in the current directory
            let root = Path::new("Cargo.toml");
            if root.is_file() {
                out.push(root.to_path_buf());
            }
        }
    } else {
        for p in &args.paths {
            if p.is_dir() {
                walk(p, &mut out)?;
            } else {
                out.push(p.clone());
            }
        }
    }
    out.sort();
    out.dedup();
    Ok(out)
}

/// Recursively find `Cargo.toml`, skipping build artifacts and VCS directories.
fn walk(dir: &Path, out: &mut Vec<PathBuf>) -> std::io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        let ty = entry.file_type()?;
        if ty.is_dir() {
            if matches!(name.as_ref(), "target" | ".git" | "node_modules" | "vendor") {
                continue;
            }
            walk(&entry.path(), out)?;
        } else if name == "Cargo.toml" {
            out.push(entry.path());
        }
    }
    Ok(())
}

// ---------------------------------------------------------------- diff

#[derive(PartialEq)]
enum Op<'a> {
    Same(&'a str),
    Del(&'a str),
    Ins(&'a str),
}

fn diff_ops<'a>(a: &[&'a str], b: &[&'a str]) -> Vec<Op<'a>> {
    let (n, m) = (a.len(), b.len());
    // LCS length table, filled from the back
    let mut dp = vec![vec![0u32; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            dp[i][j] = if a[i] == b[j] {
                dp[i + 1][j + 1] + 1
            } else {
                dp[i + 1][j].max(dp[i][j + 1])
            };
        }
    }
    let mut ops = Vec::new();
    let (mut i, mut j) = (0, 0);
    while i < n && j < m {
        if a[i] == b[j] {
            ops.push(Op::Same(a[i]));
            i += 1;
            j += 1;
        } else if dp[i + 1][j] >= dp[i][j + 1] {
            ops.push(Op::Del(a[i]));
            i += 1;
        } else {
            ops.push(Op::Ins(b[j]));
            j += 1;
        }
    }
    while i < n {
        ops.push(Op::Del(a[i]));
        i += 1;
    }
    while j < m {
        ops.push(Op::Ins(b[j]));
        j += 1;
    }
    ops
}

fn print_diff(path: &Path, old: &str, new: &str, color: bool) {
    const CONTEXT: usize = 3;
    let a: Vec<&str> = old.lines().collect();
    let b: Vec<&str> = new.lines().collect();
    let ops = diff_ops(&a, &b);

    let (red, green, reset) = if color {
        ("\x1b[31m", "\x1b[32m", "\x1b[0m")
    } else {
        ("", "", "")
    };

    println!("--- {}", path.display());
    // Only print changed regions, with CONTEXT lines around each
    let mut shown = vec![false; ops.len()];
    for (i, op) in ops.iter().enumerate() {
        if !matches!(op, Op::Same(_)) {
            let lo = i.saturating_sub(CONTEXT);
            let hi = (i + CONTEXT).min(ops.len() - 1);
            for slot in shown.iter_mut().take(hi + 1).skip(lo) {
                *slot = true;
            }
        }
    }
    let mut gap = false;
    for (i, op) in ops.iter().enumerate() {
        if !shown[i] {
            if !gap {
                println!("...");
                gap = true;
            }
            continue;
        }
        gap = false;
        match op {
            Op::Same(s) => println!(" {s}"),
            Op::Del(s) => {
                println!("{red}-{s}{reset}");
            }
            Op::Ins(s) => {
                println!("{green}+{s}{reset}");
            }
        }
    }
    let _ = std::io::stdout().flush();
}
