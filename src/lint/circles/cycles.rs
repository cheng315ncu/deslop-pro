//! `module-cycle`: sibling modules that use each other in a circle, so there
//! is no order to read them in. A module uses a sibling when code written in
//! it or inside it names an item written in the sibling or inside it. What a
//! module and the modules inside it use of each other makes no circle, and
//! neither do crates, which Cargo keeps in order.

use std::collections::BTreeMap;

use super::{Diagnostic, Lint, Tie, circle_report, counted, in_scope, listed};
use crate::graph::circles;
use crate::model::{ItemKind, Model, NodeId};

/// By parent, the ties between its children, each by its user and used.
type Ties = BTreeMap<NodeId, BTreeMap<(NodeId, NodeId), Tie>>;

/// Each use of one sibling by another, in a circle or not, by full names.
pub fn dependencies(model: &Model) -> impl Iterator<Item = (String, String)> {
    ties(model)
        .into_values()
        .flat_map(BTreeMap::into_keys)
        .map(|(user, used)| (model.tree.display(user), model.tree.display(used)))
}

fn ties(model: &Model) -> Ties {
    let tree = &model.tree;
    let mut ties = Ties::new();
    for reference in model.references.iter().filter(|r| !r.test) {
        let item = &model.items[reference.item.index()];
        let test = tree.is_test(item.owner)
            || item.file.is_some_and(|file| model.files[file.index()].test);
        if item.kind == ItemKind::Module || test {
            continue;
        }
        if let Some((parent, user, used)) = tree.siblings(reference.from, item.owner) {
            ties.entry(parent)
                .or_default()
                .entry((user, used))
                .or_default()
                .add(model, reference.item, reference, user);
        }
    }
    ties
}

pub fn check(model: &Model, scope: Option<NodeId>) -> Vec<Diagnostic> {
    let tree = &model.tree;
    let mut diagnostics = Vec::new();
    for (parent, ties) in ties(model) {
        let mut children: Vec<NodeId> = ties.keys().flat_map(|&(a, b)| [a, b]).collect();
        children.sort();
        children.dedup();
        let place = |child: NodeId| children.binary_search(&child).expect("a tied child");
        let mut uses = vec![Vec::new(); children.len()];
        for &(user, used) in ties.keys() {
            uses[place(user)].push(place(used));
        }
        for circle in circles(&uses) {
            let members: Vec<NodeId> = circle.into_iter().map(|at| children[at]).collect();
            if members.iter().any(|&member| in_scope(tree, scope, member)) {
                diagnostics.push(diagnostic(model, parent, &members, &ties));
            }
        }
    }
    diagnostics
}

fn diagnostic(
    model: &Model,
    parent: NodeId,
    members: &[NodeId],
    ties: &BTreeMap<(NodeId, NodeId), Tie>,
) -> Diagnostic {
    let tree = &model.tree;
    let name = |module: NodeId| tree.node(module).name.clone();
    let mut names: Vec<String> = members.iter().map(|&member| name(member)).collect();
    names.sort();
    let mut keys: Vec<String> = members.iter().map(|&m| tree.display(m)).collect();
    keys.sort();
    let inside = ties
        .iter()
        .filter(|((user, used), _)| members.contains(user) && members.contains(used))
        .map(|(&(user, used), tie)| {
            let ends = [user, used].map(|end| [tree.display(end), name(end)]);
            let [user, used] = ends;
            tie.edge(model, user, used)
        })
        .collect();
    let (location, ties, picture) = circle_report(Lint::ModuleCycle, inside);
    let mut notes = vec![format!("members: {}", listed(&names))];
    notes.extend(ties);
    Diagnostic {
        lint: Lint::ModuleCycle,
        key: keys.join(","),
        message: format!(
            "{} in `{}` use each other in a circle",
            counted(members.len(), "module"),
            tree.display(parent)
        ),
        location,
        notes,
        picture,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lint::{Edge, Location, Picture, Step};
    use crate::model::tests::Sample;

    fn keys(sample: &Sample) -> Vec<String> {
        check(&sample.model, None)
            .into_iter()
            .map(|d| d.key)
            .collect()
    }

    #[test]
    fn siblings_that_use_each_other_are_a_circle_though_no_two_things_are() {
        let mut sample = Sample::new();
        let (socket, kinds) = (sample.module("socket"), sample.module("kinds"));
        let open = sample.item(socket, "open", ItemKind::Function);
        let limit = sample.item(socket, "LIMIT", ItemKind::Constant);
        let stream = sample.item(kinds, "Stream", ItemKind::Type);
        let check_limit = sample.item(kinds, "fits", ItemKind::Function);
        sample.refer(open, stream);
        assert_eq!(keys(&sample), Vec::<String>::new());
        sample.refer(check_limit, limit);
        let diagnostics = check(&sample.model, None);
        assert_eq!(diagnostics.len(), 1);
        assert_eq!(diagnostics[0].key, "p::kinds,p::socket");
        assert_eq!(
            diagnostics[0].message,
            "2 modules in `p` use each other in a circle"
        );
        assert_eq!(
            diagnostics[0].notes,
            [
                "members: kinds, socket",
                "src/kinds.rs:2:1: `kinds` uses `socket` by 1 item: LIMIT",
                "src/socket.rs:1:1: `socket` uses `kinds` by 1 item: Stream",
            ]
        );
        let at = |file: &str, line| Location {
            file: file.into(),
            line,
        };
        let Picture::Circle { steps, rest, edges } = &diagnostics[0].picture else {
            panic!("a circle is drawn");
        };
        assert_eq!(
            *steps,
            [
                Step {
                    member: "kinds".into(),
                    site: at("src/kinds.rs", 2),
                    uses: "fits uses LIMIT".into(),
                },
                Step {
                    member: "socket".into(),
                    site: at("src/socket.rs", 1),
                    uses: "open uses Stream".into(),
                },
            ]
        );
        assert_eq!(*rest, None);
        let edges: Vec<String> = edges.iter().map(Edge::key).collect();
        assert_eq!(edges, ["p::kinds -> p::socket", "p::socket -> p::kinds"]);
    }

    #[test]
    fn a_circle_can_be_reported_by_one_edge() {
        let mut sample = Sample::new();
        let (socket, kinds) = (sample.module("socket"), sample.module("kinds"));
        let open = sample.item(socket, "open", ItemKind::Function);
        let stream = sample.item(kinds, "Stream", ItemKind::Type);
        sample.refer(open, stream);
        sample.refer(stream, open);
        let mut cycle = check(&sample.model, None).remove(0);
        // Twice, as when an exception covers one of two new edges.
        for _ in 0..2 {
            cycle.report_edges("this change adds", |edge| edge.used == "p::kinds");
        }
        assert_eq!(cycle.location.unwrap().file, "src/socket.rs");
        assert_eq!(
            cycle.notes,
            [
                "members: kinds, socket",
                "this change adds 1 of the 2 edges: `socket` → `kinds`",
                "src/socket.rs:1:1: `socket` uses `kinds` by 1 item: Stream",
                "src/kinds.rs:2:1: `kinds` uses `socket` by 1 item: open",
                "if `socket` only needs a value from `kinds`, pass that value in; if the \
                 dependency is intentional, allow `module-cycle p::socket -> p::kinds` and \
                 write the reason above it",
            ]
        );
    }

    #[test]
    fn a_circle_is_between_the_children_of_the_module_that_holds_it() {
        let mut sample = Sample::new();
        let (epoll, address) = (
            sample.module("kinds::epoll"),
            sample.module("socket::address"),
        );
        let wait = sample.item(epoll, "wait", ItemKind::Function);
        let parse = sample.item(address, "parse", ItemKind::Function);
        sample.refer(wait, parse);
        sample.refer(parse, wait);
        assert_eq!(keys(&sample), ["p::kinds,p::socket"]);
    }

    #[test]
    fn a_module_and_what_is_inside_it_make_no_circle() {
        let mut sample = Sample::new();
        let (kinds, epoll) = (sample.module("kinds"), sample.module("kinds::epoll"));
        let kind = sample.item(kinds, "Kind", ItemKind::Type);
        let wait = sample.item(epoll, "wait", ItemKind::Function);
        let poll = sample.item(kinds, "poll", ItemKind::Function);
        sample.refer(wait, kind);
        sample.refer(poll, wait);
        assert_eq!(keys(&sample), Vec::<String>::new());
    }

    #[test]
    fn a_method_counts_where_it_is_written() {
        let mut sample = Sample::new();
        let (tasks, timers) = (sample.module("tasks"), sample.module("timers"));
        let task = sample.item(tasks, "Tasks", ItemKind::Type);
        let timer = sample.item(timers, "Timers", ItemKind::Type);
        let fire = sample.member(timer, timers, "Timers::fire", ItemKind::Function);
        sample.refer(fire, task);
        // `impl Tasks { fn spawn(&mut self, timers: &mut Timers) }`, in `timers`.
        let spawn = sample.member(task, timers, "Tasks::spawn", ItemKind::Function);
        sample.refer(spawn, timer);
        assert_eq!(keys(&sample), Vec::<String>::new());
        // The same, in `tasks`.
        let spawn = sample.member(task, tasks, "Tasks::spawn", ItemKind::Function);
        sample.refer(spawn, timer);
        assert_eq!(keys(&sample), ["p::tasks,p::timers"]);
    }
}
