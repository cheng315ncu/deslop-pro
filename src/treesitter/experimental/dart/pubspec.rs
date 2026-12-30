use std::collections::HashMap;

pub(super) const PACKAGE_ROOT: &str = "dart";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct PubPackage {
    /// Workspace-relative directory containing `pubspec.yaml` (`""` for workspace root).
    pub dir: String,
    /// Declared pub package name from `pubspec.yaml`.
    pub name: String,
    /// Stable module root segment under `"dart"` (equals `name` unless disambiguated).
    pub module_root: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum UriTarget {
    Internal(String),
    ExcludedGenerated(String),
    External,
    AmbiguousPackage,
    OutsideWorkspace,
    Invalid,
}

#[derive(Debug, Default)]
pub(super) struct PackageIndex {
    /// Sorted longest directory prefix first, then lexicographically for determinism.
    packages: Vec<PubPackage>,
    /// `None` marks a package name declared by multiple distinct `pubspec.yaml` files.
    by_name: HashMap<String, Option<usize>>,
}

impl PackageIndex {
    pub(super) fn from_manifests<'a>(
        manifests: impl IntoIterator<Item = (&'a str, &'a str)>,
    ) -> (Self, Vec<(String, String)>) {
        let mut warnings = Vec::new();
        let mut packages = Vec::new();
        let mut manifest_entries: Vec<(&str, &str)> = manifests.into_iter().collect();
        // Process shallowest directories first so test-fixture pubspecs nested under
        // an enclosing package's test directory are recognized and skipped.
        manifest_entries.sort_by(|(a, _), (b, _)| {
            parent_dir(a)
                .len()
                .cmp(&parent_dir(b).len())
                .then_with(|| a.cmp(b))
        });

        for (path, text) in manifest_entries {
            let dir = parent_dir(path).to_owned();
            if is_test_fixture_dir(&dir, &packages) {
                continue;
            }
            match parse_pubspec(text) {
                ParsedPubspec::Named(name) => {
                    packages.push(PubPackage {
                        dir,
                        module_root: name.clone(),
                        name,
                    });
                }
                ParsedPubspec::WorkspaceRootWithoutName => {}
                ParsedPubspec::MissingName => {
                    warnings.push((
                        path.to_owned(),
                        "pubspec.yaml has no valid top-level `name` field".to_owned(),
                    ));
                }
                ParsedPubspec::InvalidName(reason) => {
                    warnings.push((
                        path.to_owned(),
                        format!("invalid pubspec.yaml name: {reason}"),
                    ));
                }
            }
        }

        // Disambiguate duplicate pub package names deterministically before sorting by dir depth.
        let mut name_counts: HashMap<String, usize> = HashMap::new();
        for pkg in &packages {
            *name_counts.entry(pkg.name.clone()).or_default() += 1;
        }
        for pkg in &mut packages {
            if name_counts.get(&pkg.name).copied().unwrap_or(0) > 1 {
                let suffix = if pkg.dir.is_empty() {
                    "root".to_owned()
                } else {
                    pkg.dir.replace('/', "_")
                };
                pkg.module_root = format!("{}@{suffix}", pkg.name);
                warnings.push((
                    join_path(&pkg.dir, "pubspec.yaml"),
                    format!("duplicate pub package name `{}` in workspace", pkg.name),
                ));
            }
        }

        packages.sort_by(|a, b| {
            b.dir
                .len()
                .cmp(&a.dir.len())
                .then_with(|| a.dir.cmp(&b.dir))
        });

        let mut by_name = HashMap::new();
        for (idx, pkg) in packages.iter().enumerate() {
            by_name
                .entry(pkg.name.clone())
                .and_modify(|slot| *slot = None)
                .or_insert(Some(idx));
        }

        (Self { packages, by_name }, warnings)
    }

    pub(super) fn owner_of<'a>(&'a self, path: &str) -> Option<&'a PubPackage> {
        self.packages.iter().find(|pkg| {
            if pkg.dir.is_empty() {
                true
            } else {
                path.strip_prefix(pkg.dir.as_str())
                    .is_some_and(|rest| rest.starts_with('/'))
            }
        })
    }

    pub(super) fn module_path(&self, path: &str) -> Vec<String> {
        let trimmed = path.strip_suffix(".dart").unwrap_or(path);
        if let Some(pkg) = self.owner_of(path) {
            let rel = if pkg.dir.is_empty() {
                trimmed
            } else {
                trimmed
                    .strip_prefix(pkg.dir.as_str())
                    .and_then(|rest| rest.strip_prefix('/'))
                    .unwrap_or(trimmed)
            };
            let mut modules = Vec::with_capacity(4);
            modules.push(pkg.module_root.clone());
            modules.extend(
                rel.split('/')
                    .filter(|seg| !seg.is_empty())
                    .map(str::to_owned),
            );
            modules
        } else {
            trimmed
                .split('/')
                .filter(|seg| !seg.is_empty())
                .map(str::to_owned)
                .collect()
        }
    }

    pub(super) fn is_test_path(&self, path: &str) -> bool {
        let rel = match self.owner_of(path) {
            Some(pkg) if !pkg.dir.is_empty() => path
                .strip_prefix(pkg.dir.as_str())
                .and_then(|rest| rest.strip_prefix('/'))
                .unwrap_or(path),
            _ => path,
        };
        let (dir, file_name) = match rel.rsplit_once('/') {
            Some((dir, name)) => (dir, name),
            None => ("", rel),
        };
        if file_name.ends_with("_test.dart") {
            return true;
        }
        if dir.is_empty() || dir == "lib" || dir.starts_with("lib/") {
            return false;
        }
        dir.split('/')
            .any(|seg| matches!(seg, "test" | "tests" | "integration_test" | "test_driver"))
    }

    pub(super) fn resolve_uri(&self, from_path: &str, uri: &str) -> UriTarget {
        if uri.is_empty() {
            return UriTarget::Invalid;
        }
        if uri.starts_with("dart:") {
            return UriTarget::External;
        }
        if let Some(rest) = uri.strip_prefix("package:") {
            let Some((pkg_name, rel)) = rest.split_once('/') else {
                return UriTarget::Invalid;
            };
            if pkg_name.is_empty() || rel.is_empty() || rel.starts_with('/') {
                return UriTarget::Invalid;
            }
            let Some(slot) = self.by_name.get(pkg_name) else {
                return UriTarget::External;
            };
            let Some(idx) = slot else {
                return UriTarget::AmbiguousPackage;
            };
            let pkg = &self.packages[*idx];
            let Some(normalized) = normalize_relative(&[], rel) else {
                return UriTarget::OutsideWorkspace;
            };
            let lib_dir = join_path(&pkg.dir, "lib");
            let full = join_path(&lib_dir, &normalized);
            return classify_internal(full);
        }
        if has_uri_scheme(uri) {
            return UriTarget::External;
        }
        if uri.starts_with('/') {
            return UriTarget::OutsideWorkspace;
        }
        let base_dir = parent_dir(from_path);
        let base_segs: Vec<&str> = if base_dir.is_empty() {
            Vec::new()
        } else {
            base_dir.split('/').collect()
        };
        let Some(normalized) = normalize_relative(&base_segs, uri) else {
            return UriTarget::OutsideWorkspace;
        };
        classify_internal(normalized)
    }
}

pub(super) fn is_pubspec(path: &str) -> bool {
    path == "pubspec.yaml" || path.ends_with("/pubspec.yaml")
}

pub(super) fn is_excluded_dart_path(path: &str) -> bool {
    path.ends_with(".g.dart") || path.ends_with(".freezed.dart")
}

pub(super) fn is_dart_source(path: &str) -> bool {
    path.ends_with(".dart") && !is_excluded_dart_path(path)
}

fn classify_internal(path: String) -> UriTarget {
    if is_excluded_dart_path(&path) {
        UriTarget::ExcludedGenerated(path)
    } else {
        UriTarget::Internal(path)
    }
}

fn parent_dir(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(dir, _)| dir)
}

fn join_path(dir: &str, rel: &str) -> String {
    if dir.is_empty() {
        rel.to_owned()
    } else if rel.is_empty() {
        dir.to_owned()
    } else {
        format!("{dir}/{rel}")
    }
}

fn dir_is_within(path: &str, prefix: &str) -> bool {
    prefix.is_empty()
        || path
            .strip_prefix(prefix)
            .is_some_and(|rest| rest.starts_with('/'))
}

fn is_test_fixture_dir(dir: &str, accepted: &[PubPackage]) -> bool {
    let enclosing = accepted
        .iter()
        .filter(|pkg| dir_is_within(dir, &pkg.dir))
        .max_by_key(|pkg| pkg.dir.len());
    let rel = match enclosing {
        Some(pkg) if !pkg.dir.is_empty() => dir
            .strip_prefix(pkg.dir.as_str())
            .and_then(|rest| rest.strip_prefix('/'))
            .unwrap_or(dir),
        _ => dir,
    };
    let first = rel.split('/').next().unwrap_or("");
    matches!(first, "test" | "tests" | "integration_test" | "test_driver")
}

fn has_uri_scheme(uri: &str) -> bool {
    let before_slash = uri.split('/').next().unwrap_or(uri);
    before_slash.contains(':')
}

fn normalize_relative(base: &[&str], rel: &str) -> Option<String> {
    let mut parts: Vec<&str> = base.to_vec();
    for seg in rel.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            other => parts.push(other),
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

enum ParsedPubspec {
    Named(String),
    WorkspaceRootWithoutName,
    MissingName,
    InvalidName(String),
}

fn parse_pubspec(text: &str) -> ParsedPubspec {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut name: Option<Result<String, String>> = None;
    let mut has_workspace = false;

    for raw_line in text.lines() {
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        if line.is_empty() || line.starts_with([' ', '\t']) {
            continue;
        }
        let trimmed = line.trim_end();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed == "---" || trimmed == "..." {
            continue;
        }
        let Some((key, rest)) = trimmed.split_once(':') else {
            continue;
        };
        if !rest.is_empty() && !rest.starts_with([' ', '\t']) {
            continue;
        }
        match key {
            "workspace" => has_workspace = true,
            "name" => {
                name = Some(parse_yaml_scalar(rest.trim()));
            }
            _ => {}
        }
    }

    match name {
        Some(Ok(n)) => ParsedPubspec::Named(n),
        Some(Err(reason)) => ParsedPubspec::InvalidName(reason),
        None if has_workspace => ParsedPubspec::WorkspaceRootWithoutName,
        None => ParsedPubspec::MissingName,
    }
}

fn parse_yaml_scalar(raw: &str) -> Result<String, String> {
    if raw.is_empty() || raw.starts_with('#') {
        return Err("empty package name".to_owned());
    }
    let value = if let Some(inner) = raw.strip_prefix('\'') {
        parse_single_quoted_yaml(inner)?
    } else if let Some(inner) = raw.strip_prefix('"') {
        parse_double_quoted_yaml(inner)?
    } else {
        raw.split(" #")
            .next()
            .unwrap_or(raw)
            .split("\t#")
            .next()
            .unwrap_or(raw)
            .trim()
            .to_owned()
    };
    if value.is_empty()
        || !value
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
    {
        return Err(format!("`{value}` is not a valid Dart package name"));
    }
    Ok(value)
}

fn parse_single_quoted_yaml(mut s: &str) -> Result<String, String> {
    let mut out = String::new();
    while let Some(ch) = s.chars().next() {
        s = &s[ch.len_utf8()..];
        if ch == '\'' {
            if let Some(rest) = s.strip_prefix('\'') {
                out.push('\'');
                s = rest;
            } else {
                let tail = s.trim();
                if tail.is_empty() || tail.starts_with('#') {
                    return Ok(out);
                }
                return Err("unexpected trailing characters after quote".to_owned());
            }
        } else {
            out.push(ch);
        }
    }
    Err("unterminated single-quoted string".to_owned())
}

fn parse_double_quoted_yaml(mut s: &str) -> Result<String, String> {
    let mut out = String::new();
    while let Some(ch) = s.chars().next() {
        s = &s[ch.len_utf8()..];
        if ch == '\\' {
            let escaped = s
                .chars()
                .next()
                .ok_or_else(|| "unterminated escape in double-quoted string".to_owned())?;
            s = &s[escaped.len_utf8()..];
            out.push(escaped);
        } else if ch == '"' {
            let tail = s.trim();
            if tail.is_empty() || tail.starts_with('#') {
                return Ok(out);
            }
            return Err("unexpected trailing characters after quote".to_owned());
        } else {
            out.push(ch);
        }
    }
    Err("unterminated double-quoted string".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_workspace_nested_packages_and_standalone_paths() {
        let (index, warnings) = PackageIndex::from_manifests([
            (
                "pubspec.yaml",
                "name: root_app # main\ndependencies:\n  name: ignored\n",
            ),
            (
                "packages/core/pubspec.yaml",
                "name: 'core_pkg'\nresolution: workspace\n",
            ),
        ]);
        assert!(warnings.is_empty(), "{warnings:?}");

        assert_eq!(
            index.module_path("lib/main.dart"),
            ["root_app", "lib", "main"]
        );
        assert_eq!(
            index.module_path("packages/core/lib/src/util.dart"),
            ["core_pkg", "lib", "src", "util"]
        );
        assert_eq!(
            index.resolve_uri("lib/main.dart", "package:core_pkg/src/util.dart"),
            UriTarget::Internal("packages/core/lib/src/util.dart".to_owned())
        );
        assert_eq!(
            index.resolve_uri("lib/main.dart", "package:other/foo.dart"),
            UriTarget::External
        );
        assert_eq!(
            index.resolve_uri("lib/main.dart", "dart:async"),
            UriTarget::External
        );
        assert_eq!(
            index.resolve_uri("lib/main.dart", "../../outside.dart"),
            UriTarget::OutsideWorkspace
        );
        assert_eq!(
            index.resolve_uri("lib/main.dart", "package:core_pkg/../pubspec.yaml"),
            UriTarget::OutsideWorkspace
        );
        assert_eq!(
            index.resolve_uri("lib/main.dart", "model.g.dart"),
            UriTarget::ExcludedGenerated("lib/model.g.dart".to_owned())
        );
        assert_eq!(
            index.resolve_uri("lib/main.dart", "model.freezed.dart"),
            UriTarget::ExcludedGenerated("lib/model.freezed.dart".to_owned())
        );

        let (standalone, warnings) = PackageIndex::from_manifests([]);
        assert!(warnings.is_empty());
        assert_eq!(standalone.module_path("lib/a.dart"), ["lib", "a"]);
    }

    #[test]
    fn duplicate_package_names_warn_and_are_ambiguous() {
        let (index, warnings) = PackageIndex::from_manifests([
            ("a/pubspec.yaml", "name: dup\n"),
            ("b/pubspec.yaml", "name: dup\n"),
        ]);
        assert_eq!(warnings.len(), 2);
        assert_eq!(
            index.resolve_uri("a/lib/x.dart", "package:dup/y.dart"),
            UriTarget::AmbiguousPackage
        );
        assert_ne!(
            index.module_path("a/lib/x.dart"),
            index.module_path("b/lib/x.dart")
        );
    }

    #[test]
    fn classifies_test_and_generated_paths() {
        let (index, _) = PackageIndex::from_manifests([("pubspec.yaml", "name: app\n")]);
        assert!(index.is_test_path("test/foo_test.dart"));
        assert!(index.is_test_path("test/helpers.dart"));
        assert!(index.is_test_path("integration_test/app.dart"));
        assert!(index.is_test_path("lib/foo_test.dart"));
        assert!(!index.is_test_path("lib/src/test/runner.dart"));
        assert!(!index.is_test_path("lib/service.dart"));
        assert!(is_excluded_dart_path("lib/a.g.dart"));
        assert!(is_excluded_dart_path("lib/a.freezed.dart"));
        assert!(is_dart_source("lib/a.dart"));
        assert!(!is_dart_source("lib/a.g.dart"));
    }

    #[test]
    fn skips_nested_test_fixture_pubspecs_without_breaking_real_packages() {
        let (index, warnings) = PackageIndex::from_manifests([
            ("pubspec.yaml", "name: my_app\n"),
            ("test/fixture_pkg/pubspec.yaml", "name: fixture_pkg\n"),
            ("test/fixtures/sample/pubspec.yaml", "name: my_app\n"),
            ("integration_test/pkg/pubspec.yaml", "name: it_pkg\n"),
            ("test_driver/pkg/pubspec.yaml", "name: td_pkg\n"),
            ("example/pubspec.yaml", "name: example_app\n"),
            ("packages/core/pubspec.yaml", "name: core\n"),
            ("packages/core/test/fixture/pubspec.yaml", "name: core\n"),
            ("pkgs/test/pubspec.yaml", "name: test_pkg\n"),
        ]);
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(
            index.resolve_uri("lib/a.dart", "package:my_app/b.dart"),
            UriTarget::Internal("lib/b.dart".to_owned())
        );
        assert_eq!(
            index.resolve_uri("packages/core/lib/a.dart", "package:core/b.dart"),
            UriTarget::Internal("packages/core/lib/b.dart".to_owned())
        );
        assert!(index.is_test_path("test/fixture_pkg/lib/a.dart"));
        assert!(index.is_test_path("test/fixtures/sample/lib/x.dart"));
        assert!(index.is_test_path("integration_test/pkg/lib/a.dart"));
        assert!(index.is_test_path("test_driver/pkg/lib/a.dart"));
        assert!(index.is_test_path("packages/core/test/fixture/lib/a.dart"));
        assert!(!index.is_test_path("example/lib/main.dart"));
        assert!(!index.is_test_path("pkgs/test/lib/a.dart"));
        assert!(!index.is_test_path("packages/core/lib/src/test/runner.dart"));

        let (no_root, no_root_warnings) = PackageIndex::from_manifests([(
            "test/fixture_pkg/pubspec.yaml",
            "name: fixture_pkg\n",
        )]);
        assert!(no_root_warnings.is_empty(), "{no_root_warnings:?}");
        assert!(no_root.is_test_path("test/fixture_pkg/lib/a.dart"));
    }
}
