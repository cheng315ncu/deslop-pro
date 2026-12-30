mod extract;
mod pubspec;
mod refs;
mod resolve;
#[cfg(test)]
mod tests;

use std::collections::{HashMap, HashSet};

use tree_sitter::{Parser, Tree};

use super::{Project, Source, Symbol};
use crate::model::{ItemKind, Language};

use extract::{FileExtraction, extract_file};
use pubspec::{PACKAGE_ROOT, PackageIndex, is_dart_source, is_pubspec};
use refs::{collect_references, collect_type_supertypes};
use resolve::{DeclaredSymbols, MemberBinding, build_library_envs, group_libraries};

pub(super) fn analyze(files: &[Source], project: &mut Project<'_>) -> Result<(), crate::Error> {
    if !project.requested(Language::Dart) {
        return Ok(());
    }

    let (packages, manifest_warnings) = PackageIndex::from_manifests(
        files
            .iter()
            .filter(|source| is_pubspec(&source.path))
            .map(|source| (source.path.as_str(), source.text.as_str())),
    );
    for (path, message) in manifest_warnings {
        project.warn(&path, &message);
    }

    let dart_sources: Vec<&Source> = files
        .iter()
        .filter(|source| is_dart_source(&source.path))
        .collect();
    if dart_sources.is_empty() {
        return Ok(());
    }

    let mut parser = Parser::new();
    parser
        .set_language(&tree_sitter_dart::LANGUAGE.into())
        .map_err(|err| crate::Error::new(format!("failed to load Dart grammar: {err}")))?;

    let mut trees: Vec<Tree> = Vec::with_capacity(dart_sources.len());
    let mut extractions: Vec<FileExtraction> = Vec::with_capacity(dart_sources.len());
    let mut paths: Vec<&str> = Vec::with_capacity(dart_sources.len());
    let mut parsed_sources: Vec<&Source> = Vec::with_capacity(dart_sources.len());

    for source in &dart_sources {
        let tree = super::parse_checked(&mut parser, &source.path, &source.text)?;
        let extraction = extract_file(&tree, &source.text);
        if let Some(line) = extraction.parse_error_line {
            project.warn(&source.path, &format!("parse error near line {line}"));
        }
        paths.push(source.path.as_str());
        parsed_sources.push(source);
        trees.push(tree);
        extractions.push(extraction);
    }

    let grouped = group_libraries(&paths, &extractions, &packages);
    for (path, message) in &grouped.warnings {
        project.warn(path, message);
    }

    // Register every physical Dart file ONCE, sharing its owning library's module path and test flag.
    let mut file_ids = Vec::with_capacity(parsed_sources.len());
    for (idx, source) in parsed_sources.iter().enumerate() {
        let group = &grouped.libraries[grouped.file_to_lib[idx]];
        let file_id = project.add_file(
            source,
            Language::Dart,
            PACKAGE_ROOT,
            &group.modules,
            group.is_test,
        );
        file_ids.push(file_id);
    }

    // Declare symbols and emit non-test signatures.
    let mut declared = DeclaredSymbols {
        top_symbols: Vec::with_capacity(parsed_sources.len()),
        type_members: HashMap::new(),
        type_member_names: HashMap::new(),
        type_symbols: HashSet::new(),
        type_supertypes: HashMap::new(),
    };
    let mut type_symbols_by_pos: Vec<HashMap<(u32, String), Symbol>> =
        Vec::with_capacity(parsed_sources.len());

    for (idx, ext) in extractions.iter().enumerate() {
        let file_id = file_ids[idx];
        let is_test = grouped.libraries[grouped.file_to_lib[idx]].is_test;
        let mut top_syms = Vec::with_capacity(ext.decls.len());
        let mut by_pos = HashMap::new();

        for decl in &ext.decls {
            let sym = project.declare(file_id, &decl.name, decl.line, decl.kind);
            top_syms.push(sym);
            if decl.kind == ItemKind::Type && decl.is_type {
                declared.type_symbols.insert(sym);
                by_pos.insert((decl.line, decl.name.clone()), sym);
                let mut member_map: HashMap<String, MemberBinding> = HashMap::new();
                let mut member_names = HashSet::new();
                for member in &decl.members {
                    let msym =
                        project.declare(file_id, &member.qualified_name, member.line, member.kind);
                    if !member.is_constructor {
                        member_names.insert(member.name.clone());
                    }
                    member_map
                        .entry(member.name.clone())
                        .and_modify(|existing| {
                            if existing.is_accessor && member.is_accessor {
                                // Keep first symbol for a getter/setter pair.
                            } else {
                                existing.is_ambiguous = true;
                            }
                        })
                        .or_insert(MemberBinding {
                            symbol: msym,
                            is_accessor: member.is_accessor,
                            is_static: member.is_static,
                            is_constructor: member.is_constructor,
                            is_ambiguous: false,
                        });
                }
                declared.type_members.insert(sym, member_map);
                declared.type_member_names.insert(sym, member_names);
            }
        }

        if !is_test {
            for sig in &ext.signatures {
                project.signature(file_id, sig.line, &sig.name, sig.arity, sig.booleans);
            }
        }

        declared.top_symbols.push(top_syms);
        type_symbols_by_pos.push(by_pos);
    }

    let (envs, resolve_warnings) =
        build_library_envs(&paths, &extractions, &grouped, &packages, &declared);
    for (path, message) in resolve_warnings {
        project.warn(&path, &message);
    }

    let source_texts: Vec<&str> = parsed_sources.iter().map(|s| s.text.as_str()).collect();
    collect_type_supertypes(
        &trees,
        &source_texts,
        &grouped,
        &envs,
        &type_symbols_by_pos,
        &mut declared,
    );

    for (idx, source) in parsed_sources.iter().enumerate() {
        let lib_idx = grouped.file_to_lib[idx];
        let (refs, lookups) = collect_references(
            &trees[idx],
            &source.text,
            &envs[lib_idx],
            &declared,
            &type_symbols_by_pos[idx],
            &extractions[idx].unnamed_ext_members,
        );
        let file_id = file_ids[idx];
        project.lookups(file_id, lookups);
        for (line, target) in refs {
            project.refer(file_id, line, target);
        }
    }

    Ok(())
}
