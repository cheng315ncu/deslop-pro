//! Read manifests and sources once, without running build tools or following links.
use super::{Source, native::SourceKind};
use crate::Error;
use crate::model::Language;
use std::path::{Path, PathBuf};

#[derive(Default)]
pub(super) struct Sources {
    pub kotlin: Vec<Source>,
    pub dart: Vec<Source>,
    pub native: Vec<Source>,
}

fn kotlin_build(name: &str) -> bool {
    matches!(
        name,
        "build.gradle" | "build.gradle.kts" | "pom.xml" | "settings.gradle" | "settings.gradle.kts"
    )
}

/// Prefer a Gradle settings file over the build script of an individual
/// module, and a Dart workspace over a member pubspec. Stay inside the repo.
pub(crate) fn workspace_root(start: &Path, languages: &[Language]) -> Option<PathBuf> {
    if !languages.iter().any(|lang| lang.experimental()) {
        return None;
    }
    let mut nearest = None;
    for dir in start.ancestors() {
        if languages.contains(&Language::Kotlin) {
            if ["settings.gradle", "settings.gradle.kts"]
                .iter()
                .any(|name| dir.join(name).is_file())
            {
                return Some(dir.to_owned());
            }
            if ["build.gradle", "build.gradle.kts", "pom.xml"]
                .iter()
                .any(|name| dir.join(name).is_file())
            {
                nearest.get_or_insert_with(|| dir.to_owned());
            }
        }
        if languages.contains(&Language::Dart) {
            let manifest = dir.join("pubspec.yaml");
            if manifest.is_file() && !manifest.is_symlink() {
                if std::fs::read_to_string(manifest).is_ok_and(|s| {
                    s.lines().any(|line| {
                        line.trim_start_matches('\u{feff}')
                            .starts_with("workspace:")
                    })
                }) {
                    return Some(dir.to_owned());
                }
                nearest.get_or_insert_with(|| dir.to_owned());
            }
        }
        if languages
            .iter()
            .any(|lang| matches!(lang, Language::C | Language::Cpp))
            && ["CMakeLists.txt", "Makefile", "makefile", "GNUmakefile"]
                .iter()
                .any(|name| dir.join(name).is_file())
        {
            nearest.get_or_insert_with(|| dir.to_owned());
        }
        if dir.join(".git").exists() {
            break;
        }
    }
    nearest
}

/// A source package may legitimately be named `build` or `target`. Never
/// reopen an output tree merely because it contains generated source roots.
fn include_directory(path: &Path, language: Language) -> bool {
    let mut under_src = false;
    for part in path.iter().filter_map(|part| part.to_str()) {
        match part {
            "lib" if language == Language::Dart => return true,
            "src" => under_src = true,
            "java" | "kotlin" if language == Language::Kotlin && under_src => return true,
            "target"
            | "build"
            | "out"
            | "node_modules"
            | "vendor"
            | "Pods"
            | "CMakeFiles"
            | "cmake-build-debug"
            | "cmake-build-release" => return false,
            _ => {}
        }
    }
    true
}

pub(crate) fn source_walk(root: &Path, languages: &[Language]) -> ignore::Walk {
    let requested = languages.to_vec();
    let base = root.to_owned();
    ignore::WalkBuilder::new(root)
        .follow_links(false)
        .parents(false)
        .git_global(false)
        .require_git(false)
        .sort_by_file_path(Path::cmp)
        .filter_entry(move |entry| {
            if entry.depth() == 0 || !entry.file_type().is_some_and(|kind| kind.is_dir()) {
                return true;
            }
            let relative = entry
                .path()
                .strip_prefix(&base)
                .expect("walk starts at root");
            requested
                .iter()
                .any(|&lang| lang.experimental() && include_directory(relative, lang))
        })
        .build()
}

pub(super) fn collect(root: &Path, languages: &[Language]) -> Result<Sources, Error> {
    let mut groups = Sources::default();
    let native = languages
        .iter()
        .any(|lang| matches!(lang, Language::C | Language::Cpp));
    for entry in source_walk(root, languages) {
        let entry = entry.map_err(|e| Error::new(format!("cannot enumerate sources: {e}")))?;
        if !entry.file_type().is_some_and(|ty| ty.is_file()) {
            continue;
        }
        let path = entry.path();
        let name = entry.file_name().to_string_lossy();
        let ext = path
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or_default();
        let native_kind = native.then(|| SourceKind::from_path(&name)).flatten();
        let (group, language) = if languages.contains(&Language::Kotlin)
            && (ext == "kt" || kotlin_build(&name))
        {
            (&mut groups.kotlin, Language::Kotlin)
        } else if languages.contains(&Language::Dart)
            && (name == "pubspec.yaml"
                || ext == "dart" && !name.ends_with(".g.dart") && !name.ends_with(".freezed.dart"))
        {
            (&mut groups.dart, Language::Dart)
        } else if native_kind.is_some() {
            (&mut groups.native, Language::C)
        } else {
            continue;
        };
        let relative = path.strip_prefix(root).expect("walk starts at root");
        if !include_directory(relative.parent().unwrap_or(Path::new("")), language) {
            continue;
        }
        // Retain unselected native paths to distinguish a header-only package
        // from one whose translation units belong to the other language.
        let bytes = if native_kind.is_some_and(|kind| !kind.selected(languages)) {
            Vec::new()
        } else {
            std::fs::read(path)
                .map_err(|e| Error::new(format!("cannot read `{}`: {e}", path.display())))?
        };
        group.push(Source {
            path: relative
                .to_string_lossy()
                .replace(std::path::MAIN_SEPARATOR, "/"),
            text: String::from_utf8_lossy(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes))
                .into_owned(),
        });
    }
    Ok(groups)
}
