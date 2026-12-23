//! What a run looks at: the crate or module, the rules and the languages its
//! arguments choose. An allow file can hold entries of other teams, rules and
//! languages; a run says nothing about the entries outside its selection.

use std::collections::HashMap;
use std::path::Path;

use crate::Error;
use crate::lint::{self, Diagnostic, Lint, key};
use crate::model::{Language, Model, NodeId};

pub struct Selection<'a> {
    model: &'a Model,
    scope: Option<NodeId>,
    rules: &'a [Lint],
    languages: &'a [Language],
    modules: HashMap<String, NodeId>,
}

impl<'a> Selection<'a> {
    pub fn new(
        model: &'a Model,
        scope: Option<&str>,
        rules: &'a [Lint],
        languages: &'a [Language],
    ) -> Result<Selection<'a>, Error> {
        let scope = scope
            .map(|query| {
                lint::resolve_node(model, query)
                    .ok_or_else(|| Error::new(format!("{query}: no such crate or module")))
            })
            .transpose()?;
        let modules = model
            .tree
            .ids()
            .filter(|&id| id != model.tree.root())
            .map(|id| (model.tree.display(id), id))
            .collect();
        Ok(Selection {
            model,
            scope,
            rules,
            languages,
            modules,
        })
    }

    pub fn has_scope(&self) -> bool {
        self.scope.is_some()
    }

    /// The findings of the chosen rules in the chosen crate or module.
    pub fn check(&self) -> Vec<Diagnostic> {
        self.chosen_rules(lint::check(self.model, self.scope))
    }

    /// The findings of the chosen rules in the whole workspace.
    pub fn check_everywhere(&self) -> Vec<Diagnostic> {
        self.chosen_rules(lint::check(self.model, None))
    }

    fn chosen_rules(&self, mut diagnostics: Vec<Diagnostic>) -> Vec<Diagnostic> {
        diagnostics.retain(|diagnostic| self.has_rule(diagnostic.lint));
        diagnostics
    }

    fn has_rule(&self, lint: Lint) -> bool {
        self.rules.is_empty() || self.rules.contains(&lint)
    }

    /// Whether this run would report what the allow entry `lint key` names, if
    /// it were still there. An entry it cannot place is not the run's to judge.
    pub fn holds(&self, lint: Lint, key: &str) -> bool {
        if !self.has_rule(lint) {
            return false;
        }
        if self.scope.is_none() && self.languages.is_empty() {
            return true;
        }
        key::members(lint, key).into_iter().any(|member| {
            if lint.keyed_by_path() {
                self.holds_path(member)
            } else {
                key::home(member, |name| self.modules.get(name).copied())
                    .is_some_and(|(module, _)| self.in_scope(module))
            }
        })
    }

    fn in_scope(&self, module: NodeId) -> bool {
        self.scope
            .is_none_or(|scope| self.model.tree.is_within(module, scope))
    }

    /// Whether `name`, a file's or directory's path and maybe what is in it,
    /// is in the selection. The file may be gone; then it was in the selection
    /// if everything left in its directory is.
    fn holds_path(&self, name: &str) -> bool {
        let files = &self.model.files;
        let exact = key::home(name, |path| files.iter().find(|file| file.path == path));
        if let Some((file, _)) = exact {
            return self.in_scope(file.module);
        }
        let path = name.split(':').next().unwrap_or(name);
        if !self.languages.is_empty()
            && let Some(extension) = Path::new(path).extension()
        {
            let language = extension.to_str().and_then(language_of);
            if language.is_none_or(|language| !self.languages.contains(&language)) {
                return false;
            }
        }
        if self.scope.is_none() {
            return true;
        }
        if path.ends_with('/') {
            let inside = if path == "./" { "" } else { path };
            return files
                .iter()
                .any(|file| file.path.starts_with(inside) && self.in_scope(file.module));
        }
        let mut directory = path;
        while let Some((parent, _)) = directory.rsplit_once('/') {
            directory = parent;
            let mut left = files
                .iter()
                .filter(|file| Path::new(&file.path).starts_with(directory))
                .peekable();
            if left.peek().is_some() {
                return left.all(|file| self.in_scope(file.module));
            }
        }
        false
    }
}

fn language_of(extension: &str) -> Option<Language> {
    match extension {
        "tsx" | "mts" | "cts" | "jsx" | "mjs" | "cjs" => Some(Language::TypeScript),
        _ => Language::parse(extension),
    }
}
