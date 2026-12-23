//! `rustc`/`clippy`-style diagnostic formatting, in color when stdout is a
//! terminal, with a picture under each report.

mod picture;
mod sarif;

use std::fmt::Write;
use std::io::IsTerminal;
use std::path::PathBuf;

use serde_json::{Value, json};

use crate::lint::{Diagnostic, Edge};
use crate::{Error, TOOL};

/// The version of the JSON output. A field can be added under the same
/// version; one that goes or changes its meaning makes a new version.
const SCHEMA_VERSION: u32 = 1;

/// What a run found, to be written out.
pub struct Report {
    /// Where the files are that locations are relative to.
    pub root: PathBuf,
    /// The findings that fail the check.
    pub reported: Vec<Diagnostic>,
    /// How many allowed entries nothing needs any more.
    pub fixed_allowed: usize,
    pub allow_path: Option<String>,
}

pub fn render(report: &Report) -> String {
    let paint = Paint(stdout_has_color());
    let mut out = String::new();
    for diagnostic in &report.reported {
        write_diagnostic(&mut out, diagnostic, &paint);
    }

    if report.fixed_allowed > 0
        && let Some(path) = &report.allow_path
    {
        let fixed = report.fixed_allowed;
        let noun = if fixed == 1 { "entry" } else { "entries" };
        let _ = writeln!(
            out,
            "{} {fixed} allowed {noun} in {path} are now fixed (run `{TOOL} --update-allow {path}` \
             with this run's other arguments to tighten it)",
            paint.bold("note:")
        );
    }
    if report.reported.is_empty() {
        let _ = writeln!(out, "{TOOL}: {}", paint.ok("ok"));
    } else {
        let count = report.reported.len();
        let noun = if count == 1 { "error" } else { "errors" };
        let count = format!("{count} {noun}");
        let _ = writeln!(out, "{TOOL}: {}, well done!", paint.error(&count));
    }
    out
}

fn write_diagnostic(out: &mut String, diagnostic: &Diagnostic, paint: &Paint) {
    let _ = writeln!(
        out,
        "{}{}",
        paint.error(&format!("error[{}]", diagnostic.lint.name())),
        paint.bold(&format!(": {}", diagnostic.message))
    );
    if let Some(place) = place(diagnostic) {
        let _ = writeln!(out, "  {} {place}", paint.gutter("-->"));
    }
    for note in &diagnostic.notes {
        let _ = writeln!(
            out,
            "  {} {} {note}",
            paint.gutter("="),
            paint.bold("note:")
        );
    }
    for line in picture::draw(&diagnostic.picture, paint) {
        let _ = writeln!(out, "{line}");
    }
    out.push('\n');
}

/// rustc's shape (`file:line:column`), so terminals and editors link it.
fn place(diagnostic: &Diagnostic) -> Option<String> {
    let location = diagnostic.location.as_ref()?;
    Some(format!("{}:{}:1", location.file, location.line))
}

/// Like cargo: `CARGO_TERM_COLOR=always|never` decides, then `NO_COLOR`, then
/// whether stdout is a terminal.
fn stdout_has_color() -> bool {
    match std::env::var("CARGO_TERM_COLOR").as_deref() {
        Ok("always") => true,
        Ok("never") => false,
        _ => {
            std::env::var_os("NO_COLOR").is_none_or(|value| value.is_empty())
                && std::io::stdout().is_terminal()
        }
    }
}

pub fn render_json(report: &Report) -> String {
    let all = |diagnostics: &[Diagnostic]| -> Vec<Value> {
        diagnostics.iter().map(diagnostic_json).collect()
    };
    let mut out = json!({
        "schema_version": SCHEMA_VERSION,
        "ok": report.reported.is_empty(),
        "count": report.reported.len(),
        "fixed_allowed": report.fixed_allowed,
        "diagnostics": all(&report.reported),
    });
    if let Some(path) = &report.allow_path {
        out["allow_path"] = json!(path);
    }
    serde_json::to_string_pretty(&out).expect("diagnostics serialize to JSON") + "\n"
}

fn diagnostic_json(diagnostic: &Diagnostic) -> Value {
    let mut out = json!({
        "lint": diagnostic.lint.name(),
        "key": diagnostic.key,
        "message": diagnostic.message,
        "notes": diagnostic.notes,
    });
    if let Some(location) = &diagnostic.location {
        out["file"] = json!(location.file);
        out["line"] = json!(location.line);
    } else {
        out["file"] = Value::Null;
        out["line"] = Value::Null;
    }
    if !diagnostic.edges().is_empty() {
        let edges: Vec<Value> = diagnostic.edges().iter().map(edge_json).collect();
        out["edges"] = json!(edges);
    }
    out
}

fn edge_json(edge: &Edge) -> Value {
    let mut out = json!({
        "from": edge.user,
        "to": edge.used,
        "file": edge.site.file,
        "line": edge.site.line,
        "items": edge.items,
    });
    if let Some(new) = edge.new {
        out["new"] = json!(new);
    }
    out
}

pub fn render_sarif(report: &Report) -> Result<String, Error> {
    sarif::render(&report.root, &report.reported)
}

/// rustc's colors: bold red errors, bold blue gutter, bold green success.
struct Paint(bool);

impl Paint {
    fn error(&self, text: &str) -> String {
        self.sgr("1;31", text)
    }

    fn gutter(&self, text: &str) -> String {
        self.sgr("1;34", text)
    }

    fn ok(&self, text: &str) -> String {
        self.sgr("1;32", text)
    }

    fn bold(&self, text: &str) -> String {
        self.sgr("1", text)
    }

    fn sgr(&self, code: &str, text: &str) -> String {
        if self.0 {
            format!("\x1b[{code}m{text}\x1b[0m")
        } else {
            text.to_owned()
        }
    }
}
