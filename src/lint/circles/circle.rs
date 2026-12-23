//! What is reported of members that depend on each other in a circle: a note
//! for each tie, and a picture of the shortest circle through the first. Ties
//! become [`Edge`]s, which need no model, so a report can be written again
//! around the edges a change added.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use super::{
    Diagnostic, HELD_IN_MIND, Lint, Location, Picture, Step, clickable, counted, listed,
    without_generics,
};
use crate::model::{ItemId, Model, NodeId, Reference};

/// The references by which one member of a circle knows another.
#[derive(Default)]
pub(super) struct Tie {
    items: BTreeSet<ItemId>,
    /// The items whose code holds them.
    holders: BTreeSet<ItemId>,
    sites: BTreeSet<(String, u32)>,
    /// By each module it is written in, as its report counts them, its
    /// first site there.
    written: BTreeMap<NodeId, (String, u32)>,
}

impl Tie {
    /// Adds `reference`, which is to `item` or to a wrapper of it, written in
    /// `module`.
    pub(super) fn add(
        &mut self,
        model: &Model,
        item: ItemId,
        reference: &Reference,
        module: NodeId,
    ) {
        self.items.insert(item);
        self.holders.extend(reference.holder);
        let path = &model.files[reference.file.index()].path;
        let site = (path.clone(), reference.line);
        let first = self.written.entry(module).or_insert_with(|| site.clone());
        if site < *first {
            *first = site.clone();
        }
        self.sites.insert(site);
    }

    /// The tie as text: from `user` to `used`, each by its full name and the
    /// name its report uses.
    pub(super) fn edge(&self, model: &Model, user: [String; 2], used: [String; 2]) -> Edge {
        let location = |(file, line): &(String, u32)| Location {
            file: file.clone(),
            line: *line,
        };
        let site = location(self.sites.first().expect("a tie has a site"));
        let firsts: BTreeSet<&(String, u32)> = self.written.values().collect();
        let [user, user_name] = user;
        let [used, used_name] = used;
        Edge {
            user,
            used,
            user_name,
            used_name,
            items: names(model, &self.items),
            holders: names(model, &self.holders),
            elsewhere: firsts
                .into_iter()
                .map(location)
                .filter(|other| *other != site)
                .collect(),
            site,
            new: None,
        }
    }
}

/// One member of a circle depending on another.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edge {
    /// The full names of the member that depends and the one it depends on.
    pub user: String,
    pub used: String,
    user_name: String,
    used_name: String,
    /// What the user names of the other.
    pub items: Vec<String>,
    holders: Vec<String>,
    /// Where it is first written.
    pub site: Location,
    /// Its first site in each other module it is written in.
    elsewhere: Vec<Location>,
    /// Whether it is among the edges the report is about, once
    /// [`Diagnostic::report_edges`] has chosen them.
    pub new: Option<bool>,
}

impl Edge {
    #[cfg(test)]
    pub fn sample(user: &str, used: &str) -> Edge {
        Edge {
            user: user.to_owned(),
            used: used.to_owned(),
            user_name: user.to_owned(),
            used_name: used.to_owned(),
            items: vec![],
            holders: vec![],
            site: Location {
                file: String::new(),
                line: 1,
            },
            elsewhere: vec![],
            new: None,
        }
    }

    /// `a -> b`: how the allow file writes it.
    pub fn key(&self) -> String {
        edge_key(&self.user, &self.used)
    }

    /// `src/kinds.rs:2:1: `kinds` uses `socket` by 1 item: LIMIT`, and the
    /// first site in each other module it is written in.
    fn note(&self, verb: &str) -> String {
        let also = if self.elsewhere.is_empty() {
            String::new()
        } else {
            let elsewhere: Vec<String> = self.elsewhere.iter().map(clickable).collect();
            format!("; also at {}", listed(&elsewhere))
        };
        format!(
            "{}: `{}` {verb} `{}` by {}: {}{also}",
            clickable(&self.site),
            self.user_name,
            self.used_name,
            counted(self.items.len(), "item"),
            listed(&self.items)
        )
    }

    /// The step of a circle it makes: what the user's code uses of the next
    /// member, and the item whose code does, when that is one.
    fn step(&self) -> Step {
        let items = grouped(&self.items);
        let uses = match &self.holders[..] {
            [holder] => format!("{holder} uses {items}"),
            _ => format!("uses {items}"),
        };
        Step {
            member: self.user_name.clone(),
            site: self.site.clone(),
            uses,
        }
    }

    /// The edges about to be reported first, then those of fewest items: they
    /// are the cheapest to cut.
    fn rank(&self) -> (bool, usize, &str, &str) {
        (
            self.new != Some(true),
            self.items.len(),
            &self.user_name,
            &self.used_name,
        )
    }
}

pub fn edge_key(user: &str, used: &str) -> String {
    format!("{user} -> {used}")
}

/// What is reported of the circle that `edges` make: where its first tie is,
/// a note for each tie, and a picture of the shortest circle through the first.
pub(super) fn circle_report(
    lint: Lint,
    mut edges: Vec<Edge>,
) -> (Option<Location>, Vec<String>, Picture) {
    let (verb, noun) = match lint {
        Lint::Tangle => ("knows", "thing"),
        _ => ("uses", "module"),
    };
    edges.sort_by(|a, b| a.rank().cmp(&b.rank()));
    let mut notes: Vec<String> = edges
        .iter()
        .take(HELD_IN_MIND)
        .map(|edge| edge.note(verb))
        .collect();
    if edges.len() > HELD_IN_MIND {
        notes.push(format!(
            "and {}",
            counted(edges.len() - HELD_IN_MIND, "more tie")
        ));
    }
    // Every member of a circle uses another, so the users are the members.
    let members = edges
        .iter()
        .map(|edge| &edge.user)
        .collect::<BTreeSet<_>>()
        .len();
    let ends: Vec<(&str, &str)> = edges
        .iter()
        .map(|edge| (edge.user.as_str(), edge.used.as_str()))
        .collect();
    let circle = shortest_circle(&ends);
    let left_out: Vec<String> = [
        (members.saturating_sub(circle.len()), format!("more {noun}")),
        (edges.len() - circle.len(), "more tie".to_owned()),
    ]
    .into_iter()
    .filter(|&(count, _)| count > 0)
    .map(|(count, noun)| counted(count, &noun))
    .collect();
    let picture = Picture::Circle {
        steps: circle.iter().map(|&at| edges[at].step()).collect(),
        rest: (!left_out.is_empty()).then(|| format!("not drawn: {}", left_out.join(", "))),
        edges,
    };
    let Picture::Circle { edges, .. } = &picture else {
        unreachable!("just made")
    };
    (edges.first().map(|edge| edge.site.clone()), notes, picture)
}

impl Diagnostic {
    /// The ties of the circle reported; none for other lints.
    pub fn edges(&self) -> &[Edge] {
        match &self.picture {
            Picture::Circle { edges, .. } => edges,
            _ => &[],
        }
    }

    /// Reports the circle by the edges that `chosen` picks, which are `what`:
    /// it is found at the first of them, and they come first in its notes.
    pub fn report_edges(&mut self, what: &str, chosen: impl Fn(&Edge) -> bool) {
        let Picture::Circle { edges, .. } = &mut self.picture else {
            return;
        };
        let mut edges = std::mem::take(edges);
        for edge in &mut edges {
            edge.new = Some(chosen(edge));
        }
        let total = edges.len();
        // What the circle is stays; what is said of its edges is written anew.
        let about = ["members: ", "written in: "];
        self.notes
            .retain(|note| about.iter().any(|start| note.starts_with(start)));
        let (location, notes, picture) = circle_report(self.lint, edges);
        self.location = location;
        self.picture = picture;
        let picked: Vec<&Edge> = self
            .edges()
            .iter()
            .filter(|edge| edge.new == Some(true))
            .collect();
        let written: Vec<String> = picked
            .iter()
            .map(|edge| format!("`{}` → `{}`", edge.user_name, edge.used_name))
            .collect();
        let Some(first) = picked.first() else { return };
        let summary = format!(
            "{what} {} of the {}: {}",
            picked.len(),
            counted(total, "edge"),
            listed(&written)
        );
        let advice = format!(
            "if `{}` only needs a value from `{}`, pass that value in; if the dependency is \
             intentional, allow `{} {}` and write the reason above it",
            first.user_name,
            first.used_name,
            self.lint.name(),
            first.key()
        );
        self.notes.push(summary);
        self.notes.extend(notes);
        self.notes.push(advice);
    }
}

/// The shortest circle through the first of `ties`, each by the names of the
/// two it ties: the indexes of the ties it takes, in order, the first first.
/// Of two as short, it takes the cheaper ties, which come first.
fn shortest_circle(ties: &[(&str, &str)]) -> Vec<usize> {
    let (start, end) = ties[0];
    // By member, the tie it was first reached by, going out from `end`.
    let mut reached: BTreeMap<&str, Option<usize>> = BTreeMap::from([(end, None)]);
    let mut queue = VecDeque::from([end]);
    while let Some(at) = queue.pop_front().filter(|&at| at != start) {
        for (index, &(user, used)) in ties.iter().enumerate() {
            if user == at && !reached.contains_key(used) {
                reached.insert(used, Some(index));
                queue.push_back(used);
            }
        }
    }
    let mut circle = vec![];
    let mut at = start;
    while let Some(&Some(index)) = reached.get(at) {
        circle.push(index);
        at = ties[index].0;
    }
    circle.push(0);
    circle.reverse();
    circle
}

/// `Stream::{self, new}, LIMIT`: `names`, with those under one name written
/// once, as a `use` declaration writes them.
fn grouped(names: &[String]) -> String {
    let mut groups: Vec<(&str, Vec<String>)> = Vec::new();
    for name in names {
        let (head, tail) = name.split_once("::").unwrap_or((name, "self"));
        match groups.iter_mut().find(|(other, _)| *other == head) {
            Some((_, tails)) => tails.push(tail.to_owned()),
            None => groups.push((head, vec![tail.to_owned()])),
        }
    }
    let written: Vec<String> = groups
        .into_iter()
        .map(|(head, tails)| match &tails[..] {
            [tail] if tail == "self" => head.to_owned(),
            [tail] => format!("{head}::{tail}"),
            _ => format!("{head}::{{{}}}", listed(&tails)),
        })
        .collect();
    listed(&written)
}

fn names(model: &Model, items: &BTreeSet<ItemId>) -> Vec<String> {
    items
        .iter()
        .map(|item| without_generics(&model.items[item.index()].name))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_circle_drawn_is_the_shortest_through_the_first_tie_of_the_cheapest() {
        let ring = [("a", "b"), ("b", "c"), ("c", "a")];
        assert_eq!(shortest_circle(&ring), [0, 1, 2]);
        let chord = [("a", "b"), ("b", "c"), ("c", "a"), ("b", "a")];
        assert_eq!(shortest_circle(&chord), [0, 3]);
        let two_ways = [("a", "b"), ("b", "d"), ("b", "c"), ("c", "a"), ("d", "a")];
        assert_eq!(shortest_circle(&two_ways), [0, 1, 4]);
    }

    #[test]
    fn names_under_one_name_are_written_once() {
        let names = |names: &[&str]| -> Vec<String> { names.iter().map(|&n| n.into()).collect() };
        assert_eq!(grouped(&names(&["LIMIT"])), "LIMIT");
        assert_eq!(grouped(&names(&["Stream::new"])), "Stream::new");
        assert_eq!(
            grouped(&names(&[
                "Stream",
                "LIMIT",
                "Stream::new",
                "Stream::Kind::Ready"
            ])),
            "Stream::{self, new, Kind::Ready}, LIMIT"
        );
    }
}
