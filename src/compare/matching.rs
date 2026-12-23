//! Which findings of the head were already in the base. A key names a place,
//! and a change moves places, so findings are matched by several signs, the
//! surest first; `docs/comparison.md` says what each means for an author.

use std::collections::{HashMap, HashSet};

use super::changes::{Changes, Origin};
use crate::Error;
use crate::lint::{Diagnostic, Edge, Lint, Location, Picture, key};

/// A finding, by what can be recognized of it on the other side.
struct Trace<'a> {
    of: &'a Diagnostic,
    /// Its key as the base would write it, without the number that tells
    /// findings under one name apart.
    name: String,
    /// The key without the file or module it starts with.
    tail: &'a str,
    /// The line it is at.
    text: Option<String>,
}

/// By each finding of the head, whether the change added it. The findings the
/// change added say so in their notes, and are where it added them. Then the
/// findings of the base that are gone.
pub struct Matched {
    pub is_new: Vec<bool>,
    pub resolved: Vec<Diagnostic>,
}

/// The head's findings against the base's `found` and `dependencies`.
pub fn matched(
    changes: &mut Changes,
    head: &mut [Diagnostic],
    found: Vec<Diagnostic>,
    dependencies: &HashSet<(Lint, String, String)>,
) -> Result<Matched, Error> {
    let mut is_new = vec![true; head.len()];
    let mut gone = vec![true; found.len()];
    match_circles(changes, head, &found, dependencies, &mut is_new, &mut gone);
    match_copies(changes, head, &found, &mut is_new, &mut gone)?;
    match_places(changes, head, &found, &mut is_new, &mut gone)?;
    let resolved = found
        .into_iter()
        .zip(gone)
        .filter_map(|(finding, gone)| gone.then_some(finding))
        .collect();
    Ok(Matched { is_new, resolved })
}

fn is_place(diagnostic: &Diagnostic) -> bool {
    diagnostic.edges().is_empty() && !matches!(diagnostic.picture, Picture::Copies(_))
}

/// A circle is new by its new edges: a change can add one to a circle that is
/// as old as the repository, and close a circle through files it leaves alone.
fn match_circles(
    changes: &Changes,
    head: &mut [Diagnostic],
    found: &[Diagnostic],
    dependencies: &HashSet<(Lint, String, String)>,
    is_new: &mut [bool],
    gone: &mut [bool],
) {
    let moved = MovedThings::new(changes, head, found);
    let base_ends = |lint: Lint, edge: &Edge| {
        [&edge.user, &edge.used].map(|end| moved.base_name(changes, lint, end))
    };
    let circles: Vec<(usize, &Diagnostic, HashSet<&str>)> = found
        .iter()
        .enumerate()
        .filter(|(_, old)| !old.edges().is_empty())
        .map(|(at, old)| {
            (
                at,
                old,
                key::members(old.lint, &old.key).into_iter().collect(),
            )
        })
        .collect();
    for (at, diagnostic) in head.iter_mut().enumerate() {
        if diagnostic.edges().is_empty() {
            continue;
        }
        let lint = diagnostic.lint;
        let members: HashSet<String> = key::members(lint, &diagnostic.key)
            .into_iter()
            .map(|member| moved.base_name(changes, lint, member))
            .collect();
        let mut within_old = false;
        for (old_at, old, old_members) in &circles {
            let shared = members
                .iter()
                .filter(|member| old_members.contains(member.as_str()))
                .count();
            if old.lint == lint && shared > 1 {
                gone[*old_at] = false;
                within_old |= shared == members.len();
            }
        }
        let is_added = |edge: &Edge| {
            let [user, used] = base_ends(lint, edge);
            // Two things that were one, or are now in one module, only moved.
            user != used && !dependencies.contains(&(lint, user, used))
        };
        let added: HashSet<String> = diagnostic
            .edges()
            .iter()
            .filter(|edge| is_added(edge))
            .map(Edge::key)
            .collect();
        is_new[at] = !added.is_empty() || !within_old;
        if !added.is_empty() {
            diagnostic.report_edges("this change adds", |edge| added.contains(&edge.key()));
        }
    }
}

/// The things a tangle names whose module changed because they moved from one
/// module to another that both sides have.
struct MovedThings(HashMap<String, String>);

impl MovedThings {
    fn new(changes: &Changes, head: &[Diagnostic], found: &[Diagnostic]) -> MovedThings {
        let things = |diagnostics: &[Diagnostic]| -> HashSet<String> {
            diagnostics
                .iter()
                .filter(|diagnostic| diagnostic.lint == Lint::Tangle)
                .flat_map(|diagnostic| {
                    key::members(diagnostic.lint, &diagnostic.key)
                        .into_iter()
                        .map(str::to_owned)
                        .collect::<Vec<_>>()
                })
                .collect()
        };
        let (new, old) = (things(head), things(found));
        let new: HashMap<String, String> = new
            .into_iter()
            .map(|thing| (changes.base_name(&thing), thing))
            .collect();
        let mut left: HashMap<&str, Vec<&String>> = HashMap::new();
        for thing in old.iter().filter(|thing| !new.contains_key(*thing)) {
            left.entry(changes.base_tail(Lint::Tangle, thing))
                .or_default()
                .push(thing);
        }
        let mut moved = HashMap::new();
        for (name, thing) in new.iter().filter(|(name, _)| !old.contains(*name)) {
            let tail = changes.head_tail(Lint::Tangle, thing);
            if let Some([only]) = left.get(tail).map(Vec::as_slice) {
                moved.insert(name.clone(), (*only).clone());
            }
        }
        MovedThings(moved)
    }

    fn base_name(&self, changes: &Changes, lint: Lint, name: &str) -> String {
        let name = changes.base_name(name);
        match self.0.get(&name) {
            Some(old) if lint == Lint::Tangle => old.clone(),
            _ => name,
        }
    }
}

/// A clone is new by its new copies; one with fewer copies is not.
fn match_copies(
    changes: &mut Changes,
    head: &mut [Diagnostic],
    found: &[Diagnostic],
    is_new: &mut [bool],
    gone: &mut [bool],
) -> Result<(), Error> {
    let current: HashSet<String> = copies(head)
        .map(|(_, name, _)| changes.base_path_name(name))
        .collect();
    let clones: Vec<(usize, Vec<&str>)> = found
        .iter()
        .enumerate()
        .filter(|(_, old)| matches!(old.picture, Picture::Copies(_)))
        .map(|(at, old)| (at, key::members(old.lint, &old.key)))
        .collect();
    for (at, diagnostic) in head.iter_mut().enumerate() {
        let Picture::Copies(copies) = &diagnostic.picture else {
            continue;
        };
        let mut best: Option<Vec<usize>> = None;
        for (old_at, old) in &clones {
            // A copy is in the old group by its name, or by its function's
            // name if the group's copy of that name is no longer where it was.
            let added: Vec<usize> = copies
                .iter()
                .enumerate()
                .filter(|(_, (name, _))| {
                    let base = changes.base_path_name(name);
                    let function = changes.head_tail(diagnostic.lint, name);
                    !old.iter().any(|&other| {
                        other == base
                            || (!current.contains(other)
                                && changes.base_tail(diagnostic.lint, other) == function)
                    })
                })
                .map(|(index, _)| index)
                .collect();
            if added.len() < copies.len() {
                gone[*old_at] = false;
                if best.as_ref().is_none_or(|best| added.len() < best.len()) {
                    best = Some(added);
                }
            }
        }
        let candidates = best.unwrap_or_else(|| (0..copies.len()).collect());
        is_new[at] = !candidates.is_empty();
        // Reported where the change wrote a copy, not at the oldest one.
        let mut written = None;
        for at in candidates {
            let site = &copies[at].1;
            if !matches!(changes.origin(site)?, Origin::Line(_)) {
                written = Some(site.clone());
                break;
            }
        }
        if let Some(site) = written
            && let Some(old) = diagnostic.location.replace(site.clone())
            && old != site
        {
            let own = format!("{}:{}:1: ", site.file, site.line);
            diagnostic.notes.retain(|note| !note.starts_with(&own));
            diagnostic
                .notes
                .insert(0, format!("{}:{}:1: also here", old.file, old.line));
        }
    }
    Ok(())
}

fn copies(diagnostics: &[Diagnostic]) -> impl Iterator<Item = (Lint, &str, &Location)> {
    diagnostics.iter().flat_map(|diagnostic| {
        let copies = match &diagnostic.picture {
            Picture::Copies(copies) => copies.as_slice(),
            _ => &[],
        };
        copies
            .iter()
            .map(|(name, site)| (diagnostic.lint, name.as_str(), site))
    })
}

/// Every other finding is at one place.
fn match_places(
    changes: &mut Changes,
    head: &[Diagnostic],
    found: &[Diagnostic],
    is_new: &mut [bool],
    gone: &mut [bool],
) -> Result<(), Error> {
    let of_places = |diagnostics: &[Diagnostic]| -> Vec<usize> {
        (0..diagnostics.len())
            .filter(|&at| is_place(&diagnostics[at]))
            .collect()
    };
    let mut new = of_places(head);
    let mut old = of_places(found);
    let mut origins = HashMap::new();
    for &at in &new {
        if let Some(location) = &head[at].location {
            origins.insert(at, changes.origin(location)?);
        }
    }
    let head = head
        .iter()
        .map(|finding| Trace::of_head(changes, finding))
        .collect::<Result<Vec<_>, _>>()?;
    let base = found
        .iter()
        .map(|finding| Trace::of_base(changes, finding))
        .collect::<Result<Vec<_>, _>>()?;
    let same_file =
        |new: &Trace, old: &Trace| new.file().map(|file| changes.base_file(file)) == old.file();
    let same_line = |at: usize, new: &Trace, old: &Trace| {
        origins.get(&at).copied() == old.line().map(Origin::Line) && same_file(new, old)
    };
    let replaces = |at: usize, new: &Trace, old: &Trace| {
        let replaced = match origins.get(&at) {
            Some(&Origin::Replaced(from, to)) => from..to,
            _ => return false,
        };
        same_file(new, old) && old.line().is_some_and(|line| replaced.contains(&line))
    };
    type Sign<'s> = Box<dyn Fn(usize, &Trace, &Trace) -> bool + 's>;
    let signs: [Sign; 7] = [
        // The line is untouched, whatever happened around it.
        Box::new(|at, new, old| same_line(at, new, old) && new.name == old.name),
        Box::new(same_line),
        // The same name and the same code, as when a line moved in a function.
        Box::new(|_, new, old| new.name == old.name && new.text == old.text),
        // The same name, and the line was edited where it stood.
        Box::new(|at, new, old| new.name == old.name && replaces(at, new, old)),
        // The same name, where a name has one finding.
        Box::new(|_, new, old| new.name == old.name && !new.of.lint.numbers_sites()),
        // The same code under the same name in another file or module.
        Box::new(|_, new, old| {
            !new.tail.is_empty()
                && new.tail == old.tail
                && (shown(new) == shown(old) || names_type(new.of.lint))
        }),
        // The same declaration with another name.
        Box::new(|at, new, old| replaces(at, new, old) && is_renaming(new, old)),
    ];
    for sign in signs {
        new.retain(|&at| {
            let same = old.iter().position(|&other| {
                head[at].of.lint == base[other].of.lint && sign(at, &head[at], &base[other])
            });
            let Some(same) = same else { return true };
            gone[old.remove(same)] = false;
            is_new[at] = false;
            false
        });
    }
    Ok(())
}

/// `name`, which can say `<name> -> <module>`, as the base would write it.
fn renamed(changes: &Changes, lint: Lint, name: &str) -> String {
    if lint.keyed_by_path() {
        return changes.base_path_name(name);
    }
    match name.split_once(" -> ") {
        Some((from, to)) => format!("{} -> {}", changes.base_name(from), changes.base_name(to)),
        None => changes.base_name(name),
    }
}

impl<'a> Trace<'a> {
    fn of_head(changes: &'a Changes, of: &'a Diagnostic) -> Result<Trace<'a>, Error> {
        let key = key::unnumbered(of.lint, &of.key);
        let line = |location: &Location| changes.head_line(location);
        Ok(Trace {
            name: renamed(changes, of.lint, key),
            tail: changes.head_tail(of.lint, key),
            text: of.location.as_ref().map(line).transpose()?,
            of,
        })
    }

    fn of_base(changes: &'a Changes, of: &'a Diagnostic) -> Result<Trace<'a>, Error> {
        let key = key::unnumbered(of.lint, &of.key);
        let line = |location: &Location| changes.base_line(location);
        Ok(Trace {
            name: key.to_owned(),
            tail: changes.base_tail(of.lint, key),
            text: of.location.as_ref().map(line).transpose()?,
            of,
        })
    }

    fn file(&self) -> Option<&str> {
        self.of
            .location
            .as_ref()
            .map(|location| location.file.as_str())
    }

    fn line(&self) -> Option<u32> {
        self.of.location.as_ref().map(|location| location.line)
    }
}

/// A declaration without the words that say who may use it: moving a function
/// to another file often has to change them.
fn shown<'a>(finding: &'a Trace) -> &'a str {
    let mut rest = finding.text.as_deref().unwrap_or("");
    loop {
        let before = rest;
        for word in ["pub ", "export ", "default ", "pub(crate) ", "pub(super) "] {
            rest = rest.strip_prefix(word).unwrap_or(rest).trim_start();
        }
        if rest == before {
            return rest;
        }
    }
}

/// Whether the lint reports a type, whose name alone tells it from others.
fn names_type(lint: Lint) -> bool {
    matches!(
        lint,
        Lint::FieldLeak | Lint::SpeculativeAbstraction | Lint::ThinWrapper
    )
}

/// Whether `new` reads as `old` does but for the last part of its name.
fn is_renaming(new: &Trace, old: &Trace) -> bool {
    let last = |trace: &Trace| -> String {
        let end = trace.tail.split('#').next().unwrap_or(trace.tail);
        let end = end.split(" -> ").next().unwrap_or(end);
        end.rsplit(|c: char| !(c.is_alphanumeric() || c == '_' || c == '$'))
            .next()
            .unwrap_or(end)
            .to_owned()
    };
    let (new_name, old_name) = (last(new), last(old));
    let (Some(new_text), Some(old_text)) = (&new.text, &old.text) else {
        return false;
    };
    !new_name.is_empty()
        && !old_name.is_empty()
        && new_text.contains(&new_name)
        && new_text.replace(&new_name, "\0") == old_text.replace(&old_name, "\0")
}
