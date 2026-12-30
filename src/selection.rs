//! What a run looks at: the crate or module, the rules and the languages its
//! arguments choose. An allow file can hold entries of other teams, rules and
//! languages; a run says nothing about the entries outside its selection.

use std::cell::OnceCell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use crate::Error;
use crate::lint::{self, Diagnostic, Lint, key};
use crate::model::{Language, Model, NodeId};

pub struct Selection<'a> {
    model: &'a Model,
    scope: Option<NodeId>,
    rules: &'a [Lint],
    languages: &'a [Language],
    modules: HashMap<String, NodeId>,
    root: Option<PathBuf>,
    omitted: OnceCell<Omitted>,
}

#[derive(Default)]
struct Omitted {
    directories: HashSet<PathBuf>,
    native: bool,
    incomplete: bool,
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
            root: None,
            omitted: OnceCell::new(),
        })
    }

    pub fn at_root(mut self, root: &Path) -> Self {
        self.root = Some(root.to_owned());
        self
    }

    /// Explain partial coverage on stderr without changing machine-readable reports.
    pub fn report_coverage(&self) -> Result<(), Error> {
        if !self.languages.iter().any(|lang| lang.experimental()) {
            return Ok(());
        }
        let mut covered = false;
        for &language in self.languages {
            let files = self
                .model
                .files
                .iter()
                .filter(|file| file.language == language && self.in_scope(file.module))
                .count();
            let name = language.name();
            if files == 0 {
                eprintln!("deslop: {name}: no source files in this selection");
                continue;
            }
            let rules = if self.rules.is_empty() {
                &Lint::ALL[..]
            } else {
                self.rules
            };
            let enabled = rules
                .iter()
                .filter(|rule| rule.supports(language))
                .map(|rule| rule.name())
                .collect::<Vec<_>>();
            covered |= !enabled.is_empty();
            if language.experimental() {
                let unsupported = self
                    .rules
                    .iter()
                    .filter(|rule| !rule.supports(language))
                    .map(|r| r.name())
                    .collect::<Vec<_>>();
                if !unsupported.is_empty() {
                    let message = format!("{name} does not support {}", unsupported.join(", "));
                    if self.languages.len() == 1 {
                        return Err(Error::new(message));
                    }
                    eprintln!("deslop: {message}");
                }
                if !enabled.is_empty() {
                    eprintln!(
                        "deslop: experimental {name}: {files} files, checking {}",
                        enabled.join(", ")
                    );
                }
            }
        }
        if !covered {
            return Err(Error::new("no selected rule has matching source files"));
        }
        Ok(())
    }

    /// The exact input to a scan, including test files and physical headers.
    /// Sorting by path makes a mixed-language inventory independent of flag order.
    pub fn list_files(&self, json: bool) {
        let mut files: Vec<_> = self
            .model
            .files
            .iter()
            .enumerate()
            .filter(|(_, file)| self.in_scope(file.module))
            .collect();
        files.sort_by_key(|(_, file)| file.path.as_str());
        if !json {
            for (_, file) in files {
                println!("{}", file.path);
            }
            return;
        }
        let mut references = vec![0usize; self.model.files.len()];
        for reference in &self.model.references {
            references[reference.file.index()] += 1;
        }
        let entries: Vec<_> = files
            .into_iter()
            .map(|(index, file)| {
                serde_json::json!({
                    "path": file.path,
                    "language": file.language.name(),
                    "module": self.model.tree.display(file.module),
                    "test": file.test,
                    "lines": file.lines,
                    "resolved_references": references[index],
                    "lookups": file.lookups.map(|counts| serde_json::json!({
                        "attempted": counts.attempted,
                        "resolved": counts.resolved,
                    })),
                })
            })
            .collect();
        println!(
            "{}",
            serde_json::json!({
                "schema_version": 1,
                "count": entries.len(),
                "files": entries,
            })
        );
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
        if self.languages.iter().any(|lang| lang.experimental()) {
            let by_path: HashMap<_, _> = self
                .model
                .files
                .iter()
                .map(|file| (file.path.as_str(), file.language))
                .collect();
            diagnostics.retain(|d| {
                d.location
                    .as_ref()
                    .and_then(|loc| by_path.get(loc.file.as_str()))
                    .is_none_or(|&lang| d.lint.supports(lang))
            });
        }
        diagnostics.retain(|diagnostic| self.has_rule(diagnostic.lint));
        diagnostics
    }

    fn has_rule(&self, lint: Lint) -> bool {
        (self.rules.is_empty() || self.rules.contains(&lint))
            && (self.languages.is_empty() || self.languages.iter().any(|&lang| lint.supports(lang)))
    }

    /// Whether this run would report what the allow entry `lint key` names, if
    /// it were still there. An entry it cannot place is not the run's to judge.
    pub fn holds(&self, lint: Lint, key: &str) -> bool {
        if !self.has_rule(lint) {
            return false;
        }
        // A directory key carries no language. C and C++ also share a graph.
        // A narrower scan must not erase the other side's exceptions.
        if lint == Lint::WideDirectory {
            let omitted = self.omitted();
            if omitted.incomplete
                || omitted
                    .directories
                    .contains(Path::new(key.trim_start_matches("./")))
            {
                return false;
            }
        }
        if lint == Lint::ModuleCycle && key.starts_with("@native/") && self.omits_native_sources() {
            return false;
        }
        if self.scope.is_none() && self.languages.is_empty() {
            // A default scan excludes explicitly selected frontends. Their
            // exceptions are not fixed just because those files were skipped.
            return !key::members(lint, key).iter().any(|name| {
                name.starts_with("@kotlin.")
                    || name.starts_with("@kotlin::")
                    || name.starts_with("@dart/")
                    || name.starts_with("@native/")
                    || name.starts_with("@native::")
                    || (lint.keyed_by_path()
                        && Path::new(name)
                            .extension()
                            .and_then(|s| s.to_str())
                            .is_some_and(|ext| {
                                ext == "h" || language_of(ext).is_some_and(Language::experimental)
                            }))
            });
        }
        key::members(lint, key).into_iter().any(|member| {
            if lint.keyed_by_path() {
                self.holds_path(member)
            } else {
                self.holds_symbol(lint, member)
            }
        })
    }

    fn holds_symbol(&self, lint: Lint, member: &str) -> bool {
        let Some((module, suffix)) = key::home(member, |name| self.modules.get(name).copied())
        else {
            return false;
        };
        if lint == Lint::BooleanTrap
            && member.starts_with("@native")
            && !self.languages.is_empty()
            && let Some((file, _)) = suffix
                .strip_prefix("::")
                .and_then(|tail| tail.split_once("::"))
            && let Some(ext) = Path::new(file).extension().and_then(|ext| ext.to_str())
            && ((ext == "h" && self.omits_native_sources())
                || language_of(ext).is_some_and(|language| !self.languages.contains(&language)))
        {
            return false;
        }
        self.in_scope(module)
    }

    // Plain headers and module edges can belong to either side of a mixed project.
    // A partial scan cannot infer their language from the key alone.
    fn omits_native_sources(&self) -> bool {
        if self.languages.contains(&Language::C) == self.languages.contains(&Language::Cpp) {
            return false;
        }
        let omitted = self.omitted();
        omitted.incomplete || omitted.native
    }

    /// Only ambiguous allow entries need this walk. Inspect paths once without
    /// opening any unselected source file or following a key outside the root.
    fn omitted(&self) -> &Omitted {
        self.omitted.get_or_init(|| {
            let mut omitted = Omitted::default();
            let Some(root) = &self.root else {
                return omitted;
            };
            for entry in crate::treesitter::source_walk(root, Language::ALL) {
                let Ok(entry) = entry else {
                    omitted.incomplete = true;
                    break;
                };
                if !entry.file_type().is_some_and(|ty| ty.is_file()) {
                    continue;
                }
                let path = entry
                    .path()
                    .strip_prefix(root)
                    .expect("walk starts at root");
                let Some(ext) = path.extension().and_then(|s| s.to_str()) else {
                    continue;
                };
                if let Some(lang) = language_of(ext) {
                    if self.languages.contains(&lang)
                        || (self.languages.is_empty() && !lang.experimental())
                    {
                        continue;
                    }
                    omitted.native |= matches!(lang, Language::C | Language::Cpp);
                } else if ext != "h"
                    || self
                        .languages
                        .iter()
                        .any(|l| matches!(l, Language::C | Language::Cpp))
                {
                    continue;
                }
                for dir in path.ancestors().skip(1) {
                    if !omitted.directories.insert(dir.to_path_buf()) {
                        break;
                    }
                }
            }
            omitted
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
        "cc" | "cxx" | "hh" | "hpp" | "hxx" => Some(Language::Cpp),
        "tsx" | "mts" | "cts" | "jsx" | "mjs" | "cjs" => Some(Language::TypeScript),
        _ => Language::parse(extension),
    }
}
