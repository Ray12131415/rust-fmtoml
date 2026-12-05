//! Layout engine built directly on `toml_edit`'s lossless syntax tree.
//!
//! Key design point: alignment is scoped to the **whole table**, not to a run of
//! consecutive lines. A value that spans multiple lines (an expanded `features`
//! array, say) therefore does not cost the rest of the table its alignment.

use std::collections::{HashMap, HashSet};

use toml_edit::{Array, DocumentMut, InlineTable, Item, Key, Table, Value};

use crate::config::Options;

/// Format a TOML document.
pub fn format_str(input: &str, opt: &Options) -> Result<String, toml_edit::TomlError> {
    format_with_warnings(input, opt).map(|(out, _)| out)
}

/// Format a TOML document, also returning the notices raised on the way.
///
/// Notices cover sections and keys that are not listed in the configured order;
/// they are informational and never affect the output's validity.
pub fn format_with_warnings(
    input: &str,
    opt: &Options,
) -> Result<(String, Vec<String>), toml_edit::TomlError> {
    let mut doc: DocumentMut = input.parse()?;
    let mut f = Formatter {
        opt,
        headers: 0,
        warnings: Vec::new(),
    };
    // Section order comes first: it decides the order everything else is
    // normalized in, and blank-line handling depends on that order. Key order
    // inside a section comes next, before grouping and sorting touch the keys.
    f.order_sections(doc.as_table_mut());
    f.order_section_keys(doc.as_table_mut());
    f.table(doc.as_table_mut(), true, None);

    let mut out = doc.to_string();
    if opt.trailing_newline {
        let body = out.trim_end_matches('\n').to_string();
        out = body;
        out.push('\n');
    }
    Ok((out, f.warnings))
}

struct Formatter<'a> {
    opt: &'a Options,
    /// Number of table headers emitted so far; the first one gets no leading
    /// blank line.
    headers: usize,
    /// Notices collected while formatting (unknown sections).
    warnings: Vec<String>,
}

// ---------------------------------------------------------------- measurement

/// Rendered width of a key on its line.
///
/// `KeyMut` derefs to the decoded key name, so decor (including any leading
/// comment) is not part of it and can be measured directly.
fn key_width(key: &str) -> usize {
    key.chars().count()
}

/// Length of a leaf value's own representation, with decor stripped.
fn repr_len(v: &Value) -> usize {
    let mut c = v.clone();
    c.decor_mut().set_prefix("");
    c.decor_mut().set_suffix("");
    c.to_string().len()
}

/// Estimated width of a value if it were squeezed onto one line.
fn flat_len(v: &Value) -> usize {
    match v {
        Value::Array(a) => {
            if a.is_empty() {
                2
            } else {
                2 + a.iter().map(flat_len).sum::<usize>() + 2 * (a.len() - 1)
            }
        }
        Value::InlineTable(t) => {
            if t.is_empty() {
                2
            } else {
                4 + t
                    .iter()
                    .map(|(k, v)| k.chars().count() + 3 + flat_len(v))
                    .sum::<usize>()
                    + 2 * (t.len() - 1)
            }
        }
        _ => repr_len(v),
    }
}

fn decor_of(v: &Value) -> (String, String) {
    let prefix = v
        .decor()
        .prefix()
        .and_then(|s| s.as_str())
        .unwrap_or("")
        .to_string();
    let suffix = v
        .decor()
        .suffix()
        .and_then(|s| s.as_str())
        .unwrap_or("")
        .to_string();
    (prefix, suffix)
}

/// Whether a value's decor hides a comment. Once a comment sits inside a single
/// line, collapsing would swallow whatever follows it.
fn decor_has_comment(v: &Value) -> bool {
    let (p, s) = decor_of(v);
    p.contains('#') || s.contains('#')
}

/// Whether a key's prefix carries a blank line (that is a group boundary).
///
/// The previous entry already ends with its own newline, so a prefix that merely
/// **starts with `\n`** means there is an extra empty line before this entry.
fn has_blank(prefix: &str) -> bool {
    prefix.starts_with('\n')
}

/// Collapse a leading run of newlines to at most one, i.e. keep one blank line.
fn normalize_blank_run(p: &str) -> String {
    let b = p.as_bytes();
    let mut end = 0;
    while end < b.len() && b[end] == b'\n' {
        end += 1;
    }
    if end == 0 {
        return p.to_string();
    }
    let mut out = String::from("\n");
    out.push_str(&p[end..]);
    out
}

/// Drop a leading run of newlines, i.e. remove the blank line before an entry.
///
/// Used when blank lines are not block boundaries: they would otherwise end up
/// in the middle of a sorted run with no meaning attached.
fn strip_blank_run(p: &str) -> String {
    let b = p.as_bytes();
    let mut end = 0;
    while end < b.len() && b[end] == b'\n' {
        end += 1;
    }
    p[end..].to_string()
}

fn key_prefix(k: &Key) -> String {
    k.leaf_decor()
        .prefix()
        .and_then(|p| p.as_str())
        .unwrap_or("")
        .to_string()
}

fn set_key_prefix(k: &mut Key, p: String) {
    k.leaf_decor_mut().set_prefix(p);
}

/// A child item's position in the source document, used to restore print order.
fn item_position(it: &Item) -> Option<isize> {
    match it {
        Item::Table(t) => t.position(),
        Item::ArrayOfTables(a) => a.iter().next().and_then(|t| t.position()),
        _ => None,
    }
}

/// A comment hanging off a value's prefix (`toml_edit` stores the comment that
/// ends the previous line as the prefix of the next element).
fn prefix_comment(v: &Value) -> Option<String> {
    let (p, _) = decor_of(v);
    p.find('#').map(|i| p[i..].trim().to_string())
}

/// A comment hanging off a value's suffix (the `"a"  # comment` form, where the
/// comment sits before the comma).
fn suffix_comment(v: &Value) -> Option<String> {
    let (_, s) = decor_of(v);
    s.find('#').map(|i| s[i..].trim().to_string())
}

/// Position an array element, putting its comments on the lines before it.
fn place_item(v: &mut Value, multi: bool, indent: &str, first: bool, comments: &[String]) {
    let mut p = String::new();
    if multi {
        if !comments.is_empty() {
            p.push(' ');
            p.push_str(&comments.join(&format!("\n{indent}")));
        }
        p.push('\n');
        p.push_str(indent);
    } else if !first {
        p.push(' ');
    }
    v.decor_mut().set_prefix(p);
    v.decor_mut().set_suffix("");
}

// ---------------------------------------------------------------- engine

impl<'a> Formatter<'a> {
    fn indent(&self, level: usize) -> String {
        self.opt.indent.repeat(level)
    }

    /// Put top-level sections into the configured order.
    ///
    /// Sections that are not listed keep their relative order and move to the
    /// end, each raising a notice. Nested tables follow their parent, so
    /// `[package.metadata.docs.rs]` travels with `[package]` and both `[[bin]]`
    /// entries move together.
    fn order_sections(&mut self, root: &mut Table) {
        if self.opt.sections.is_empty() {
            return;
        }
        let rank: HashMap<&str, usize> = self
            .opt
            .sections
            .iter()
            .enumerate()
            .map(|(i, s)| (s.as_str(), i))
            .collect();

        // Start from print order: the map order may already differ from it
        let mut names: Vec<(Option<isize>, usize, String)> = root
            .iter()
            .enumerate()
            .filter(|(_, (_, it))| !it.is_value())
            .map(|(i, (k, it))| (item_position(it), i, k.to_string()))
            .collect();
        names.sort_by_key(|(pos, i, _)| (pos.unwrap_or(isize::MAX), *i));

        // Stable sort: unknown sections (rank `usize::MAX`) keep their order
        names.sort_by_key(|(_, _, n)| rank.get(n.as_str()).copied().unwrap_or(usize::MAX));

        for (_, _, n) in &names {
            if !rank.contains_key(n.as_str()) {
                self.warnings.push(format!(
                    "section [{n}] is not in the configured order, moved to the end"
                ));
            }
        }

        // Rebuild in the new order, keeping the original `Key` so quoting style
        // and the comments sitting above a header survive the move.
        let mut moved: Vec<(Key, Item)> = Vec::with_capacity(names.len());
        for (_, _, n) in names {
            if let Some(key) = root.get_key_value(&n).map(|(k, _)| k.clone())
                && let Some(item) = root.remove(&n)
            {
                moved.push((key, item));
            }
        }
        for (key, item) in moved {
            root.insert_formatted(&key, item);
        }

        let mut next = 0;
        self.renumber(root, &mut next, true);
    }

    /// Put the keys of a section into their configured order.
    ///
    /// Runs before grouping and sorting: an explicit order beats `sort_keys`,
    /// which would otherwise re-alphabetize the table right after.
    fn order_section_keys(&mut self, root: &mut Table) {
        if self.opt.section_keys.is_empty() {
            return;
        }
        let plan: Vec<(String, Vec<String>)> = self
            .opt
            .section_keys
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();

        for (name, order) in plan {
            let Some(item) = root.get_mut(&name) else {
                continue;
            };
            match item {
                Item::Table(t) => self.order_keys(t, &name, &order),
                // Every entry of an array of tables carries the same fields
                Item::ArrayOfTables(a) => {
                    for t in a.iter_mut() {
                        self.order_keys(t, &name, &order);
                    }
                }
                _ => {}
            }
        }
    }

    /// Reorder the value entries of one table.
    fn order_keys(&mut self, table: &mut Table, section: &str, order: &[String]) {
        let rank: HashMap<&str, usize> = order
            .iter()
            .enumerate()
            .map(|(i, s)| (s.as_str(), i))
            .collect();

        let names: Vec<String> = table
            .iter()
            .filter(|(_, it)| it.is_value())
            .map(|(k, _)| k.to_string())
            .collect();
        if names.is_empty() {
            return;
        }

        for n in &names {
            if !rank.contains_key(n.as_str()) {
                self.warnings.push(format!(
                    "key `{n}` in [{section}] is not in the configured order, moved to the end"
                ));
            }
        }

        let mut ordered = names.clone();
        ordered.sort_by_key(|n| rank.get(n.as_str()).copied().unwrap_or(usize::MAX));
        if ordered == names {
            return;
        }

        // Keep the original `Key` so quoting style and the comments above an
        // entry travel with it.
        let mut taken: HashMap<String, (Key, Item)> = HashMap::with_capacity(names.len());
        for n in &names {
            if let Some(key) = table.get_key_value(n).map(|(k, _)| k.clone())
                && let Some(item) = table.remove(n)
            {
                taken.insert(n.clone(), (key, item));
            }
        }
        for n in &ordered {
            if let Some((key, item)) = taken.remove(n) {
                table.insert_formatted(&key, item);
            }
        }
    }

    /// Write print positions in the current order.
    ///
    /// `DocumentMut` sorts every table by `position()` (a table without one
    /// inherits the nearest ancestor's), so reordering the map alone changes
    /// nothing. The root's children are numbered in map order — the order just
    /// imposed — while deeper levels keep their existing relative order.
    fn renumber(&mut self, table: &mut Table, next: &mut isize, by_map_order: bool) {
        let mut names: Vec<(Option<isize>, usize, String)> = table
            .iter()
            .enumerate()
            .filter(|(_, (_, it))| !it.is_value())
            .map(|(i, (k, it))| (item_position(it), i, k.to_string()))
            .collect();
        if !by_map_order {
            names.sort_by_key(|(pos, i, _)| (pos.unwrap_or(isize::MAX), *i));
        }
        for (_, _, n) in names {
            match table.get_mut(&n) {
                Some(Item::Table(t)) => {
                    t.set_position(Some(*next));
                    *next += 1;
                    self.renumber(t, next, false);
                }
                Some(Item::ArrayOfTables(a)) => {
                    for t in a.iter_mut() {
                        t.set_position(Some(*next));
                        *next += 1;
                        self.renumber(t, next, false);
                    }
                }
                _ => {}
            }
        }
    }

    fn table(&mut self, table: &mut Table, is_root: bool, name: Option<&str>) {
        if !is_root {
            self.header(table);
        }
        // An explicit key order for this section beats `sort_keys`
        let allow_sort = name.is_none_or(|n| !self.opt.section_keys.contains_key(n));
        // Sorting happens per blank-line group inside `entries()`; flattening the
        // whole table here would destroy those groups.
        self.entries(table, allow_sort);
        self.children(table, is_root);
    }

    /// Normalize the blank line before a table header while keeping the comments
    /// written above it.
    fn header(&mut self, table: &mut Table) {
        if table.is_implicit() || table.is_dotted() {
            return;
        }
        let raw = table
            .decor()
            .prefix()
            .and_then(|s| s.as_str())
            .unwrap_or("")
            .to_string();

        let mut lead = String::new();
        if self.headers > 0 && self.opt.blank_line_before_table {
            lead.push('\n');
        }
        let body = raw
            .lines()
            .skip_while(|l| l.trim().is_empty())
            .map(|l| l.trim_end())
            .collect::<Vec<_>>()
            .join("\n");

        let prefix = if body.trim().is_empty() {
            lead
        } else {
            format!("{lead}{body}\n")
        };
        table.decor_mut().set_prefix(prefix);
        self.headers += 1;
    }

    /// Align every key/value pair in a table.
    ///
    /// The alignment group is the **whole table**, so entries on either side of a
    /// blank line still share one column; the grouping pass only affects sorting
    /// and blank-line count.
    fn entries(&mut self, table: &mut Table, allow_sort: bool) {
        if !table.iter().any(|(_, it)| it.is_value()) {
            return;
        }
        self.regroup(table, allow_sort);

        let keys: Vec<String> = table
            .iter()
            .filter(|(_, it)| it.is_value())
            .map(|(k, _)| k.to_string())
            .collect();

        // 1. Measure the widest key in the table
        let mut widths = Vec::with_capacity(keys.len());
        for k in &keys {
            let (key, _) = table.get_key_value_mut(k).expect("key just collected");
            widths.push(key_width(&key));
        }
        let maxw = widths.iter().copied().max().unwrap_or(0);

        // 2. Pad to one column, then recurse into the value
        for (i, k) in keys.iter().enumerate() {
            let pad = if self.opt.align_entries {
                maxw - widths[i]
            } else {
                0
            };
            let start_col = pad + widths[i] + 3;
            let (mut key, item) = table.get_key_value_mut(k).expect("key just collected");
            key.leaf_decor_mut().set_suffix(" ".repeat(pad + 1));

            if let Some(v) = item.as_value_mut() {
                if v.decor()
                    .prefix()
                    .and_then(|p| p.as_str())
                    .is_none_or(|p| p.trim().is_empty())
                {
                    v.decor_mut().set_prefix(" ");
                }
                self.value(v, 0, start_col);
            }
        }

        if self.opt.align_comments {
            self.comments(table, &keys, maxw);
        }
    }

    /// Split a table into blocks: sort within a block, pin block labels,
    /// collapse runs of blank lines down to one.
    ///
    /// Whether a blank line opens a new block is `blank_line_groups`. With it
    /// off the section is a single block: it sorts as a whole and the blank
    /// lines inside it are dropped, since they no longer mark anything.
    ///
    /// Alignment still uses a single column for the whole table; grouping only
    /// affects **order** and **blank lines**, never the `=` column.
    fn regroup(&mut self, table: &mut Table, allow_sort: bool) {
        let groups = self.opt.blank_line_groups;
        let fix = |p: String| {
            if groups {
                normalize_blank_run(&p)
            } else {
                strip_blank_run(&p)
            }
        };

        if !self.opt.sort_keys || !allow_sort {
            // Order is untouched, only the blank lines are normalized
            let names: Vec<String> = table
                .iter()
                .filter(|(_, it)| it.is_value())
                .map(|(k, _)| k.to_string())
                .collect();
            for n in names {
                let (mut key, _) = table.get_key_value_mut(&n).expect("key just collected");
                let p = key
                    .leaf_decor()
                    .prefix()
                    .and_then(|p| p.as_str())
                    .unwrap_or("")
                    .to_string();
                key.leaf_decor_mut().set_prefix(fix(p));
            }
            return;
        }

        // Take every entry out (keeping the original order), then write it back
        // through `insert_formatted` with the original `Key`, so quoting style
        // such as `"cfg(unix)"` survives.
        let names: Vec<String> = table.iter().map(|(k, _)| k.to_string()).collect();
        let mut entries: Vec<(Key, Item)> = Vec::with_capacity(names.len());
        for n in &names {
            let key = table.get_key_value(n).map(|(k, _)| k.clone());
            if let (Some(key), Some(item)) = (key, table.remove(n)) {
                entries.push((key, item));
            }
        }

        // Grouping: a value entry after a blank line starts a new group; a child
        // table in between also breaks the run. Without blank-line grouping the
        // whole table is one group.
        let mut group: HashMap<String, usize> = HashMap::new();
        let (mut gid, mut prev_value) = (0usize, false);
        for (k, it) in &entries {
            if it.is_value() {
                if !prev_value || (groups && has_blank(&key_prefix(k))) {
                    gid += 1;
                }
                group.insert(k.get().to_string(), gid);
                prev_value = true;
            } else {
                prev_value = false;
            }
        }

        let mut values: Vec<(Key, Item)> = Vec::new();
        let mut others: Vec<(Key, Item)> = Vec::new();
        for (k, it) in entries {
            if it.is_value() {
                values.push((k, it));
            } else {
                others.push((k, it));
            }
        }

        // The whole prefix (blank line + comment) of a group's first key is a
        // group label; take it off before sorting so it cannot travel with a key
        let mut headers: HashMap<usize, String> = HashMap::new();
        let mut seen: HashSet<usize> = HashSet::new();
        for (k, _) in values.iter_mut() {
            let g = group[&k.get().to_string()];
            let p = fix(key_prefix(k));
            if seen.insert(g) {
                headers.insert(g, p);
                set_key_prefix(k, String::new());
            } else {
                set_key_prefix(k, p);
            }
        }

        // Sort inside each group; groups never move past each other
        values.sort_by_key(|(k, _)| (group[&k.get().to_string()], k.get().to_string()));

        // Pin the label back onto its group's first key, then write in new order
        let mut applied: HashSet<usize> = HashSet::new();
        for (mut k, item) in values {
            let g = group[&k.get().to_string()];
            if applied.insert(g) {
                let mut p = headers.remove(&g).unwrap_or_default();
                p.push_str(&key_prefix(&k));
                set_key_prefix(&mut k, p);
            }
            table.insert_formatted(&k, item);
        }
        for (k, item) in others {
            table.insert_formatted(&k, item);
        }
    }

    /// Align trailing comments.
    fn comments(&mut self, table: &mut Table, keys: &[String], maxw: usize) {
        let mut found: Vec<(String, usize, String)> = Vec::new();
        {
            let t: &Table = table;
            for k in keys {
                let Some(v) = t.get(k).and_then(|i| i.as_value()) else {
                    continue;
                };
                let (_, suffix) = decor_of(v);
                if suffix.contains('\n') {
                    continue;
                }
                let Some(pos) = suffix.find('#') else {
                    continue;
                };
                let mut c = v.clone();
                c.decor_mut().set_prefix("");
                c.decor_mut().set_suffix("");
                let rendered = c.to_string();
                if rendered.contains('\n') {
                    continue;
                }
                found.push((
                    k.clone(),
                    maxw + 3 + rendered.chars().count(),
                    suffix[pos..].trim_end().to_string(),
                ));
            }
        }
        if found.len() < 2 {
            return;
        }
        let target = found.iter().map(|(_, w, _)| *w).max().unwrap_or(0);
        for (k, w, comment) in found {
            if let Some(v) = table.get_mut(&k).and_then(|i| i.as_value_mut()) {
                let pad = (target - w).max(1);
                v.decor_mut()
                    .set_suffix(format!("{}{comment}", " ".repeat(pad)));
            }
        }
    }

    /// Recurse into child tables.
    ///
    /// Note: `sort_values()` changes the internal map order, while `toml_edit`
    /// prints children sorted by `position()`. Recursing in map order would make
    /// the header blank-line counter disagree with the real output, so the order
    /// here follows `position()` instead.
    fn children(&mut self, table: &mut Table, top_level: bool) {
        let mut names: Vec<(Option<isize>, usize, String)> = table
            .iter()
            .enumerate()
            .filter(|(_, (_, it))| !it.is_value())
            .map(|(i, (k, it))| (item_position(it), i, k.to_string()))
            .collect();
        names.sort_by_key(|(pos, i, _)| (pos.unwrap_or(isize::MAX), *i));

        for (_, _, n) in names {
            // Only the root's own children are top-level sections, so only they
            // can carry an entry in `section_keys`
            let label = if top_level { Some(n.as_str()) } else { None };
            match table.get_mut(&n) {
                Some(Item::Table(t)) => self.table(t, false, label),
                Some(Item::ArrayOfTables(a)) => {
                    for t in a.iter_mut() {
                        self.table(t, false, label);
                    }
                }
                _ => {}
            }
        }
    }

    fn value(&mut self, v: &mut Value, close_level: usize, start_col: usize) {
        match v {
            Value::Array(arr) => self.array(arr, close_level, start_col),
            Value::InlineTable(t) => self.inline(t, close_level, start_col),
            _ => {}
        }
    }

    fn array(&mut self, arr: &mut Array, close_level: usize, start_col: usize) {
        if arr.is_empty() {
            arr.set_trailing_comma(false);
            arr.set_trailing("");
            return;
        }

        let flat = 2 + arr.iter().map(flat_len).sum::<usize>() + 2 * (arr.len() - 1);
        let multiline_now = {
            arr.iter().any(|v| decor_of(v).0.contains('\n'))
                || arr
                    .trailing()
                    .as_str()
                    .map(|s| s.contains('\n'))
                    .unwrap_or(false)
        };
        let has_comment = arr.iter().any(decor_has_comment)
            || arr
                .trailing()
                .as_str()
                .map(|s| s.contains('#'))
                .unwrap_or(false);

        let too_wide = self.opt.array_auto_expand && start_col + flat > self.opt.column_width;
        // A comment forces multiple lines: collapsing would comment out the rest
        let multi = has_comment || too_wide || (multiline_now && !self.opt.array_auto_collapse);

        let inner = self.indent(close_level + 1);
        let close = self.indent(close_level);
        let lens: Vec<usize> = arr.iter().map(flat_len).collect();
        // Comment placement: element i carries the suffix comment of element i-1
        // plus its own prefix comment
        let suffix_c: Vec<Option<String>> = arr.iter().map(suffix_comment).collect();
        let prefix_c: Vec<Option<String>> = arr.iter().map(prefix_comment).collect();

        let mut col = start_col + 1;
        for (i, item) in arr.iter_mut().enumerate() {
            let mut comments: Vec<String> = Vec::new();
            if i > 0
                && let Some(c) = &suffix_c[i - 1]
            {
                comments.push(c.clone());
            }
            if let Some(c) = &prefix_c[i] {
                comments.push(c.clone());
            }
            self.value(item, close_level + 1, if multi { inner.len() } else { col });
            place_item(item, multi, &inner, i == 0, &comments);
            col += lens.get(i).copied().unwrap_or(0) + 2;
        }

        arr.set_trailing_comma(multi);
        let tail = arr.trailing().as_str().unwrap_or("").to_string();
        let mut tail_comments: Vec<String> = Vec::new();
        if let Some(Some(c)) = suffix_c.last() {
            tail_comments.push(c.clone());
        }
        if let Some(i) = tail.find('#') {
            tail_comments.push(tail[i..].trim().to_string());
        }
        arr.set_trailing(match (multi, tail_comments.is_empty()) {
            (true, false) => format!(" {}\n{close}", tail_comments.join(&format!("\n{close}"))),
            (true, true) => format!("\n{close}"),
            (false, _) => String::new(),
        });
    }

    fn inline(&mut self, t: &mut InlineTable, close_level: usize, start_col: usize) {
        if t.is_empty() {
            // `{   }` may hold odd whitespace; replace it with a clean instance
            *t = InlineTable::new();
            return;
        }
        let keys: Vec<String> = t.iter().map(|(k, _)| k.to_string()).collect();
        let n = keys.len();
        let mut col = start_col + 1;
        for (i, k) in keys.iter().enumerate() {
            let flat = t.get(k).map(flat_len).unwrap_or(0);
            let Some((mut key, item)) = t.get_key_value_mut(k) else {
                continue;
            };
            let kw = key_width(&key);
            key.leaf_decor_mut().set_prefix(" ");
            key.leaf_decor_mut().set_suffix(" ");
            let sub_col = col + kw + 3;
            if let Some(v) = item.as_value_mut() {
                // The space after the last value is the one before `}`
                if !decor_of(v).1.contains('#') {
                    v.decor_mut().set_suffix(if i + 1 == n { " " } else { "" });
                }
                self.value(v, close_level, sub_col);
            }
            col = sub_col + flat + 2;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fmt_with(src: &str, opt: Options) -> String {
        format_str(src, &opt).unwrap()
    }

    fn fmt(src: &str) -> String {
        fmt_with(src, Options::default())
    }

    /// The reported case: with a multiline `features` array, the `=` of the other
    /// dependencies still line up.
    #[test]
    fn aligns_across_multiline_values() {
        let src = r#"[dependencies]
serde = { version = "1", features = ["derive"] }
tokio = { version = "1", features = ["rt-multi-thread", "macros", "net", "io-util", "sync", "time", "signal", "fs"] }
anyhow = "1"
thiserror = "2"
"#;
        let out = fmt(src);
        let expected = r#"[dependencies]
serde     = { version = "1", features = ["derive"] }
tokio     = { version = "1", features = [
    "rt-multi-thread",
    "macros",
    "net",
    "io-util",
    "sync",
    "time",
    "signal",
    "fs",
] }
anyhow    = "1"
thiserror = "2"
"#;
        assert_eq!(out, expected);
    }

    /// Idempotence: formatting twice yields the same text.
    #[test]
    fn idempotent() {
        let src = r#"[package]
name = "x"
version = "0.1.0"

[dependencies]
a = { version = "1", features = ["x", "y", "z", "wwwwwwwwwwwwwwwwwwwwww"] }
bb = "1"
"#;
        let once = fmt(src);
        let twice = fmt(&once);
        assert_eq!(once, twice, "second pass changed output:\n{once}");
    }

    /// Comments must survive untouched (above the header, above an entry, trailing).
    #[test]
    fn keeps_comments() {
        let src = r#"# file level comment
[package]
name = "x"
# comment above an entry
edition = "2024"

# section comment
[dependencies]
# this line must stay
serde = "1"
"#;
        let out = fmt(src);
        assert!(out.contains("# file level comment\n[package]"), "{out}");
        assert!(out.contains("# comment above an entry\nedition"), "{out}");
        assert!(out.contains("# section comment\n[dependencies]"), "{out}");
        assert!(out.contains("# this line must stay\nserde"), "{out}");
    }

    /// Short arrays collapse back to one line; trailing comments are not eaten.
    #[test]
    fn collapses_short_arrays_and_keeps_trailing_comments() {
        let src = r#"[a]
x = [
  "p",
  "q",
]
y = "1"   # comment
"#;
        let out = fmt(src);
        assert!(out.contains(r#"x = ["p", "q"]"#), "{out}");
        assert!(out.contains("# comment"), "{out}");
    }

    #[test]
    fn array_with_element_comment_stays_multiline() {
        let src = r#"[a]
x = ["p", # element comment
"q"]
"#;
        let out = fmt(src);
        assert!(out.contains("# element comment"), "{out}");
        // Must not collapse, or "q" would end up commented out
        assert!(
            !out.contains(r#"x = ["p", # element comment "q"]"#),
            "{out}"
        );
    }

    #[test]
    fn blank_line_between_tables() {
        let src = "[a]\nx = 1\n[b]\ny = 2\n";
        let out = fmt(src);
        assert_eq!(out, "[a]\nx = 1\n\n[b]\ny = 2\n");
    }

    /// Regression: after sorting, the blank line before `[[bin]]` must not move
    /// to the top of the file.
    #[test]
    fn sort_keeps_header_blank_lines() {
        let src = "[package]\nname = \"x\"\nedition = \"2024\"\n\n[lib]\npath = \"src/lib.rs\"\n\n[[bin]]\nname = \"x\"\n";
        let opt = Options {
            sort_keys: true,
            ..Options::default()
        };
        let out = fmt_with(src, opt);
        assert_eq!(
            out,
            "[package]\nedition = \"2024\"\nname    = \"x\"\n\n[lib]\npath = \"src/lib.rs\"\n\n[[bin]]\nname = \"x\"\n"
        );
    }

    /// Blank-line groups: sort inside a group, keep group order and labels, and
    /// still use one alignment column for the table.
    #[test]
    fn sorts_within_blank_line_groups() {
        let src = "[dependencies]\n# core\ntokio = \"1\"\nserde = \"1\"\n\n# tools\nrand = \"0.8\"\nanyhow = \"1\"\n\n\n# logging\ntracing = \"0.1\"\nlog = \"0.4\"\n";
        let opt = Options {
            sort_keys: true,
            ..Options::default()
        };
        let out = fmt_with(src, opt);
        assert_eq!(
            out,
            "[dependencies]\n# core\nserde   = \"1\"\ntokio   = \"1\"\n\n# tools\nanyhow  = \"1\"\nrand    = \"0.8\"\n\n# logging\nlog     = \"0.4\"\ntracing = \"0.1\"\n"
        );
    }

    /// Without sorting: one column across blank lines, runs of blank lines
    /// collapsed to a single one.
    #[test]
    fn blank_lines_keep_one_column_without_sorting() {
        let src = "[dependencies]\nserde = \"1\"\ntokio = \"1\"\n\n\n\nanyhow = \"1\"\nclap = { version = \"4\", features = [\"derive\"] }\n";
        let out = fmt(src);
        assert_eq!(
            out,
            "[dependencies]\nserde  = \"1\"\ntokio  = \"1\"\n\nanyhow = \"1\"\nclap   = { version = \"4\", features = [\"derive\"] }\n"
        );
    }

    /// With `blank_line_groups = false` the whole section is one block: it is
    /// sorted as a unit and the blank lines inside it disappear.
    #[test]
    fn blank_lines_do_not_split_groups_when_disabled() {
        let src = "[dependencies]\n# core\ntokio = \"1\"\nserde = \"1\"\n\n# tools\nrand = \"0.8\"\nanyhow = \"1\"\n";
        let opt = Options {
            sort_keys: true,
            blank_line_groups: false,
            ..Options::default()
        };
        let out = fmt_with(src, opt.clone());
        assert_eq!(
            out,
            "[dependencies]\n# core\nanyhow = \"1\"\n# tools\nrand   = \"0.8\"\nserde  = \"1\"\ntokio  = \"1\"\n"
        );
        assert_eq!(out, fmt_with(&out, opt), "must be idempotent");
    }

    /// Without sorting the option still means "one block": the blank lines go.
    #[test]
    fn blank_lines_are_removed_without_sorting() {
        let src = "[dependencies]\nserde = \"1\"\n\n\ntokio = \"1\"\n\nanyhow = \"1\"\n";
        let opt = Options {
            blank_line_groups: false,
            ..Options::default()
        };
        assert_eq!(
            fmt_with(src, opt),
            "[dependencies]\nserde  = \"1\"\ntokio  = \"1\"\nanyhow = \"1\"\n"
        );
    }

    /// Grouped sorting must be idempotent as well.
    #[test]
    fn grouped_sort_is_idempotent() {
        let opt = Options {
            sort_keys: true,
            ..Options::default()
        };
        let src = "[dependencies]\n# core\ntokio = \"1\"\nserde = \"1\"\n\n# tools\nrand = \"0.8\"\nanyhow = \"1\"\n";
        let once = fmt_with(src, opt.clone());
        let twice = fmt_with(&once, opt);
        assert_eq!(once, twice);
    }

    #[test]
    fn quoted_keys_align() {
        let src = "[target.'cfg(unix)'.dependencies]\na = \"1\"\nlibc = \"0.2\"\n";
        let out = fmt(src);
        assert!(out.contains(r#"a    = "1""#), "{out}");
        assert!(out.contains(r#"libc = "0.2""#), "{out}");
    }

    /// Sections are put into the configured order.
    #[test]
    fn orders_top_level_sections() {
        let src = "[features]\ndefault = []\n\n[package]\nname = \"x\"\n";
        assert_eq!(
            fmt(src),
            "[package]\nname = \"x\"\n\n[features]\ndefault = []\n"
        );
    }

    /// A nested table travels with its top-level section.
    #[test]
    fn nested_tables_follow_their_section() {
        let src = "[dependencies]\na = \"1\"\n\n[package.metadata.docs.rs]\nall-features = true\n\n[package]\nname = \"x\"\n";
        assert_eq!(
            fmt(src),
            "[package]\nname = \"x\"\n\n[package.metadata.docs.rs]\nall-features = true\n\n[dependencies]\na = \"1\"\n"
        );
    }

    /// `[[bin]]` entries move as one block and keep their relative order.
    #[test]
    fn array_of_tables_moves_as_a_unit() {
        let src = "[dependencies]\na = \"1\"\n\n[[bin]]\nname = \"b\"\npath = \"b.rs\"\n\n[[bin]]\nname = \"a\"\npath = \"a.rs\"\n\n[package]\nname = \"x\"\n";
        let out = fmt(src);
        let at = |s: &str| out.find(s).unwrap_or_else(|| panic!("missing {s}\n{out}"));
        assert!(at("[package]") < at("[[bin]]"), "{out}");
        assert!(at("[[bin]]") < at("[dependencies]"), "{out}");
        assert!(at("path = \"b.rs\"") < at("path = \"a.rs\""), "{out}");
    }

    /// A section missing from the list goes to the end and raises one notice.
    #[test]
    fn unknown_section_moves_to_end_and_warns() {
        let src = "[odd]\nx = 1\n\n[package]\nname = \"x\"\n";
        let (out, warnings) = format_with_warnings(src, &Options::default()).unwrap();
        assert_eq!(out, "[package]\nname = \"x\"\n\n[odd]\nx = 1\n");
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert!(warnings[0].contains("section [odd]"), "{warnings:?}");
    }

    /// An empty list disables reordering (and therefore silences the notices).
    #[test]
    fn empty_section_list_disables_reordering() {
        let opt = Options {
            sections: Vec::new(),
            ..Options::default()
        };
        let src = "[features]\ndefault = []\n\n[package]\nname = \"x\"\n";
        let (out, warnings) = format_with_warnings(src, &opt).unwrap();
        assert_eq!(out, "[features]\ndefault = []\n\n[package]\nname = \"x\"\n");
        assert!(warnings.is_empty(), "{warnings:?}");
    }

    /// Reordering is idempotent, and a comment above a header travels with it.
    #[test]
    fn section_order_is_idempotent() {
        let src = "# deps comment\n[dependencies]\na = \"1\"\n\n# package comment\n[package]\nname = \"x\"\n";
        let once = fmt(src);
        assert_eq!(once, fmt(&once));
        assert!(once.starts_with("# package comment\n[package]"), "{once}");
        assert!(once.contains("# deps comment\n[dependencies]"), "{once}");
    }

    /// Key order of every entry line in the output, left-hand side trimmed.
    fn key_order(out: &str) -> Vec<String> {
        out.lines()
            .filter(|l| l.contains('=') && !l.trim_start().starts_with('#'))
            .map(|l| l.split('=').next().unwrap_or("").trim().to_string())
            .collect()
    }

    fn with_keys(section: &str, keys: &[&str]) -> Options {
        let mut opt = Options::default();
        opt.section_keys.insert(
            section.to_string(),
            keys.iter().map(|s| s.to_string()).collect(),
        );
        opt
    }

    #[test]
    fn orders_keys_inside_a_section() {
        let src = "[package]\ndescription = \"d\"\nversion = \"0.1.0\"\nname = \"x\"\nedition = \"2024\"\n";
        let opt = with_keys("package", &["name", "version", "edition", "description"]);
        let out = fmt_with(src, opt);
        assert_eq!(
            key_order(&out),
            ["name", "version", "edition", "description"],
            "{out}"
        );
        // Still aligned to one column
        assert!(out.contains("description = \"d\""), "{out}");
    }

    /// An explicit key order wins over `sort_keys`, which would otherwise
    /// re-alphabetize the table right after.
    #[test]
    fn explicit_key_order_beats_sort_keys() {
        let src = "[package]\ndescription = \"d\"\nname = \"x\"\nversion = \"0.1.0\"\n";
        let mut opt = with_keys("package", &["name", "version", "description"]);
        opt.sort_keys = true;
        let out = fmt_with(src, opt);
        assert_eq!(key_order(&out), ["name", "version", "description"], "{out}");
    }

    /// Keys outside the list go to the end, in their original relative order,
    /// and each one is reported.
    #[test]
    fn unknown_key_in_section_moves_to_end_and_warns() {
        let src = "[package]\npublish = false\nname = \"x\"\nversion = \"0.1.0\"\n";
        let opt = with_keys("package", &["name", "version"]);
        let (out, warnings) = format_with_warnings(src, &opt).unwrap();
        assert_eq!(key_order(&out), ["name", "version", "publish"], "{out}");
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert!(
            warnings[0].contains("key `publish` in [package]"),
            "{warnings:?}"
        );
    }

    /// Every `[[bin]]` entry carries the same fields, so all of them are ordered.
    #[test]
    fn array_of_tables_keys_are_ordered() {
        let src =
            "[[bin]]\npath = \"a.rs\"\nname = \"a\"\n\n[[bin]]\npath = \"b.rs\"\nname = \"b\"\n";
        let opt = with_keys("bin", &["name", "path"]);
        let out = fmt_with(src, opt);
        assert_eq!(key_order(&out), ["name", "path", "name", "path"], "{out}");
    }

    #[test]
    fn section_key_order_is_idempotent() {
        let opt = with_keys("package", &["name", "version", "edition"]);
        let src = "[package]\nedition = \"2024\"\nname = \"x\"\nversion = \"0.1.0\"\n";
        let once = fmt_with(src, opt.clone());
        assert_eq!(once, fmt_with(&once, opt));
    }
}
