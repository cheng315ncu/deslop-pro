use std::collections::HashMap;
use std::path::Path;

use super::{Diagnostic, Lint, Location, Picture, in_scope};
use crate::model::{Language, Model, NodeId, StructuralBody};

pub(super) fn check(model: &Model, scope: Option<NodeId>) -> Vec<Diagnostic> {
    let mut groups: HashMap<_, Vec<(&str, NodeId, &StructuralBody)>> = HashMap::new();
    for file in model.files.iter().filter(|file| !file.test) {
        let javascript = matches!(
            Path::new(&file.path)
                .extension()
                .and_then(|ext| ext.to_str()),
            Some("js" | "jsx" | "mjs" | "cjs")
        );
        for (owner, body) in &file.structural_bodies {
            groups
                .entry((
                    body.language,
                    body.language == Language::TypeScript && javascript,
                    body.normalized.as_str(),
                ))
                .or_default()
                .push((&file.path, *owner, body));
        }
    }

    groups
        .into_values()
        .filter_map(|mut group| {
            group.sort_by_key(|(path, _, body)| (*path, body.name.as_str(), body.line));
            if group[0].0 == group.last()?.0 {
                return None;
            }
            let (path, _, body) = group
                .iter()
                .find(|(_, owner, _)| in_scope(&model.tree, scope, *owner))?;
            let key = group
                .iter()
                .map(|(path, _, body)| format!("{path}::{}", body.name))
                .collect::<Vec<_>>()
                .join(" | ");
            let copies = group
                .iter()
                .map(|(path, _, body)| {
                    let site = Location {
                        file: (*path).to_owned(),
                        line: body.line,
                    };
                    (format!("{path}::{}", body.name), site)
                })
                .collect();
            let notes = group
                .iter()
                .filter(|(other, _, member)| (*other, member.line) != (*path, body.line))
                .map(|(file, _, body)| format!("{file}:{}:1: copied in `{}`", body.line, body.name))
                .collect();
            Some(Diagnostic {
                lint: Lint::StructuralClone,
                key,
                message: format!(
                    "`{}` repeats a long function body shared by {} functions",
                    body.name,
                    group.len()
                ),
                location: Some(Location {
                    file: (*path).to_owned(),
                    line: body.line,
                }),
                notes,
                picture: Picture::Copies(copies),
            })
        })
        .collect()
}
