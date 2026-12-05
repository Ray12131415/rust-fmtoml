//! `cargo-fmtoml`: a `cargo fmtoml` subcommand that formats TOML with
//! whole-table key alignment and a canonical section order.
//!
//! Unlike wrapping `taplo`, layout is done directly on `toml_edit`'s lossless
//! syntax tree, so a value that spans multiple lines does not break the `=`
//! alignment of the other entries in the same table.

pub mod config;
pub mod format;

pub use config::{Config, Layer, Loaded, ManifestInfo, Options};
pub use format::{format_str, format_with_warnings};
