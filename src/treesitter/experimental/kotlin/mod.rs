//! Experimental Tree-sitter workspace analyzer for Kotlin (`.kt`).
//!
//! Reads only the in-memory `Source` entries supplied by the parent pipeline
//! (no filesystem access, host toolchain, or network). Emits stable top-level
//! package `"kotlin"`, with optional relative build-module segments when
//! multi-module followed by declared Kotlin package segments.

mod discovery;
mod extract;
mod resolve;
#[cfg(test)]
mod tests;

use super::{Project, Source, Symbol};
use crate::model::{ItemKind, Language};

/// Analyze Kotlin source files and manifests in `files`, recording files,
/// declarations, signatures, warnings, and uniquely resolved references in
/// `project`.
pub(super) fn analyze(files: &[Source], project: &mut Project<'_>) -> Result<(), crate::Error> {
    if !project.requested(Language::Kotlin) {
        return Ok(());
    }
    let builds = discovery::discover_builds(files);
    let kt_files = discovery::discover_kotlin_files(files, &builds);
    if kt_files.is_empty() {
        return Ok(());
    }

    let mut parser = tree_sitter::Parser::new();
    parser
        .set_language(&tree_sitter_kotlin_codanna::LANGUAGE.into())
        .map_err(|error| crate::Error::new(format!("failed to load Kotlin grammar: {error}")))?;
    let mut project_file_ids = Vec::with_capacity(kt_files.len());
    let mut parsed_files = Vec::with_capacity(kt_files.len());

    for kf in &kt_files {
        let file_id = project.add_file(
            kf.source,
            Language::Kotlin,
            "kotlin",
            &kf.modules,
            kf.is_test,
        );
        project_file_ids.push(file_id);

        let tree = super::parse_checked(&mut parser, &kf.source.path, &kf.source.text)?;
        let parsed = extract::parse_file(&kf.source.text, tree.root_node());
        if parsed.has_parse_error {
            project.warn(
                &kf.source.path,
                "Kotlin parse error; discovery may be incomplete",
            );
        }
        parsed_files.push(parsed);
    }

    resolve::index_and_resolve(&kt_files, &parsed_files, &project_file_ids, project);
    Ok(())
}
