//! Explicitly selected frontends bind names across a collection of source files.
//! Their output uses the same file summaries, item IDs and module tree as the
//! per-file frontends. Bindings are file-local declaration IDs, never spellings.

mod dart;
mod discovery;
mod kotlin;
mod native;

use super::query::line_count;
use super::summary::{AccessMode, FileSummary, LocalDeclId, ModuleScope, RawRef, RawRefKind};
use crate::Error;
use crate::model::{BooleanSignature, ItemKind, Language, NodeKind, Tree};
use std::path::Path;

pub(crate) use discovery::source_walk;
pub(super) use discovery::workspace_root;

/// Tree-sitter can represent much deeper nesting than a recursive language
/// visitor can safely walk. Check the depth iteratively, before any visitor
/// runs. Failing the scan also prevents updating an allow file from partial data.
fn parse_checked(
    parser: &mut tree_sitter::Parser,
    path: &str,
    text: &str,
) -> Result<tree_sitter::Tree, Error> {
    let tree = parser
        .parse(text, None)
        .ok_or_else(|| Error::new(format!("{path}: Tree-sitter returned no syntax tree")))?;
    const MAX_DEPTH: u32 = 256;
    let mut cursor = tree.walk();
    loop {
        if cursor.depth() > MAX_DEPTH {
            return Err(Error::new(format!(
                "{path}:{}: syntax nesting exceeds {MAX_DEPTH} levels",
                cursor.node().start_position().row + 1
            )));
        }
        if cursor.goto_first_child() {
            continue;
        }
        while !cursor.goto_next_sibling() {
            if !cursor.goto_parent() {
                drop(cursor);
                return Ok(tree);
            }
        }
    }
}

#[derive(Debug)]
struct Source {
    path: String,
    text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
struct Symbol {
    file: usize,
    decl: LocalDeclId,
}

struct Project<'a> {
    tree: &'a mut Tree,
    summaries: &'a mut Vec<FileSummary>,
    languages: &'a [Language],
    warnings: usize,
}

impl Project<'_> {
    fn requested(&self, language: Language) -> bool {
        self.languages.contains(&language)
    }

    fn add_file(
        &mut self,
        source: &Source,
        language: Language,
        package: &str,
        modules: &[String],
        test: bool,
    ) -> usize {
        let root = self.tree.root();
        // Separate experimental package names from crates with names like "native".
        let package = format!("@{package}");
        let mut module =
            self.tree
                .child_with_lang(root, NodeKind::Package, &package, Some(language));
        for name in modules {
            module = self
                .tree
                .child_with_lang(module, NodeKind::Module, name, Some(language));
        }
        let index = self.summaries.len();
        self.summaries.push(FileSummary {
            file_path: source.path.clone(),
            module_id: module,
            language,
            is_test: test,
            lines: line_count(&source.text),
            inline_modules: vec![],
            rust_public_modules: vec![],
            rust_public_imports: vec![],
            imports: vec![],
            export_aliases: vec![],
            decls: vec![],
            lookups: None,
            boolean_signatures: vec![],
            parrot_comments: vec![],
            structural_bodies: vec![],
            refs: vec![],
            hollow_tests: Default::default(),
            swallowed_error_sites: vec![],
            silent_fallback_sites: vec![],
        });
        index
    }

    fn declare(&mut self, file: usize, name: &str, line: u32, kind: ItemKind) -> Symbol {
        let decl = self.summaries[file].push_decl(Some(line), name.into(), kind, None);
        Symbol { file, decl }
    }

    fn lookups(&mut self, file: usize, counts: crate::model::Lookups) {
        self.summaries[file].lookups = Some(counts);
    }

    fn refer(&mut self, file: usize, line: u32, target: Symbol) {
        let summary = &mut self.summaries[file];
        summary.refs.push(RawRef {
            byte: 0,
            line,
            scope: ModuleScope::FileRoot,
            holder: None,
            receiver_binding: None,
            kind: RawRefKind::Bound {
                file: target.file,
                decl: target.decl,
            },
            access: AccessMode::CopyOrRead,
            is_test: summary.is_test,
            last_argument_zero: false,
        });
    }

    fn signature(&mut self, file: usize, line: u32, name: &str, arity: usize, booleans: usize) {
        self.summaries[file].boolean_signatures.push((
            ModuleScope::FileRoot,
            BooleanSignature {
                name: name.into(),
                line,
                arity,
                booleans,
            },
        ));
    }

    fn warn(&mut self, path: &str, message: &str) {
        if self.warnings < 10 {
            eprintln!("deslop: {path}: {message}");
        }
        self.warnings += 1;
    }
}

pub(super) fn append(
    root: &Path,
    languages: &[Language],
    tree: &mut Tree,
    summaries: &mut Vec<FileSummary>,
) -> Result<(), Error> {
    if !languages.iter().any(|lang| lang.experimental()) {
        return Ok(());
    }
    let mut project = Project {
        tree,
        summaries,
        languages,
        warnings: 0,
    };
    let groups = discovery::collect(root, languages)?;
    if !groups.kotlin.is_empty() {
        kotlin::analyze(&groups.kotlin, &mut project)?;
    }
    if !groups.dart.is_empty() {
        dart::analyze(&groups.dart, &mut project)?;
    }
    if !groups.native.is_empty() {
        native::analyze(&groups.native, &mut project)?;
    }
    if project.warnings > 10 {
        eprintln!(
            "deslop: {} additional analysis warnings",
            project.warnings - 10
        );
    }
    Ok(())
}
