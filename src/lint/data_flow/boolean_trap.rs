use std::collections::HashMap;

use super::{Diagnostic, HELD_IN_MIND, Lint, Location, Picture, in_scope};
use crate::model::{Language, Model, NodeId};

pub(super) fn check(model: &Model, scope: Option<NodeId>) -> Vec<Diagnostic> {
    let mut diagnostics = Vec::new();
    // Same-named signatures, such as redefinitions, are told apart by their
    // order in the file.
    let mut occurrences = HashMap::new();
    for file in model.files.iter().filter(|file| !file.test) {
        let mut signatures: Vec<_> = file.boolean_signatures.iter().collect();
        signatures.sort_by_key(|(_, signature)| signature.line);
        for (owner, signature) in signatures {
            if !in_scope(&model.tree, scope, *owner) {
                continue;
            }
            let (label, length, most) = if signature.booleans >= 3 {
                ("positional boolean parameters", signature.booleans, 2)
            } else if signature.arity > HELD_IN_MIND {
                ("parameters", signature.arity, HELD_IN_MIND)
            } else {
                continue;
            };
            let name = &signature.name;
            // Internal-linkage functions can share a name even in one directory.
            // Keep the key stable when only one of C or C++ is selected.
            let module = model.tree.display(*owner);
            let mut key = if matches!(file.language, Language::C | Language::Cpp) {
                let filename = file.path.rsplit('/').next().unwrap_or(&file.path);
                format!("{module}::{filename}::{name}")
            } else {
                format!("{module}::{name}")
            };
            let occurrence = occurrences.entry(key.clone()).or_insert(0);
            *occurrence += 1;
            if *occurrence > 1 {
                key = format!("{key}#{occurrence}");
            }
            diagnostics.push(Diagnostic {
                lint: Lint::BooleanTrap,
                key,
                message: format!("`{name}` has {length} {label}"),
                location: Some(Location {
                    file: file.path.clone(),
                    line: signature.line,
                }),
                notes: vec![format!("arity={}", signature.arity)],
                picture: Picture::Bar {
                    label: label.into(),
                    length,
                    most,
                },
            });
        }
    }
    diagnostics
}
