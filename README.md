# cargo-fmtoml

A cargo subcommand that formats `Cargo.toml` with **whole-table key alignment**.

One dependency growing a multiline `features` array is usually enough to knock the
`=` signs out of line with `taplo` / `dprint`. This tool keeps them aligned:

```toml
[dependencies]
serde     = { version = "1", features = ["derive"] }
tokio     = { version = "1", features = [
    "rt-multi-thread",
    "macros",
    "net",
    "io-util",
] }
anyhow    = "1"
thiserror = "2"
```

## Install

```console
$ cargo install rust-fmtoml
```

The binary has to be named `cargo-fmtoml` for cargo to resolve the subcommand.

## Usage

```console
$ cargo fmtoml                      # ./Cargo.toml
$ cargo fmtoml --all                # every manifest in the workspace
$ cargo fmtoml --check              # exit 1 if something would change
$ cargo fmtoml --diff               # show the changes
$ cargo fmtoml crates/a/Cargo.toml  # one file
```

| Option | Meaning |
|---|---|
| `--all` | Walk the whole tree, skipping `target` / `.git` / `node_modules` / `vendor` |
| `--check` | Report only, do not write; exit code 1 when changes are needed |
| `--diff` | Print the changes (implies `--check`) |
| `--config <path>` | Use a specific config file |
| `-q`, `--quiet` | Only print errors |
| `-h`, `--help` | Show help |
| `-V`, `--version` | Show the version |

Exit codes: `0` clean, `1` changes needed (`--check`), `2` error.

## Example

Input, as it is often written by hand:

```toml
[features]
default = ["extra"]

[dependencies]
serde = { version = "1", features = ["derive"] }
tokio = { version = "1", features = ["rt-multi-thread", "macros", "net", "io-util", "sync", "time", "signal", "fs"] }
anyhow = "1"

[package]
name="demo"
version = "0.1.0"          # bump on release
```

After `cargo fmtoml`:

```toml
[package]
name    = "demo"
version = "0.1.0"          # bump on release

[dependencies]
serde  = { version = "1", features = ["derive"] }
tokio  = { version = "1", features = [
    "rt-multi-thread",
    "macros",
    "net",
    "io-util",
    "sync",
    "time",
    "signal",
    "fs",
] }
anyhow = "1"

[features]
default = ["extra"]
```

Sections moved into the canonical order, `=` lined up in one column, the wide
array split, the trailing comment kept in place.

## Configuration

`tomlfmt.toml` is looked up from the working directory upwards, stopping at the
workspace root (the nearest directory whose `Cargo.toml` contains `[workspace]`).
There is no hidden location: `.cargo/tomlfmt.toml` is never read.

The `tomlfmt.toml` in this repository is a complete reference: every key, set to
its default, with a comment saying what it does.

Four scopes, each overriding the previous one **key by key**:

| Scope | Applies to |
|---|---|
| `[global]` | every manifest |
| `[workspace]` | the workspace root manifest |
| `[crates]` | every crate under the workspace, root excluded |
| `[crate.<key>]` | one crate, by package name or by relative path |

```toml
[global]
column_width = 100
sections     = ["package", "lib", "bin", "dependencies", "features"]

[workspace]
sections = ["package", "workspace", "dependencies"]
package  = ["name", "version", "edition", "rust-version", "description",
            "license", "repository", "keywords", "categories", "publish"]

[crates]
sort_keys = true

[crate."crates/parser"]     # by relative path
indent = "  "

[crate.codegen]             # by package name
indent = "\t"
```

Resolution order:

- root manifest: defaults → `[global]` → `[workspace]` → `[crate.<root package>]`
- member crate: defaults → `[global]` → `[crates]` → path rules → name rules

With no workspace anywhere above, the project manifest counts as a crate, so
`[crates]` and `[crate.<name>]` still apply to it.

A name rule can override a path rule for the same manifest; keys the name rule
does not set survive from the path rule. Arrays are **replaced, never
concatenated**, so `sections` in `[crates]` means exactly that list.

`[crate.<key>]` matches `[package].name`. A key containing `/` matches the
directory relative to the workspace root instead, and a bare key also matches the
last path component (`[crate.parser]` finds `crates/parser`).

### Keys

Every scope accepts the same keys:

| Key | Default | Meaning |
|---|---|---|
| `indent` | `"    "` | One indent level |
| `column_width` | `100` | Arrays wider than this are split |
| `align_entries` | `true` | Align `=` within a table |
| `align_comments` | `true` | Align trailing comments |
| `sort_keys` | `false` | Sort entries within a block |
| `array_auto_expand` | `true` | Split arrays that exceed `column_width` |
| `array_auto_collapse` | `true` | Join arrays back when they fit |
| `blank_line_before_table` | `true` | One blank line before each header |
| `blank_line_groups` | `true` | A blank line inside a section starts a new block |
| `trailing_newline` | `true` | End the file with exactly one newline |
| `sections` | see below | Order of top-level sections |
| `<section>` | none | Key order inside that section |

### Section and key order

`sections` fixes the order of top-level sections. Anything not listed is appended
in its original relative order and reported on stderr:

```console
$ cargo fmtoml
warning: Cargo.toml: section [my-thing] is not in the configured order, moved to the end
```

`<section> = [...]` fixes the key order *inside* that section, and works for
tables and for arrays of tables alike:

```toml
[workspace]
sections = ["package", "dependencies"]
package  = ["name", "version", "edition", "description"]
bin      = ["name", "path", "required-features"]
```

Keys outside the list go to the end in their original order, each one reported:

```console
$ cargo fmtoml
warning: Cargo.toml: key `publish` in [package] is not in the configured order, moved to the end
```

An explicit key order wins over `sort_keys`. `sections = []` or `package = []`
switches that particular reordering off. Warnings never change the exit code, and
`--quiet` silences them.

The default section order is the one the cargo book uses:

```
package, lib, bin, example, test, bench, dependencies, dev-dependencies,
build-dependencies, features, lints, target, workspace, profile, patch,
replace, badges
```

### Blank-line groups

A blank line inside a section marks a block. With `sort_keys` on, each block is
sorted on its own and the blocks never move past each other, so hand-written
grouping survives:

```toml
[dependencies]
# core
serde   = "1"
tokio   = "1"

# tooling
anyhow  = "1"
rand    = "0.8"
```

`blank_line_groups = false` says a blank line is not a boundary: the whole
section is one block, so it is sorted as a unit and the blank lines inside it
are dropped.

```toml
# tomlfmt.toml
[global]
blank_line_groups = false
```

The input above then comes out fully alphabetical, without the blank line:

```toml
[dependencies]
# core
anyhow = "1"
# tooling
rand   = "0.8"
serde  = "1"
tokio  = "1"
```

A comment written above a block's first entry belongs to the block rather than
to the key, so it stays at the top of the block instead of travelling with its
key. With one block per section that means the first comment stays at the top.

### Migrating from taplo

The flat layout of earlier versions still works and is read as `[global]`:
`[format]`, `[order] sections`, and taplo's `[formatting]` with `indent_string` /
`reorder_keys`. Renaming the file is enough; no rewrite needed.

## How it formats

- **Alignment is per table, not per line.** Every `=` inside one table lands in
  the same column, even when another entry's value spans several lines.
- **Arrays expand and collapse by width.** Too wide for `column_width` → one
  element per line; fits again → back to one line.
- **Blank lines split a table into blocks.** Sorting happens inside a block; the
  blocks themselves never move, and a comment at the top of a block stays with
  it. Runs of blank lines collapse to one. `blank_line_groups = false` makes the
  whole section one block and drops the blank lines inside it.
- **Comments survive.** Trailing comments, comments above an entry, and comments
  above a table header all stay where they belong, including when a section is
  moved.
- **One blank line before every header**, none at the top of the file.

## CI

```yaml
- run: cargo install --path .
- run: cargo fmtoml --all --check
```

## Limitations

- Only arrays are expanded; an over-wide inline table is left alone rather than
  rewritten as a `[dependencies.foo]` sub-table.
- CRLF input is written back as LF.
- TOML 1.1 multiline inline tables are not special-cased.

## License

MIT OR Apache-2.0
