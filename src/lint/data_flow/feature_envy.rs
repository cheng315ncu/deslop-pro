//! Functions whose work is concentrated in a foreign owner.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::model::{ItemId, ItemKind, Model, NodeId};

use super::{Diagnostic, Lint, Location, Picture};

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Owner {
    Type(ItemId),
    Module(NodeId),
}

/// What one function's body names.
#[derive(Default)]
struct Uses {
    /// The items it works with: fields it reads or writes, functions it
    /// calls, constants it reads, variants it makes or matches.
    work: BTreeSet<ItemId>,
    formatted_work: BTreeSet<ItemId>,
    /// Everything else it names, which can only show that it is at home.
    other: BTreeSet<ItemId>,
}

pub(super) fn check(
    model: &Model,
    scope: Option<NodeId>,
    drawers: &BTreeSet<NodeId>,
) -> Vec<Diagnostic> {
    let mut uses: BTreeMap<ItemId, Uses> = BTreeMap::new();
    for reference in &model.references {
        if reference.test {
            continue;
        }
        let Some(holder) = reference.holder else {
            continue;
        };
        let entry = uses.entry(holder).or_default();
        // Type names in signatures and the fields a struct literal fills in
        // name or build a value; they do not work with its owner.
        let works = match model.items[reference.item.index()].kind {
            ItemKind::Function | ItemKind::Constant | ItemKind::Variant => true,
            ItemKind::Field => !reference.initializes,
            _ => false,
        };
        if works {
            entry.work.insert(reference.item);
            if reference.in_formatted_return {
                entry.formatted_work.insert(reference.item);
            }
        } else {
            entry.other.insert(reference.item);
        }
    }

    let mut diagnostics = Vec::new();
    for (function, uses) in uses {
        let caller = &model.items[function.index()];
        let (Some(file), Some(line)) = (caller.file, caller.line) else {
            continue;
        };
        let file = &model.files[file.index()];
        // A trait's implementation lives where the trait puts it.
        if !caller.envy_works
            || caller.trait_impl
            || caller.test
            || file.test
            || model.tree.is_test(caller.owner)
            || scope.is_some_and(|scope| !model.tree.is_within(caller.owner, scope))
        {
            continue;
        }
        let own = owner(model, function);
        // Type names, such as a Go method's receiver, say nothing of home.
        let at_home = |&item: &ItemId| {
            let named = &model.items[item.index()];
            !matches!(
                named.kind,
                ItemKind::Type | ItemKind::Impl | ItemKind::Module
            ) && (owner(model, item) == own || named.owner == caller.owner)
        };
        if uses.work.iter().chain(&uses.other).any(at_home) {
            continue;
        }
        // Per owner: the items used, and whether any is more than a variant.
        let mut targets: HashMap<Owner, (usize, bool)> = HashMap::new();
        for &target in &uses.work {
            let (count, works) = targets.entry(owner(model, target)).or_default();
            *count += 1;
            *works |= model.items[target.index()].kind != ItemKind::Variant;
        }
        let distinct = uses.work.len();
        // At most one owner can hold two thirds of the uses. Variants alone
        // map an enum's values to the function's own; that is not envy.
        let Some((target, count)) = targets.into_iter().find_map(|(target, (count, works))| {
            (works && count >= 4 && count * 3 >= distinct * 2).then_some((target, count))
        }) else {
            continue;
        };
        // Formatting a result from multiple owners is work at the call site.
        // A format string that uses only the target's work says nothing about ownership.
        if matches!(target, Owner::Module(_))
            && uses
                .formatted_work
                .iter()
                .any(|&item| owner(model, item) == target)
            && uses
                .formatted_work
                .iter()
                .any(|&item| owner(model, item) != target)
        {
            continue;
        }
        let target = match target {
            // A shared module of disconnected helpers gives no sound destination.
            Owner::Module(module) if drawers.contains(&module) => continue,
            Owner::Module(module) => model.tree.display(module),
            Owner::Type(id) => {
                let ty = &model.items[id.index()];
                format!("{}::{}", model.tree.display(ty.owner), ty.name)
            }
        };
        let name = function_name(model, function);
        diagnostics.push(Diagnostic {
            lint: Lint::FeatureEnvy,
            key: name.clone(),
            message: format!("{name} uses {count} of {distinct} distinct items from {target}"),
            location: Some(Location {
                file: file.path.clone(),
                line,
            }),
            notes: Vec::new(),
            picture: Picture::Bar {
                label: target,
                length: count,
                most: 3,
            },
        });
    }
    distinguish_keys(&mut diagnostics);
    diagnostics
}

/// Functions their module writes alike, such as the methods of two `impl`
/// blocks of one generic trait, keep apart by the owner each envies.
fn distinguish_keys(diagnostics: &mut [Diagnostic]) {
    let mut named: HashMap<String, usize> = HashMap::new();
    for diagnostic in diagnostics.iter() {
        *named.entry(diagnostic.key.clone()).or_default() += 1;
    }
    for diagnostic in diagnostics.iter_mut() {
        if named[&diagnostic.key] > 1
            && let Picture::Bar { label, .. } = &diagnostic.picture
        {
            diagnostic.key = format!("{} -> {label}", diagnostic.key);
        }
    }
}

fn owner(model: &Model, id: ItemId) -> Owner {
    let item = &model.items[id.index()];
    match item.parent {
        Some(parent) if model.items[parent.index()].kind == ItemKind::Type => Owner::Type(parent),
        _ => Owner::Module(item.owner),
    }
}

fn function_name(model: &Model, id: ItemId) -> String {
    let item = &model.items[id.index()];
    let name = match item.parent {
        Some(parent) if !item.name.contains("::") => {
            format!("{}::{}", model.items[parent.index()].name, item.name)
        }
        _ => item.name.clone(),
    };
    format!("{}::{name}", model.tree.display(item.owner))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn envying(key: &str, target: &str) -> Diagnostic {
        Diagnostic {
            lint: Lint::FeatureEnvy,
            key: key.into(),
            message: String::new(),
            location: None,
            notes: Vec::new(),
            picture: Picture::Bar {
                label: target.into(),
                length: 4,
                most: 3,
            },
        }
    }

    #[test]
    fn functions_written_alike_keep_apart_by_the_owner_they_envy() {
        let mut diagnostics = [
            envying("x::<M as Into>::into", "x::m::A"),
            envying("x::<M as Into>::into", "x::m::B"),
            envying("x::measure", "x::metrics"),
        ];
        distinguish_keys(&mut diagnostics);
        let keys: Vec<&str> = diagnostics.iter().map(|d| d.key.as_str()).collect();
        assert_eq!(
            keys,
            [
                "x::<M as Into>::into -> x::m::A",
                "x::<M as Into>::into -> x::m::B",
                "x::measure",
            ]
        );
    }
}
