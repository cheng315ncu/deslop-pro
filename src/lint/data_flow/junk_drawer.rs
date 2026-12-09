use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::graph::{Graph, ThingId};
use crate::model::{ItemKind, Model, NodeId};

use super::{Diagnostic, HELD_IN_MIND, Lint, Location, Picture, in_scope};

#[derive(Default)]
struct Interface {
    entities: BTreeSet<ThingId>,
    consumers: BTreeSet<NodeId>,
}

pub(super) fn check(
    model: &Model,
    graph: &Graph,
    scope: Option<NodeId>,
) -> (BTreeSet<NodeId>, Vec<Diagnostic>) {
    let home = |thing: ThingId| graph.things[thing.index()].home;
    let is_type = |thing: ThingId| {
        model.items[graph.things[thing.index()].item.index()].kind == ItemKind::Type
    };
    let mut interfaces = BTreeMap::<NodeId, Interface>::new();
    // By module, the pairs of things that belong in one group: its own
    // things that use each other, and its things and the types they work
    // with, wherever those are written.
    let mut links = BTreeMap::<NodeId, Vec<(ThingId, ThingId)>>::new();
    for reference in model.references.iter().filter(|reference| !reference.test) {
        let Some(target) = graph.thing_of[reference.item.index()] else {
            continue;
        };
        // Modules inside this one are part of its work, not its callers.
        if !model.tree.is_within(reference.from, home(target)) {
            let interface = interfaces.entry(home(target)).or_default();
            interface.entities.insert(target);
            interface.consumers.insert(reference.from);
        }
        let Some(holder) = reference.holder else {
            continue;
        };
        let Some(source) = graph.thing_of[holder.index()] else {
            continue;
        };
        // A function that only names a type, as a parameter's or a result's,
        // does not work with it.
        let named = model.items[reference.item.index()].kind == ItemKind::Type
            && model.items[holder.index()].kind == ItemKind::Function;
        if source == target || named {
            continue;
        }
        if home(source) == home(target) || is_type(target) {
            links
                .entry(home(source))
                .or_default()
                .push((source, target));
        }
    }
    // Implementations of one trait belong with it.
    for (index, item) in model.items.iter().enumerate() {
        if let (Some(implementor), Some(implemented)) = (
            graph.thing_of[index],
            item.implements.and_then(|id| graph.thing_of[id.index()]),
        ) {
            links
                .entry(home(implementor))
                .or_default()
                .push((implementor, implemented));
        }
    }
    let mut drawers = BTreeSet::new();
    let mut diagnostics = Vec::new();
    for (module, interface) in interfaces {
        if interface.entities.len() <= HELD_IN_MIND || interface.consumers.len() < 2 {
            continue;
        }
        let links = links.get(&module).map_or(&[][..], Vec::as_slice);
        let count = components(&interface.entities, links);
        if count > HELD_IN_MIND {
            drawers.insert(module);
            if in_scope(&model.tree, scope, module) {
                diagnostics.push(diagnostic(model, graph, module, &interface, count));
            }
        }
    }
    (drawers, diagnostics)
}

/// How many groups `links` join `entities` into.
fn components(entities: &BTreeSet<ThingId>, links: &[(ThingId, ThingId)]) -> usize {
    let mut neighbors = HashMap::<ThingId, Vec<ThingId>>::new();
    for &(a, b) in links {
        neighbors.entry(a).or_default().push(b);
        neighbors.entry(b).or_default().push(a);
    }
    let mut visited = BTreeSet::new();
    let mut count = 0;
    let mut pending = Vec::new();
    for &entity in entities {
        if visited.contains(&entity) {
            continue;
        }
        count += 1;
        pending.push(entity);
        while let Some(next) = pending.pop() {
            if visited.insert(next) {
                pending.extend(neighbors.get(&next).into_iter().flatten().copied());
            }
        }
    }
    count
}

fn diagnostic(
    model: &Model,
    graph: &Graph,
    module: NodeId,
    interface: &Interface,
    count: usize,
) -> Diagnostic {
    let name = model.tree.display(module);
    // A module written inside a file is reported where it starts.
    let location = match &model.tree.node(module).written_at {
        Some((file, line)) => Some(Location {
            file: file.clone(),
            line: *line,
        }),
        None => interface
            .entities
            .iter()
            .filter_map(|item| model.items[graph.things[item.index()].item.index()].file)
            .map(|file| &model.files[file.index()].path)
            .min()
            .map(|file| Location {
                file: file.clone(),
                line: 1,
            }),
    };
    Diagnostic {
        lint: Lint::JunkDrawer,
        key: name.clone(),
        message: format!(
            "`{name}` exposes {} entities in {count} disconnected groups to {} other modules",
            interface.entities.len(),
            interface.consumers.len(),
        ),
        location,
        notes: Vec::new(),
        picture: Picture::Bar {
            label: "disconnected groups".into(),
            length: count,
            most: HELD_IN_MIND,
        },
    }
}
