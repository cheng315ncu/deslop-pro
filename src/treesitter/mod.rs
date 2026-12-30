//! In-process workspace loader: a Cargo, TypeScript/JavaScript, Go, or Python
//! workspace is read with `toml`, `serde_json`, and `tree-sitter` alone — no
//! external compiler, language server, or toolchain subprocess — and resolved
//! into a [`Model`].
//!
//! The pipeline has three stages: discovery walks the manifests and package or
//! module declarations into a module tree, extraction parses every file into a
//! [`summary::FileSummary`] in parallel, and resolution turns the summaries
//! into items, references and wrappers.

mod experimental;
pub(crate) use experimental::source_walk;
mod lang;
mod query;
mod resolve;
mod summary;

use std::path::{Path, PathBuf};

use rayon::prelude::*;

use crate::Error;
use crate::configuration::Configuration;
use crate::model::Model;
use crate::treesitter::lang::Language;
use crate::treesitter::lang::go::GoFrontend;
use crate::treesitter::lang::python::PythonFrontend;
use crate::treesitter::lang::rust::RustFrontend;
use crate::treesitter::lang::typescript::TypeScriptFrontend;
use crate::treesitter::lang::{LanguageFrontend, WorkspaceLayout};

/// Build the model of the workspace at `root`, out of the languages in
/// `languages`: every language it has, if that is empty.
///
/// The frontends read the manifests and sources themselves: nothing here
/// runs a subprocess, so analysis works without any toolchain on `PATH`.
pub fn build(
    root: &Path,
    configuration: &Configuration,
    languages: &[Language],
) -> Result<Model, Error> {
    build_if_present(root, configuration, languages)?.ok_or_else(|| {
        let asked = if languages.is_empty() {
            "Rust, TypeScript, Go or Python".to_owned()
        } else {
            languages
                .iter()
                .map(|language| language.name())
                .collect::<Vec<_>>()
                .join(" or ")
        };
        Error::new(format!(
            "no {asked} workspace found in `{}`",
            root.display()
        ))
    })
}

/// A comparison can start from a revision before the first source file existed.
pub fn build_if_present(
    root: &Path,
    configuration: &Configuration,
    languages: &[Language],
) -> Result<Option<Model>, Error> {
    let frontends = frontends(root, languages);
    let frontends: Vec<&dyn LanguageFrontend> =
        frontends.iter().map(|frontend| &**frontend).collect();
    let mut layout = WorkspaceLayout::new(root.to_path_buf());
    for frontend in &frontends {
        frontend.discover(root, configuration, &mut layout)?;
    }
    // Stage 2: every file is parsed on its own, so the files run in parallel.
    let mut summaries: Vec<summary::FileSummary> = layout
        .files
        .par_iter()
        .map(|file| {
            // A file that discovery found but cannot be read would silently
            // drop out of every check, so the run fails instead. Bytes that
            // are not UTF-8 only become replacement characters: the file is
            // still checked rather than rejected.
            let bytes = std::fs::read(&file.abs_path).map_err(|error| {
                Error::new(format!(
                    "cannot read `{}`: {error}",
                    file.abs_path.display()
                ))
            })?;
            let source = String::from_utf8_lossy(&bytes);
            Ok(frontend_of(&frontends, file.language).extract_file(file, &source, configuration))
        })
        .collect::<Result<_, Error>>()?;
    experimental::append(root, languages, &mut layout.tree, &mut summaries)?;
    if frontends.is_empty() && summaries.is_empty() {
        return Ok(None);
    }
    Ok(Some(resolve::build_model(layout, summaries, &frontends)))
}

/// New frontends can require explicit selection until they pass the mixed-workspace tests.
fn selected(language: Language, requested: &[Language], auto_detect: bool) -> bool {
    if requested.is_empty() {
        auto_detect
    } else {
        requested.contains(&language)
    }
}

fn frontends(root: &Path, languages: &[Language]) -> Vec<Box<dyn LanguageFrontend>> {
    Language::ALL
        .iter()
        .copied()
        .filter_map(|language| {
            if !selected(language, languages, !language.experimental()) {
                return None;
            }
            let frontend: Box<dyn LanguageFrontend> = match language {
                Language::Rust => Box::new(RustFrontend),
                Language::TypeScript => Box::new(TypeScriptFrontend::new()),
                Language::Go => Box::new(GoFrontend),
                Language::Python => Box::new(PythonFrontend),
                Language::Kotlin | Language::Dart | Language::C | Language::Cpp => return None,
            };
            frontend.detect(root).then_some(frontend)
        })
        .collect()
}

/// The frontend that reads `language`, which every discovered file is in.
fn frontend_of<'a>(
    frontends: &[&'a dyn LanguageFrontend],
    language: Language,
) -> &'a dyn LanguageFrontend {
    *frontends
        .iter()
        .find(|frontend| frontend.language() == language)
        .expect("every discovered file is in a language a frontend reads")
}

/// The workspace root above `start`: the nearest directory holding a manifest,
/// promoted to its enclosing workspace root of the same ecosystem (`[workspace]`
/// in `Cargo.toml`, `pnpm-workspace.yaml` / `"workspaces"` in `package.json`,
/// `go.work`, or `[tool.uv.workspace]` in `pyproject.toml`).
pub fn workspace_root(start: &Path, languages: &[Language]) -> PathBuf {
    if let Some(root) = experimental::workspace_root(start, languages) {
        return root;
    }
    if !languages.is_empty() && languages.iter().all(|lang| lang.experimental()) {
        return start.to_owned();
    }
    for directory in start.ancestors() {
        if directory.join("Cargo.toml").is_file() {
            return directory
                .ancestors()
                .find(|above| declares_cargo_workspace(&above.join("Cargo.toml")))
                .map_or_else(|| directory.to_path_buf(), Path::to_path_buf);
        }
        if [
            "package.json",
            "tsconfig.json",
            "jsconfig.json",
            "pnpm-workspace.yaml",
        ]
        .iter()
        .any(|manifest| directory.join(manifest).is_file())
        {
            return directory
                .ancestors()
                .find(|above| {
                    above.join("pnpm-workspace.yaml").is_file()
                        || declares_js_workspace(&above.join("package.json"))
                })
                .map_or_else(|| directory.to_path_buf(), Path::to_path_buf);
        }
        if directory.join("go.work").is_file() || directory.join("go.mod").is_file() {
            return directory
                .ancestors()
                .find(|above| above.join("go.work").is_file())
                .map_or_else(|| directory.to_path_buf(), Path::to_path_buf);
        }
        if ["pyproject.toml", "setup.py", "setup.cfg"]
            .iter()
            .any(|manifest| directory.join(manifest).is_file())
        {
            return directory
                .ancestors()
                .find(|above| declares_uv_workspace(&above.join("pyproject.toml")))
                .map_or_else(|| directory.to_path_buf(), Path::to_path_buf);
        }
    }
    start.to_path_buf()
}

/// Whether `manifest` declares a Cargo `[workspace]`.
fn declares_cargo_workspace(manifest: &Path) -> bool {
    std::fs::read_to_string(manifest).is_ok_and(|text| {
        toml::from_str::<toml::Value>(&text).is_ok_and(|value| value.get("workspace").is_some())
    })
}

/// Whether `manifest` is a `package.json` declaring `"workspaces"`.
fn declares_js_workspace(manifest: &Path) -> bool {
    std::fs::read_to_string(manifest).is_ok_and(|text| {
        serde_json::from_str::<serde_json::Value>(text.trim_start_matches('\u{feff}'))
            .is_ok_and(|value| value.get("workspaces").is_some())
    })
}

/// Whether `manifest` is a `pyproject.toml` declaring `[tool.uv.workspace]`.
fn declares_uv_workspace(manifest: &Path) -> bool {
    std::fs::read_to_string(manifest).is_ok_and(|text| {
        toml::from_str::<toml::Value>(&text).is_ok_and(|value| {
            value
                .get("tool")
                .and_then(|tool| tool.get("uv"))
                .and_then(|uv| uv.get("workspace"))
                .is_some()
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_only_frontends_require_their_language_flag() {
        assert!(!selected(Language::Rust, &[], false));
        assert!(selected(Language::Rust, &[], true));
        assert!(!selected(Language::Rust, &[Language::Go], true));
        assert!(selected(
            Language::Rust,
            &[Language::Go, Language::Rust],
            false
        ));
    }
}
