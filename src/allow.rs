//! Plain-text allowlist for existing architectural debt and deliberate
//! exceptions. One `<lint> <key>` per line; the comment lines directly above
//! an entry are its reason. Fixing an allowed entry never fails the check.
//!
//! A circle is allowed by its edges, `<lint> <user> -> <used>`, so an edge
//! added to an allowed circle is reported. An entry that lists a circle's
//! members, as earlier versions wrote, allows every edge between them until
//! `--update-allow` replaces it.

use std::collections::{BTreeSet, HashSet};
use std::path::Path;

use crate::Error;
use crate::lint::{Diagnostic, Edge, Lint, key};
use crate::selection::Selection;

type Entry = (Lint, String);

#[derive(Debug, Clone, PartialEq, Eq)]
enum Line {
    Entry(Lint, String),
    /// A comment or a blank line.
    Other(String),
}

#[derive(Debug, Default)]
pub struct AllowList {
    lines: Vec<Line>,
    /// The entries again, to look up by.
    entries: HashSet<Entry>,
    /// The entries that list a circle's members.
    circles: Vec<(Lint, HashSet<String>)>,
}

/// What an update did to the file.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Update {
    pub written: usize,
    /// The entries of the selection.
    pub selected: usize,
    /// Reasons that went with the entries they were written for.
    pub dropped_reasons: Vec<String>,
}

impl AllowList {
    pub fn read(path: &Path) -> Result<AllowList, Error> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| Error::new(format!("{}: {e}", path.display())))?;
        AllowList::parse(&text).map_err(|line| {
            Error::new(format!(
                "{}:{line}: invalid allowlist entry",
                path.display()
            ))
        })
    }

    /// The file at `path`, or an empty one if there is none.
    pub fn read_if_present(path: &Path) -> Result<AllowList, Error> {
        if path.exists() {
            AllowList::read(path)
        } else {
            Ok(AllowList::default())
        }
    }

    pub fn write(&self, path: &Path) -> Result<(), Error> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| Error::new(format!("{}: {e}", parent.display())))?;
        }
        std::fs::write(path, self.to_text())
            .map_err(|e| Error::new(format!("{}: {e}", path.display())))
    }

    pub fn parse(text: &str) -> Result<AllowList, usize> {
        let mut lines = Vec::new();
        for (index, line) in text.lines().enumerate() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                lines.push(Line::Other(trimmed.to_owned()));
                continue;
            }
            let (lint, key) = trimmed
                .split_once(' ')
                .and_then(|(lint, key)| Some((Lint::parse(lint)?, key.trim())))
                .filter(|(_, key)| !key.is_empty())
                .ok_or(index + 1)?;
            lines.push(Line::Entry(lint, key.to_owned()));
        }
        Ok(AllowList::from_lines(lines))
    }

    fn from_lines(lines: Vec<Line>) -> AllowList {
        let mut entries = HashSet::new();
        let mut circles = Vec::new();
        for line in &lines {
            let Line::Entry(lint, key) = line else {
                continue;
            };
            if entries.insert((*lint, key.clone())) && names_circle(*lint, key) {
                let members = key::members(*lint, key).into_iter().map(str::to_owned);
                circles.push((*lint, members.collect()));
            }
        }
        AllowList {
            lines,
            entries,
            circles,
        }
    }

    pub fn to_text(&self) -> String {
        self.lines
            .iter()
            .map(|line| match line {
                Line::Entry(lint, key) => format!("{} {key}\n", lint.name()),
                Line::Other(text) => format!("{text}\n"),
            })
            .collect()
    }

    pub fn allows(&self, diagnostic: &Diagnostic) -> bool {
        self.entries
            .contains(&(diagnostic.lint, diagnostic.key.clone()))
            || (!diagnostic.edges().is_empty()
                && diagnostic
                    .edges()
                    .iter()
                    .all(|edge| self.allows_edge(diagnostic.lint, edge)))
    }

    /// Reports a circle that some entries allow a part of by the edges they
    /// leave out.
    pub fn report_unlisted(&self, diagnostic: &mut Diagnostic) {
        let lint = diagnostic.lint;
        let listed: HashSet<String> = diagnostic
            .edges()
            .iter()
            .filter(|edge| self.allows_edge(lint, edge))
            .map(Edge::key)
            .collect();
        if !listed.is_empty() {
            diagnostic.report_edges("the allow file does not list", |edge| {
                !listed.contains(&edge.key())
            });
        }
    }

    /// Whether an entry names `edge` itself.
    pub fn has_edge(&self, lint: Lint, edge: &Edge) -> bool {
        self.entries.contains(&(lint, edge.key()))
    }

    pub fn allows_edge(&self, lint: Lint, edge: &Edge) -> bool {
        self.has_edge(lint, edge)
            || self.circles.iter().any(|(circle, members)| {
                *circle == lint && members.contains(&edge.user) && members.contains(&edge.used)
            })
    }

    /// The entries of `selection` that nothing in `diagnostics`, what the
    /// selection found, needs any more.
    pub fn fixed_count(&self, diagnostics: &[Diagnostic], selection: &Selection) -> usize {
        let needed = needed(diagnostics);
        self.entries
            .iter()
            .filter(|(lint, key)| {
                selection.holds(*lint, key) && !is_needed(&needed, diagnostics, *lint, key)
            })
            .count()
    }

    /// The entries that `before` does not have, as a list of its own, and the
    /// reason of each.
    pub fn added_since(&self, before: &AllowList) -> (AllowList, Vec<Exception>) {
        let mut seen = HashSet::new();
        let exceptions: Vec<Exception> = self
            .lines
            .iter()
            .enumerate()
            .filter_map(|(at, line)| {
                let Line::Entry(lint, key) = line else {
                    return None;
                };
                let entry = (*lint, key.clone());
                (!before.entries.contains(&entry) && seen.insert(entry)).then(|| Exception {
                    lint: *lint,
                    key: key.clone(),
                    reason: self.reason(at),
                })
            })
            .collect();
        let lines = exceptions
            .iter()
            .map(|exception| Line::Entry(exception.lint, exception.key.clone()))
            .collect();
        (AllowList::from_lines(lines), exceptions)
    }

    /// The first of the comment lines directly above the entry at `at`.
    fn reason_start(&self, at: usize) -> usize {
        let is_reason = |line: &Line| {
            matches!(line, Line::Other(text)
                if !text.is_empty() && !HEADER.contains(&text.as_str()))
        };
        let above = self.lines[..at].iter().rev().take_while(|l| is_reason(l));
        at - above.count()
    }

    fn reason(&self, at: usize) -> Option<String> {
        let words: Vec<&str> = self.lines[self.reason_start(at)..at]
            .iter()
            .filter_map(|line| match line {
                Line::Other(text) => Some(text.trim_start_matches('#').trim()),
                Line::Entry(..) => None,
            })
            .filter(|text| !text.is_empty())
            .collect();
        (!words.is_empty()).then(|| words.join(" "))
    }

    /// Makes the entries of `selection` those that `diagnostics`, what it
    /// found, need. Other entries, their order and every comment stay, but for
    /// the reasons of entries that go.
    pub fn update(&mut self, diagnostics: &[Diagnostic], selection: &Selection) -> Update {
        if self.lines.is_empty() {
            self.lines = HEADER
                .into_iter()
                .chain([""])
                .map(|text| Line::Other(text.to_owned()))
                .collect();
        }
        let needed = needed(diagnostics);
        let mut update = Update {
            selected: needed.len(),
            ..Update::default()
        };
        // What replaces a circle's members takes over the reason they had.
        let mut inherited: Vec<(Lint, HashSet<String>, Vec<Line>)> = Vec::new();
        let mut at = 0;
        while at < self.lines.len() {
            let Line::Entry(lint, key) = self.lines[at].clone() else {
                at += 1;
                continue;
            };
            let stays = needed.contains(&(lint, key.clone())) || !selection.holds(lint, &key);
            if stays {
                at += 1;
                continue;
            }
            let start = self.reason_start(at);
            let text = self.reason(at);
            let mut removed: Vec<Line> = self.lines.drain(start..=at).collect();
            removed.pop();
            at = start;
            if names_circle(lint, &key) && is_needed(&needed, diagnostics, lint, &key) {
                let members = key::members(lint, &key).into_iter().map(str::to_owned);
                inherited.push((lint, members.collect(), removed));
            } else if let Some(text) = text {
                update
                    .dropped_reasons
                    .push(format!("{} {key}: {text}", lint.name()));
            }
        }
        for (lint, key) in &needed {
            if self.has_line(*lint, key) {
                continue;
            }
            let mut lines = Vec::new();
            if let Some((user, used)) = key::edge(*lint, key) {
                let heir = inherited.iter_mut().find(|(circle, members, _)| {
                    circle == lint && members.contains(user) && members.contains(used)
                });
                lines.extend(
                    heir.map(|(.., reason)| std::mem::take(reason))
                        .into_iter()
                        .flatten(),
                );
            }
            lines.push(Line::Entry(*lint, key.clone()));
            let place = self.place(*lint, key);
            self.lines.splice(place..place, lines);
        }
        *self = AllowList::from_lines(std::mem::take(&mut self.lines));
        update.written = self.entries.len();
        update
    }

    fn has_line(&self, lint: Lint, key: &str) -> bool {
        self.lines
            .iter()
            .any(|line| matches!(line, Line::Entry(l, k) if *l == lint && k == key))
    }

    /// Where a new entry goes: after the last that sorts before it, so a
    /// sorted file stays sorted and no entry comes between another and its
    /// reason.
    fn place(&self, lint: Lint, key: &str) -> usize {
        let before = self
            .lines
            .iter()
            .rposition(|line| matches!(line, Line::Entry(l, k) if (*l, k.as_str()) < (lint, key)));
        if let Some(at) = before {
            return at + 1;
        }
        let first = self
            .lines
            .iter()
            .position(|line| matches!(line, Line::Entry(..)));
        first.map_or(self.lines.len(), |at| self.reason_start(at))
    }
}

/// An entry that a change added to the allow file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Exception {
    pub lint: Lint,
    pub key: String,
    pub reason: Option<String>,
}

/// What a new file starts with. It is no entry's reason.
const HEADER: [&str; 2] = [
    concat!(
        "# Existing architectural debt suppressed by `",
        env!("CARGO_BIN_NAME"),
        " --allow`."
    ),
    "# Fixing an entry here never fails CI; new issues not listed here fail.",
];

/// Whether the entry lists a circle's members, not one of its edges.
fn names_circle(lint: Lint, key: &str) -> bool {
    lint.is_circle() && key::edge(lint, key).is_none()
}

/// The entries that allow `diagnostics`.
fn needed(diagnostics: &[Diagnostic]) -> BTreeSet<Entry> {
    diagnostics
        .iter()
        .flat_map(|diagnostic| {
            let keys: Vec<String> = if diagnostic.edges().is_empty() {
                vec![diagnostic.key.clone()]
            } else {
                diagnostic.edges().iter().map(Edge::key).collect()
            };
            keys.into_iter().map(|key| (diagnostic.lint, key))
        })
        .collect()
}

/// Whether the entry `lint key` still allows something.
fn is_needed(needed: &BTreeSet<Entry>, found: &[Diagnostic], lint: Lint, key: &str) -> bool {
    if needed.contains(&(lint, key.to_owned())) {
        return true;
    }
    if !names_circle(lint, key) {
        return false;
    }
    let members: HashSet<&str> = key::members(lint, key).into_iter().collect();
    found
        .iter()
        .filter(|diagnostic| diagnostic.lint == lint)
        .flat_map(Diagnostic::edges)
        .any(|edge| members.contains(edge.user.as_str()) && members.contains(edge.used.as_str()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lint::Picture;
    use crate::model::Model;

    fn circle(lint: Lint, edges: &[(&str, &str)]) -> Diagnostic {
        let members: BTreeSet<&str> = edges.iter().map(|(user, _)| *user).collect();
        Diagnostic {
            lint,
            key: members.into_iter().collect::<Vec<_>>().join(","),
            message: String::new(),
            location: None,
            notes: vec![],
            picture: Picture::Circle {
                steps: vec![],
                rest: None,
                edges: edges.iter().map(|(a, b)| Edge::sample(a, b)).collect(),
            },
        }
    }

    fn leak(key: &str) -> Diagnostic {
        Diagnostic {
            lint: Lint::FieldLeak,
            key: key.to_owned(),
            picture: Picture::None,
            ..circle(Lint::FieldLeak, &[])
        }
    }

    /// The text after an update by `found`, and what the update dropped.
    fn updated(text: &str, found: &[Diagnostic]) -> (String, Vec<String>) {
        let model = Model::default();
        let selection = Selection::new(&model, None, &[], &[]).unwrap();
        let mut allow = AllowList::parse(text).unwrap();
        let update = allow.update(found, &selection);
        (allow.to_text(), update.dropped_reasons)
    }

    #[test]
    fn a_circle_is_allowed_by_its_edges_or_its_members() {
        let circle = |edges| circle(Lint::Tangle, edges);
        let edges = AllowList::parse("tangle a -> b\ntangle b -> a\n").unwrap();
        assert!(edges.allows(&circle(&[("a", "b"), ("b", "a")])));
        assert!(!edges.allows(&circle(&[("a", "b"), ("b", "c"), ("c", "a")])));

        let members = AllowList::parse("tangle a,b,c\n").unwrap();
        assert!(members.allows(&circle(&[("a", "b"), ("b", "a")])));
        assert!(!members.allows(&circle(&[("a", "d"), ("d", "a")])));
        let modules = AllowList::parse("module-cycle a,b,c\n").unwrap();
        assert!(!modules.allows(&circle(&[("a", "b"), ("b", "a")])));
    }

    #[test]
    fn a_comma_inside_a_members_name_splits_nothing() {
        let run = "a::<(A, B) as T>::run";
        let allow = AllowList::parse(&format!("tangle {run},a::X\n")).unwrap();
        assert!(allow.allows(&circle(Lint::Tangle, &[(run, "a::X"), ("a::X", run)])));
        let other = "a::<(A, C) as T>::run";
        assert!(!allow.allows(&circle(Lint::Tangle, &[(other, "a::X"), ("a::X", other)])));
    }

    #[test]
    fn a_removed_lint_is_an_invalid_entry() {
        let error = AllowList::parse("field-leak a::T::x\nchatty-seam a -> b\n");
        assert_eq!(error.err(), Some(2));
    }

    #[test]
    fn an_update_keeps_comments_and_drops_the_reason_of_what_is_fixed() {
        let text = "# Ours.\n\n# billing: until the split\nfield-leak a::T::x\n\n\
                    # storage: gone soon\nfield-leak b::T::y\n# end\n";
        let (after, dropped) = updated(text, &[leak("a::T::x"), leak("a::T::z")]);
        assert_eq!(
            after,
            "# Ours.\n\n# billing: until the split\nfield-leak a::T::x\n\
             field-leak a::T::z\n\n# end\n"
        );
        assert_eq!(dropped, ["field-leak b::T::y: storage: gone soon"]);
    }

    #[test]
    fn an_update_lists_the_edges_of_a_circle_listed_by_its_members() {
        let text = "# core: known\nmodule-cycle a,b\n";
        let found = [circle(Lint::ModuleCycle, &[("a", "b"), ("b", "a")])];
        let (after, dropped) = updated(text, &found);
        assert_eq!(
            after,
            "# core: known\nmodule-cycle a -> b\nmodule-cycle b -> a\n"
        );
        assert_eq!(dropped, Vec::<String>::new());
        assert_eq!(updated(&after, &found).0, after);
    }

    #[test]
    fn a_new_file_is_sorted_under_its_header() {
        let (text, _) = updated("", &[leak("b"), leak("a")]);
        assert!(
            text.ends_with("fail.\n\nfield-leak a\nfield-leak b\n"),
            "{text}"
        );
        // The header of a file from before is not the first entry's reason.
        let old = format!("{}\nfield-leak a\n", HEADER.join("\n"));
        assert_eq!(
            updated(&old, &[leak("b")]).0,
            old.replace("leak a", "leak b")
        );
    }

    #[test]
    fn an_added_entry_comes_with_its_reason() {
        let before = AllowList::parse("field-leak a\n").unwrap();
        let after = "field-leak a\n# billing: wire format,\n# see #12\nfield-leak b\n";
        let (added, exceptions) = AllowList::parse(after).unwrap().added_since(&before);
        assert!(added.allows(&leak("b")) && !added.allows(&leak("a")));
        assert_eq!(exceptions.len(), 1);
        let reason = exceptions[0].reason.as_deref();
        assert_eq!(reason, Some("billing: wire format, see #12"));
    }
}
