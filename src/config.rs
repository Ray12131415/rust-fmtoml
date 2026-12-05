//! Config model: one optional `tomlfmt.toml`, scoped per manifest.
//!
//! ```toml
//! [global]        # every manifest
//! [workspace]     # the workspace root manifest only
//! [crates]        # every crate under the workspace, root excluded
//! [crate.foo]     # one crate, by package name or by relative path
//! ```
//!
//! A later scope overrides an earlier one **key by key**. Arrays are replaced,
//! never concatenated, so `sections` always means exactly what it lists.
//!
//! The flat layout of earlier versions (`[format]`, `[order] sections`, taplo's
//! `[formatting]`) is still understood and treated as `[global]`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use toml_edit::{DocumentMut, Table};

/// Config file name, looked up from the working directory upwards.
pub const FILE_NAME: &str = "tomlfmt.toml";

/// Keys that describe layout rather than a per-section key order.
fn is_format_key(name: &str) -> bool {
    matches!(
        name,
        "indent"
            | "indent_string"
            | "column_width"
            | "align_entries"
            | "align_comments"
            | "sort_keys"
            | "reorder_keys"
            | "array_auto_expand"
            | "array_auto_collapse"
            | "blank_line_before_table"
            | "blank_line_groups"
            | "trailing_newline"
            | "sections"
    )
}

// ---------------------------------------------------------------- options

/// Layout options, fully resolved for one manifest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Options {
    /// Indent string for one level.
    pub indent: String,
    /// Arrays wider than this are split across lines.
    pub column_width: usize,
    /// Align `=` within a table.
    pub align_entries: bool,
    /// Align trailing comments.
    pub align_comments: bool,
    /// Sort key/value pairs within a table (blank-line groups stay in place).
    pub sort_keys: bool,
    /// Expand arrays that exceed `column_width`.
    pub array_auto_expand: bool,
    /// Collapse arrays back to one line when they fit.
    pub array_auto_collapse: bool,
    /// Keep one blank line before table headers.
    pub blank_line_before_table: bool,
    /// Treat a blank line inside a section as a block boundary: entries are
    /// sorted block by block and the blank lines are kept. When `false` the
    /// whole section is one block, so it is sorted as a unit and the blank
    /// lines inside it are dropped.
    pub blank_line_groups: bool,
    /// End the file with exactly one newline.
    pub trailing_newline: bool,
    /// Canonical order of top-level sections. An empty list disables reordering.
    pub sections: Vec<String>,
    /// Canonical key order inside a section, e.g. `package = ["name", "version"]`.
    /// A section without an entry here keeps its key order.
    pub section_keys: BTreeMap<String, Vec<String>>,
}

/// Section order used when the config says nothing.
///
/// It follows the order the cargo book itself presents the fields in, so a
/// manifest sorted by these names reads the way the documentation does.
pub fn default_sections() -> Vec<String> {
    [
        "package",
        "lib",
        "bin",
        "example",
        "test",
        "bench",
        "dependencies",
        "dev-dependencies",
        "build-dependencies",
        "features",
        "lints",
        "target",
        "workspace",
        "profile",
        "patch",
        "replace",
        "badges",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}

impl Default for Options {
    fn default() -> Self {
        Self {
            indent: "    ".to_string(),
            column_width: 100,
            align_entries: true,
            align_comments: true,
            sort_keys: false,
            array_auto_expand: true,
            array_auto_collapse: true,
            blank_line_before_table: true,
            blank_line_groups: true,
            trailing_newline: true,
            sections: default_sections(),
            section_keys: BTreeMap::new(),
        }
    }
}

// ---------------------------------------------------------------- layer

/// A partially specified [`Options`]: only the keys the config actually wrote.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Layer {
    pub indent: Option<String>,
    pub column_width: Option<usize>,
    pub align_entries: Option<bool>,
    pub align_comments: Option<bool>,
    pub sort_keys: Option<bool>,
    pub array_auto_expand: Option<bool>,
    pub array_auto_collapse: Option<bool>,
    pub blank_line_before_table: Option<bool>,
    pub blank_line_groups: Option<bool>,
    pub trailing_newline: Option<bool>,
    pub sections: Option<Vec<String>>,
    pub section_keys: BTreeMap<String, Vec<String>>,
}

impl Layer {
    pub fn is_empty(&self) -> bool {
        *self == Layer::default()
    }

    /// Copy the keys this layer defines onto `o`.
    pub fn apply_to(&self, o: &mut Options) {
        if let Some(v) = &self.indent {
            o.indent = v.clone();
        }
        if let Some(v) = self.column_width {
            o.column_width = v;
        }
        if let Some(v) = self.align_entries {
            o.align_entries = v;
        }
        if let Some(v) = self.align_comments {
            o.align_comments = v;
        }
        if let Some(v) = self.sort_keys {
            o.sort_keys = v;
        }
        if let Some(v) = self.array_auto_expand {
            o.array_auto_expand = v;
        }
        if let Some(v) = self.array_auto_collapse {
            o.array_auto_collapse = v;
        }
        if let Some(v) = self.blank_line_before_table {
            o.blank_line_before_table = v;
        }
        if let Some(v) = self.blank_line_groups {
            o.blank_line_groups = v;
        }
        if let Some(v) = self.trailing_newline {
            o.trailing_newline = v;
        }
        if let Some(v) = &self.sections {
            o.sections = v.clone();
        }
        for (k, v) in &self.section_keys {
            o.section_keys.insert(k.clone(), v.clone());
        }
    }

    /// Merge `other` on top of `self`; `other` wins wherever it is set.
    fn overlay(&mut self, other: Layer) {
        if other.indent.is_some() {
            self.indent = other.indent;
        }
        if other.column_width.is_some() {
            self.column_width = other.column_width;
        }
        if other.align_entries.is_some() {
            self.align_entries = other.align_entries;
        }
        if other.align_comments.is_some() {
            self.align_comments = other.align_comments;
        }
        if other.sort_keys.is_some() {
            self.sort_keys = other.sort_keys;
        }
        if other.array_auto_expand.is_some() {
            self.array_auto_expand = other.array_auto_expand;
        }
        if other.array_auto_collapse.is_some() {
            self.array_auto_collapse = other.array_auto_collapse;
        }
        if other.blank_line_before_table.is_some() {
            self.blank_line_before_table = other.blank_line_before_table;
        }
        if other.blank_line_groups.is_some() {
            self.blank_line_groups = other.blank_line_groups;
        }
        if other.trailing_newline.is_some() {
            self.trailing_newline = other.trailing_newline;
        }
        if other.sections.is_some() {
            self.sections = other.sections;
        }
        self.section_keys.extend(other.section_keys);
    }

    /// Read one scope table.
    ///
    /// Any key that is not a layout option is read as a per-section key order
    /// when its value is an array of strings, so `package = ["name", ...]`
    /// needs no special-casing.
    fn from_table(t: &Table) -> Self {
        let mut l = Layer::default();

        if let Some(s) = t.get("indent").and_then(|v| v.as_str()) {
            l.indent = Some(s.to_string());
        }
        // taplo spelling
        if let Some(s) = t.get("indent_string").and_then(|v| v.as_str()) {
            l.indent = Some(s.to_string());
        }
        if let Some(n) = t.get("column_width").and_then(|v| v.as_integer())
            && n > 0
        {
            l.column_width = Some(n as usize);
        }
        if let Some(b) = t.get("align_entries").and_then(|v| v.as_bool()) {
            l.align_entries = Some(b);
        }
        if let Some(b) = t.get("align_comments").and_then(|v| v.as_bool()) {
            l.align_comments = Some(b);
        }
        // taplo spells it `reorder_keys`
        if let Some(b) = t.get("sort_keys").and_then(|v| v.as_bool()) {
            l.sort_keys = Some(b);
        }
        if let Some(b) = t.get("reorder_keys").and_then(|v| v.as_bool()) {
            l.sort_keys = Some(b);
        }
        if let Some(b) = t.get("array_auto_expand").and_then(|v| v.as_bool()) {
            l.array_auto_expand = Some(b);
        }
        if let Some(b) = t.get("array_auto_collapse").and_then(|v| v.as_bool()) {
            l.array_auto_collapse = Some(b);
        }
        if let Some(b) = t.get("blank_line_before_table").and_then(|v| v.as_bool()) {
            l.blank_line_before_table = Some(b);
        }
        if let Some(b) = t.get("blank_line_groups").and_then(|v| v.as_bool()) {
            l.blank_line_groups = Some(b);
        }
        if let Some(b) = t.get("trailing_newline").and_then(|v| v.as_bool()) {
            l.trailing_newline = Some(b);
        }
        if let Some(arr) = t.get("sections").and_then(|v| v.as_array()) {
            l.sections = Some(strings(arr));
        }
        for (k, v) in t.iter() {
            if is_format_key(k) {
                continue;
            }
            if let Some(arr) = v.as_array() {
                l.section_keys.insert(k.to_string(), strings(arr));
            }
        }
        l
    }
}

fn strings(arr: &toml_edit::Array) -> Vec<String> {
    arr.iter()
        .filter_map(|v| v.as_str().map(str::to_string))
        .collect()
}

// ---------------------------------------------------------------- scopes

/// One `[crate.<key>]` entry.
#[derive(Debug, Clone)]
struct CrateRule {
    key: String,
    layer: Layer,
}

impl CrateRule {
    /// A key containing a separator addresses a directory, not a package.
    fn is_path(&self) -> bool {
        self.key.contains('/') || self.key.contains('\\')
    }

    /// `crates/foo` matches `crates/foo`; the short form `foo` also matches the
    /// last path component.
    fn path_matches(&self, rel_dir: &str) -> bool {
        let key = self.key.replace('\\', "/");
        let key = key.trim_matches('/');
        if key.is_empty() {
            return false;
        }
        if key.contains('/') {
            rel_dir == key
        } else {
            rel_dir.rsplit('/').next() == Some(key)
        }
    }

    fn name_matches(&self, name: &str) -> bool {
        self.key == name
    }
}

/// Which manifest is being formatted.
#[derive(Debug, Clone, Default)]
pub struct ManifestInfo {
    /// Directory of the manifest relative to the workspace root, `/`-separated
    /// and without a leading slash; empty for the root itself.
    pub rel_dir: String,
    /// `[package].name`, when the manifest declares a package.
    pub package: Option<String>,
    /// Whether this manifest is the workspace root.
    pub is_workspace_root: bool,
}

/// A parsed config plus where it came from.
#[derive(Debug, Clone, Default)]
pub struct Config {
    pub global: Layer,
    pub workspace: Layer,
    pub crates: Layer,
    rules: Vec<CrateRule>,
}

impl Config {
    /// Parse config text. `None` means the text is not valid TOML.
    pub fn parse(text: &str) -> Option<Self> {
        let doc: DocumentMut = text.parse().ok()?;
        let mut cfg = Config::default();

        // Flat layout of earlier versions, lowest precedence
        for name in ["formatting", "fmtoml", "format", "order"] {
            if let Some(t) = doc.get(name).and_then(|i| i.as_table()) {
                cfg.global.overlay(Layer::from_table(t));
            }
        }
        // Bare top-level keys, the very first form
        cfg.global.overlay(Layer::from_table(doc.as_table()));

        if let Some(t) = doc.get("global").and_then(|i| i.as_table()) {
            cfg.global.overlay(Layer::from_table(t));
        }
        if let Some(t) = doc.get("workspace").and_then(|i| i.as_table()) {
            cfg.workspace = Layer::from_table(t);
        }
        if let Some(t) = doc.get("crates").and_then(|i| i.as_table()) {
            cfg.crates = Layer::from_table(t);
        }
        if let Some(t) = doc.get("crate").and_then(|i| i.as_table()) {
            for (k, v) in t.iter() {
                if let Some(rule) = v.as_table() {
                    cfg.rules.push(CrateRule {
                        key: k.to_string(),
                        layer: Layer::from_table(rule),
                    });
                }
            }
        }
        Some(cfg)
    }

    /// Resolve the options for one manifest.
    ///
    /// Root: defaults → global → workspace → `[crate.<root package>]`.
    /// Crate: defaults → global → crates → path rules → name rules, so a
    /// package-name entry can override a path entry for the same manifest.
    pub fn options_for(&self, m: &ManifestInfo) -> Options {
        let mut o = Options::default();
        self.global.apply_to(&mut o);

        if m.is_workspace_root {
            self.workspace.apply_to(&mut o);
            if let Some(name) = &m.package {
                for r in self
                    .rules
                    .iter()
                    .filter(|r| !r.is_path() && r.name_matches(name))
                {
                    r.layer.apply_to(&mut o);
                }
            }
        } else {
            self.crates.apply_to(&mut o);
            for r in self.rules.iter().filter(|r| r.path_matches(&m.rel_dir)) {
                r.layer.apply_to(&mut o);
            }
            if let Some(name) = &m.package {
                for r in self.rules.iter().filter(|r| r.name_matches(name)) {
                    r.layer.apply_to(&mut o);
                }
            }
        }
        o
    }
}

/// A config file that was found, or the defaults when none was.
#[derive(Debug, Clone)]
pub struct Loaded {
    pub config: Config,
    pub path: Option<PathBuf>,
    /// Directory the workspace-relative paths are computed against: the
    /// workspace root, or `start` when there is no workspace.
    pub base: PathBuf,
    /// Set when a config file exists but could not be parsed.
    pub error: Option<String>,
}

/// Nearest ancestor whose `Cargo.toml` declares `[workspace]`.
pub fn find_workspace_root(start: &Path) -> Option<PathBuf> {
    let mut dir = Some(start);
    while let Some(d) = dir {
        if let Ok(text) = std::fs::read_to_string(d.join("Cargo.toml"))
            && let Ok(doc) = text.parse::<DocumentMut>()
            && doc.get("workspace").is_some()
        {
            return Some(d.to_path_buf());
        }
        dir = d.parent();
    }
    None
}

/// Look for `tomlfmt.toml` from `start` upwards, stopping at the workspace root.
///
/// There is no hidden location: `.cargo/tomlfmt.toml` is never read.
pub fn discover(start: &Path) -> Loaded {
    let ws = find_workspace_root(start);
    let base = ws.clone().unwrap_or_else(|| start.to_path_buf());

    let mut dir = Some(start);
    while let Some(d) = dir {
        let path = d.join(FILE_NAME);
        if let Ok(text) = std::fs::read_to_string(&path) {
            return match Config::parse(&text) {
                Some(config) => Loaded {
                    config,
                    path: Some(path),
                    base,
                    error: None,
                },
                None => Loaded {
                    config: Config::default(),
                    error: Some(format!(
                        "{} is not valid TOML, using built-in defaults",
                        path.display()
                    )),
                    path: Some(path),
                    base,
                },
            };
        }
        if ws.as_deref() == Some(d) {
            break;
        }
        dir = d.parent();
    }
    Loaded {
        config: Config::default(),
        path: None,
        base,
        error: None,
    }
}

/// Load one explicit config file (`--config`).
pub fn load_file(path: &Path, start: &Path) -> Loaded {
    let base = find_workspace_root(start).unwrap_or_else(|| start.to_path_buf());
    match std::fs::read_to_string(path) {
        Ok(text) => match Config::parse(&text) {
            Some(config) => Loaded {
                config,
                path: Some(path.to_path_buf()),
                base,
                error: None,
            },
            None => Loaded {
                config: Config::default(),
                error: Some(format!(
                    "{} is not valid TOML, using built-in defaults",
                    path.display()
                )),
                path: Some(path.to_path_buf()),
                base,
            },
        },
        Err(e) => Loaded {
            config: Config::default(),
            error: Some(format!("failed to read config {}: {e}", path.display())),
            path: Some(path.to_path_buf()),
            base,
        },
    }
}

/// `[package].name` and whether `[workspace]` is present.
pub fn manifest_info(src: &str) -> (Option<String>, bool) {
    let Ok(doc) = src.parse::<DocumentMut>() else {
        return (None, false);
    };
    let name = doc
        .get("package")
        .and_then(|i| i.get("name"))
        .and_then(|v| v.as_str())
        .map(str::to_string);
    (name, doc.get("workspace").is_some())
}

/// Manifest directory relative to `base`, `/`-separated, no leading slash.
pub fn rel_dir(file: &Path, base: &Path) -> String {
    let dir = file.parent().unwrap_or(Path::new(""));
    let rel = dir.strip_prefix(base).unwrap_or(dir);
    rel.to_string_lossy()
        .replace('\\', "/")
        .trim_matches('/')
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("cargo-fmtoml-cfg-{name}"));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn opts(text: &str, info: ManifestInfo) -> Options {
        Config::parse(text).unwrap().options_for(&info)
    }

    fn krate(name: &str, rel: &str) -> ManifestInfo {
        ManifestInfo {
            rel_dir: rel.to_string(),
            package: Some(name.to_string()),
            is_workspace_root: false,
        }
    }

    fn root(name: Option<&str>) -> ManifestInfo {
        ManifestInfo {
            rel_dir: String::new(),
            package: name.map(str::to_string),
            is_workspace_root: true,
        }
    }

    #[test]
    fn legacy_flat_config_is_global() {
        let o = opts(
            "[formatting]\nindent_string = \"  \"\nreorder_keys = true\n",
            krate("a", "a"),
        );
        assert_eq!(o.indent, "  ");
        assert!(o.sort_keys);
        assert!(o.align_entries);

        let o = opts(
            "[order]\nsections = [\"package\", \"dependencies\"]\n",
            krate("a", "a"),
        );
        assert_eq!(o.sections, ["package", "dependencies"]);

        let o = opts("[format]\nsections = [\"features\"]\n", krate("a", "a"));
        assert_eq!(o.sections, ["features"]);
    }

    #[test]
    fn scopes_override_key_by_key() {
        let cfg = "\
[global]
column_width = 100
indent = \"    \"

[crates]
column_width = 80

[crate.alpha]
indent = \"  \"
";
        let a = opts(cfg, krate("alpha", "crates/alpha"));
        assert_eq!(a.column_width, 80); // from [crates]
        assert_eq!(a.indent, "  "); // from [crate.alpha]

        let b = opts(cfg, krate("beta", "crates/beta"));
        assert_eq!(b.column_width, 80);
        assert_eq!(b.indent, "    "); // untouched
    }

    #[test]
    fn arrays_are_replaced_not_concatenated() {
        let cfg = "\
[global]
sections = [\"package\", \"dependencies\", \"features\"]

[crates]
sections = [\"package\"]
";
        assert_eq!(
            opts(cfg, krate("a", "a")).sections,
            ["package"],
            "crates replaces global"
        );
    }

    #[test]
    fn crate_matches_by_path_and_name() {
        let cfg = "\
[crate.\"crates/beta\"]
column_width = 70

[crate.alpha]
column_width = 60
";
        assert_eq!(opts(cfg, krate("alpha", "crates/alpha")).column_width, 60);
        assert_eq!(opts(cfg, krate("beta", "crates/beta")).column_width, 70);
        // A path key addresses one exact directory, not a suffix of another
        assert_eq!(opts(cfg, krate("other", "beta")).column_width, 100);
        assert_eq!(opts(cfg, krate("gamma", "crates/gamma")).column_width, 100);

        // A bare key also matches the last path component
        let short = "[crate.delta]\ncolumn_width = 65\n";
        assert_eq!(
            opts(short, krate("whatever", "crates/delta")).column_width,
            65
        );
    }

    #[test]
    fn name_entry_wins_over_path_entry() {
        let cfg = "\
[crate.\"crates/beta\"]
column_width = 70
indent = \"\\t\"

[crate.beta]
column_width = 55
";
        let o = opts(cfg, krate("beta", "crates/beta"));
        assert_eq!(
            o.column_width, 55,
            "package name entry overrides path entry"
        );
        assert_eq!(o.indent, "\t", "keys the name entry does not set survive");
    }

    #[test]
    fn root_uses_workspace_not_crates() {
        let cfg = "\
[global]
column_width = 100

[workspace]
column_width = 90

[crates]
column_width = 80
";
        assert_eq!(opts(cfg, root(Some("my-ws"))).column_width, 90);
        assert_eq!(opts(cfg, krate("a", "crates/a")).column_width, 80);
    }

    #[test]
    fn root_package_can_be_refined_by_name() {
        let cfg = "\
[workspace]
column_width = 90

[crate.my-ws]
column_width = 60
";
        assert_eq!(opts(cfg, root(Some("my-ws"))).column_width, 60);
        // a member with the same name is not the root, but the rule still matches
        assert_eq!(opts(cfg, krate("my-ws", "crates/my-ws")).column_width, 60);
    }

    #[test]
    fn blank_line_groups_defaults_to_true_and_is_overridable() {
        assert!(opts("", krate("a", "a")).blank_line_groups);

        let cfg = "[global]\nblank_line_groups = true\n\n[crates]\nblank_line_groups = false\n";
        assert!(!opts(cfg, krate("a", "a")).blank_line_groups);
        assert!(opts(cfg, root(Some("ws"))).blank_line_groups);
    }

    #[test]
    fn section_key_order_is_parsed() {
        let cfg = "\
[workspace]
sections = [\"package\"]
package = [\"name\", \"version\", \"edition\"]
";
        let o = opts(cfg, root(Some("ws")));
        assert_eq!(o.sections, ["package"]);
        assert_eq!(
            o.section_keys.get("package").unwrap(),
            &[
                "name".to_string(),
                "version".to_string(),
                "edition".to_string()
            ]
        );
    }

    #[test]
    fn empty_lists_disable_reordering() {
        let o = opts(
            "[workspace]\nsections = []\npackage = []\n",
            root(Some("ws")),
        );
        assert!(o.sections.is_empty());
        assert!(o.section_keys.get("package").unwrap().is_empty());
    }

    #[test]
    fn missing_config_means_defaults() {
        let root = temp_dir("no-config");
        let loaded = discover(&root);
        assert!(loaded.path.is_none());
        assert_eq!(
            loaded.config.options_for(&krate("a", "")),
            Options::default()
        );

        // A `.cargo/` copy is deliberately ignored: no hidden lookup location
        std::fs::create_dir_all(root.join(".cargo")).unwrap();
        std::fs::write(
            root.join(".cargo/tomlfmt.toml"),
            "[global]\ncolumn_width = 42\n",
        )
        .unwrap();
        assert!(discover(&root).path.is_none());

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn config_is_found_upwards_until_the_workspace_root() {
        let root = temp_dir("upward");
        std::fs::create_dir_all(root.join("crates/a")).unwrap();
        std::fs::write(
            root.join("Cargo.toml"),
            "[workspace]\nmembers = [\"crates/a\"]\n",
        )
        .unwrap();
        std::fs::write(root.join("tomlfmt.toml"), "[global]\ncolumn_width = 42\n").unwrap();

        let loaded = discover(&root.join("crates/a"));
        assert_eq!(loaded.path.as_deref(), Some(root.join(FILE_NAME).as_path()));
        assert_eq!(loaded.base, root);

        let o = loaded.config.options_for(&krate("a", "crates/a"));
        assert_eq!(o.column_width, 42);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn search_stops_at_the_workspace_root() {
        let outer = temp_dir("outer");
        let inner = outer.join("ws");
        std::fs::create_dir_all(&inner).unwrap();
        std::fs::write(outer.join("tomlfmt.toml"), "[global]\ncolumn_width = 11\n").unwrap();
        std::fs::write(inner.join("Cargo.toml"), "[workspace]\nmembers = []\n").unwrap();

        // The config above the workspace root is out of reach
        assert!(discover(&inner).path.is_none());

        let _ = std::fs::remove_dir_all(&outer);
    }

    #[test]
    fn invalid_config_reports_an_error() {
        let root = temp_dir("bad");
        std::fs::write(root.join(FILE_NAME), "not = [valid\n").unwrap();
        let loaded = discover(&root);
        assert!(loaded.error.is_some());
        assert_eq!(
            loaded.config.options_for(&krate("a", "")),
            Options::default()
        );

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn manifest_identity_is_detected() {
        let (name, ws) = manifest_info("[package]\nname = \"demo\"\n\n[workspace]\nmembers = []\n");
        assert_eq!(name.as_deref(), Some("demo"));
        assert!(ws);

        let (name, ws) = manifest_info("[workspace]\nmembers = [\"a\"]\n");
        assert!(name.is_none());
        assert!(ws);

        let (name, ws) = manifest_info("[package]\nname = \"x\"\n");
        assert_eq!(name.as_deref(), Some("x"));
        assert!(!ws);
    }

    #[test]
    fn relative_dir_is_slash_separated() {
        let base = Path::new("/ws");
        assert_eq!(rel_dir(Path::new("/ws/Cargo.toml"), base), "");
        assert_eq!(
            rel_dir(Path::new("/ws/crates/a/Cargo.toml"), base),
            "crates/a"
        );
    }
}
