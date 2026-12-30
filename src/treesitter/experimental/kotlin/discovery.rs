//! Build and package discovery from in-memory workspace `Source` entries.
//!
//! Never touches the filesystem: every decision is derived from the supplied
//! sorted slice of workspace-relative `/`-separated paths and their contents.

use std::collections::{BTreeMap, BTreeSet};

use super::Source;

const BUILD_FILES: [&str; 3] = ["pom.xml", "build.gradle", "build.gradle.kts"];
const SETTINGS_FILES: [&str; 2] = ["settings.gradle", "settings.gradle.kts"];
const BENCHMARKS: &str = "jmh";

/// Discovered build metadata for the Kotlin workspace.
#[derive(Debug, Clone)]
pub(super) struct BuildLayout {
    /// Sorted, deduplicated build root prefixes (`""` for workspace root,
    /// `"core"`, `"services/auth"`, etc.).
    pub roots: Vec<String>,
    /// True when the workspace has any non-root build directory (multi-module).
    pub multi_module: bool,
}

/// Discovery metadata for a single Kotlin source file.
#[derive(Debug, Clone)]
pub(super) struct KotlinFile<'a> {
    pub source: &'a Source,
    /// Index into `BuildLayout::roots`.
    pub build_id: usize,
    /// Segments beneath top-level package `"kotlin"`: build module path (when
    /// multi-module) followed by declared Kotlin package segments.
    pub modules: Vec<String>,
    /// Declared Kotlin package segments (without build module path).
    pub pkg_segments: Vec<String>,
    pub is_test: bool,
}

/// Discover build roots from manifest entries in `files`.
pub(super) fn discover_builds(files: &[Source]) -> BuildLayout {
    let mut raw_build_dirs = BTreeSet::new();
    let mut settings_dirs = BTreeSet::new();
    let mut manifest_texts: BTreeMap<String, &str> = BTreeMap::new();

    for file in files {
        let (dir, name) = split_dir_name(&file.path);
        if BUILD_FILES.contains(&name) {
            raw_build_dirs.insert(dir.to_owned());
            manifest_texts.insert(file.path.clone(), file.text.as_str());
        } else if SETTINGS_FILES.contains(&name) {
            settings_dirs.insert(dir.to_owned());
            manifest_texts.insert(file.path.clone(), file.text.as_str());
        }
    }

    // Filter out build files located under another build's `src/` directory
    // (e.g. `src/test/resources/sample/pom.xml`).
    let mut roots: BTreeSet<String> = raw_build_dirs
        .iter()
        .filter(|dir| !is_under_enclosing_src(dir, &raw_build_dirs))
        .cloned()
        .collect();

    // Also register Gradle `include(...)` subproject directories that contain
    // `.kt` files even if they omit a local `build.gradle(.kts)`.
    let kt_dirs: BTreeSet<&str> = files
        .iter()
        .filter(|f| is_kotlin_source(&f.path))
        .map(|f| split_dir_name(&f.path).0)
        .collect();
    for settings_dir in &settings_dirs {
        if is_under_enclosing_src(settings_dir, &raw_build_dirs) {
            continue;
        }
        for file_name in SETTINGS_FILES {
            let key = join_path(settings_dir, file_name);
            if let Some(text) = manifest_texts.get(&key) {
                for rel in gradle_included_dirs(text) {
                    let full = join_path(settings_dir, &rel);
                    if !is_under_enclosing_src(&full, &raw_build_dirs)
                        && kt_dirs.iter().any(|d| is_same_or_descendant(d, &full))
                    {
                        roots.insert(full);
                    }
                }
            }
        }
    }

    // Include root `""` so files outside any sub-build have a stable owner.
    let root_refs: BTreeSet<&str> = roots.iter().map(String::as_str).collect();
    if roots.is_empty()
        || kt_dirs
            .iter()
            .any(|dir| find_enclosing_build(dir, &root_refs).is_none())
    {
        roots.insert(String::new());
    }

    let roots_vec: Vec<String> = roots.into_iter().collect();
    let multi_module = roots_vec.iter().any(|root| !root.is_empty());

    BuildLayout {
        roots: roots_vec,
        multi_module,
    }
}

/// Collect and classify all `.kt` source files in `files`.
pub(super) fn discover_kotlin_files<'a>(
    files: &'a [Source],
    builds: &BuildLayout,
) -> Vec<KotlinFile<'a>> {
    let root_set: BTreeSet<&str> = builds.roots.iter().map(String::as_str).collect();
    let mut out = Vec::new();
    for source in files {
        if !is_kotlin_source(&source.path) {
            continue;
        }
        let (dir, _) = split_dir_name(&source.path);
        let build_root = find_enclosing_build(dir, &root_set).unwrap_or("");
        let build_id = builds
            .roots
            .binary_search_by(|r| r.as_str().cmp(build_root))
            .unwrap_or(0);
        let pkg_segments = declared_package(&source.text);
        let mut modules = Vec::new();
        if builds.multi_module && !build_root.is_empty() {
            modules.extend(
                build_root
                    .split('/')
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned),
            );
        }
        modules.extend(pkg_segments.iter().cloned());

        let inside_build = strip_prefix_dir(&source.path, build_root);
        let parts: Vec<&str> = inside_build.split('/').collect();
        let directories = &parts[..parts.len().saturating_sub(1)];
        let set = source_set(directories);
        let is_test = set == Some(BENCHMARKS) || is_test_path(directories, set);

        out.push(KotlinFile {
            source,
            build_id,
            modules,
            pkg_segments,
            is_test,
        });
    }
    out
}

pub(super) fn is_kotlin_source(path: &str) -> bool {
    let (_, name) = split_dir_name(path);
    name.len() > 3 && name.ends_with(".kt")
}

/// Split a `'/'`-separated relative path into `(dir, file_name)`.
/// Returns `("", path)` when there is no `'/'`.
pub(super) fn split_dir_name(path: &str) -> (&str, &str) {
    match path.rsplit_once('/') {
        Some((dir, name)) => (dir, name),
        None => ("", path),
    }
}

fn join_path(dir: &str, name: &str) -> String {
    if dir.is_empty() {
        name.to_owned()
    } else if name.is_empty() {
        dir.to_owned()
    } else {
        format!("{dir}/{name}")
    }
}

fn is_same_or_descendant(path: &str, ancestor: &str) -> bool {
    if ancestor.is_empty() {
        return true;
    }
    path == ancestor
        || path
            .strip_prefix(ancestor)
            .is_some_and(|rest| rest.starts_with('/'))
}

fn strip_prefix_dir<'a>(path: &'a str, dir: &str) -> &'a str {
    if dir.is_empty() {
        path
    } else {
        path.strip_prefix(dir)
            .and_then(|rest| rest.strip_prefix('/'))
            .unwrap_or(path)
    }
}

fn is_under_enclosing_src(dir: &str, build_dirs: &BTreeSet<String>) -> bool {
    let mut cur = dir;
    while !cur.is_empty() {
        let (parent, name) = split_dir_name(cur);
        if name == "src" && build_dirs.contains(parent) {
            return true;
        }
        cur = parent;
    }
    false
}

fn find_enclosing_build<'a>(dir: &'a str, roots: &BTreeSet<&'a str>) -> Option<&'a str> {
    let mut cur = dir;
    loop {
        if let Some(&found) = roots.get(cur) {
            return Some(found);
        }
        if cur.is_empty() {
            return None;
        }
        cur = split_dir_name(cur).0;
    }
}

/// Extract relative subproject directories from literal Gradle `include(...)`
/// statements. Handles Kotlin DSL (`include(":core", ":services:auth")`),
/// Groovy DSL (`include ':core', ':services:auth'`), semicolon-separated
/// statements, and multiline continuations while ignoring comments, strings,
/// and non-literal argument expressions.
pub(super) fn gradle_included_dirs(settings: &str) -> Vec<String> {
    let cleaned = strip_gradle_comments(settings);
    let bytes = cleaned.as_bytes();
    let mut dirs = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if matches!(bytes[i], b'"' | b'\'') {
            i = skip_gradle_string(bytes, i);
            continue;
        }
        if bytes[i..].starts_with(b"include")
            && !bytes[..i]
                .last()
                .is_some_and(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.'))
            && !bytes
                .get(i + 7)
                .is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'_')
        {
            let j = skip_hws_and_cont(bytes, i + 7);
            if bytes.get(j) == Some(&b'(') {
                i = parse_paren_includes(&cleaned, j + 1, &mut dirs);
                continue;
            }
            if matches!(bytes.get(j), Some(b'"' | b'\'')) && !is_triple_quote(bytes, j) {
                i = parse_groovy_includes(&cleaned, j, &mut dirs);
                continue;
            }
            i += 7;
            continue;
        }
        i += 1;
    }
    dirs.sort();
    dirs.dedup();
    dirs
}

fn strip_gradle_comments(source: &str) -> String {
    let bytes = source.as_bytes();
    let mut out = String::with_capacity(source.len());
    let mut i = 0;
    let mut in_block = false;
    let mut in_line = false;
    let mut quote: Option<(u8, bool)> = None;
    while i < bytes.len() {
        if in_line {
            if bytes[i] == b'\n' {
                in_line = false;
                out.push('\n');
            }
            i += 1;
            continue;
        }
        if in_block {
            if bytes[i..].starts_with(b"*/") {
                in_block = false;
                out.push(' ');
                i += 2;
            } else {
                if bytes[i] == b'\n' {
                    out.push('\n');
                }
                i += 1;
            }
            continue;
        }
        if let Some((q, triple)) = quote {
            if triple {
                if bytes[i..].starts_with(&[q, q, q]) {
                    out.push(q as char);
                    out.push(q as char);
                    out.push(q as char);
                    quote = None;
                    i += 3;
                    continue;
                }
            } else if bytes[i] == b'\\' && i + 1 < bytes.len() {
                out.push('\\');
                i += 1;
                let ch = source[i..].chars().next().unwrap_or('\0');
                out.push(ch);
                i += ch.len_utf8();
                continue;
            } else if bytes[i] == q {
                out.push(q as char);
                quote = None;
                i += 1;
                continue;
            }
            let ch = source[i..].chars().next().unwrap_or('\0');
            out.push(ch);
            i += ch.len_utf8();
            continue;
        }
        if bytes[i..].starts_with(b"//") {
            in_line = true;
            i += 2;
            continue;
        }
        if bytes[i..].starts_with(b"/*") {
            in_block = true;
            i += 2;
            continue;
        }
        if is_triple_quote(bytes, i) {
            let q = bytes[i];
            out.push(q as char);
            out.push(q as char);
            out.push(q as char);
            quote = Some((q, true));
            i += 3;
            continue;
        }
        if matches!(bytes[i], b'"' | b'\'') {
            quote = Some((bytes[i], false));
        }
        let ch = source[i..].chars().next().unwrap_or('\0');
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn is_triple_quote(bytes: &[u8], i: usize) -> bool {
    matches!(bytes.get(i), Some(b'"' | b'\''))
        && bytes.get(i + 1) == bytes.get(i)
        && bytes.get(i + 2) == bytes.get(i)
}

fn skip_gradle_string(bytes: &[u8], start: usize) -> usize {
    let q = bytes[start];
    if is_triple_quote(bytes, start) {
        let mut i = start + 3;
        while i < bytes.len() {
            if bytes[i..].starts_with(&[q, q, q]) {
                return i + 3;
            }
            i += 1;
        }
        return bytes.len();
    }
    let mut i = start + 1;
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 1 < bytes.len() {
            i += 2;
            continue;
        }
        if bytes[i] == q {
            return i + 1;
        }
        i += 1;
    }
    bytes.len()
}

fn read_simple_string(text: &str, start: usize) -> Option<(&str, usize)> {
    let bytes = text.as_bytes();
    let q = *bytes.get(start)?;
    if !matches!(q, b'"' | b'\'') || is_triple_quote(bytes, start) {
        return None;
    }
    let mut i = start + 1;
    while i < bytes.len() {
        if bytes[i] == b'\\' || bytes[i] == b'\n' || bytes[i] == b'\r' {
            return None;
        }
        if bytes[i] == q {
            return Some((&text[start + 1..i], i + 1));
        }
        i += 1;
    }
    None
}

fn skip_hws_and_cont(bytes: &[u8], mut i: usize) -> usize {
    while i < bytes.len() {
        match bytes[i] {
            b' ' | b'\t' => i += 1,
            b'\\' if bytes.get(i + 1) == Some(&b'\n') => i += 2,
            b'\\' if bytes.get(i + 1) == Some(&b'\r') && bytes.get(i + 2) == Some(&b'\n') => i += 3,
            _ => break,
        }
    }
    i
}

fn skip_ws_and_cont(bytes: &[u8], mut i: usize) -> usize {
    while i < bytes.len() {
        match bytes[i] {
            b' ' | b'\t' | b'\r' | b'\n' => i += 1,
            b'\\' if bytes.get(i + 1) == Some(&b'\n') => i += 2,
            b'\\' if bytes.get(i + 1) == Some(&b'\r') && bytes.get(i + 2) == Some(&b'\n') => i += 3,
            _ => break,
        }
    }
    i
}

fn parse_paren_includes(text: &str, mut i: usize, out: &mut Vec<String>) -> usize {
    let bytes = text.as_bytes();
    loop {
        i = skip_ws_and_cont(bytes, i);
        if i >= bytes.len() {
            return i;
        }
        if bytes[i] == b')' {
            return i + 1;
        }
        if bytes[i] == b',' {
            i += 1;
            continue;
        }
        if let Some((lit, next)) = read_simple_string(text, i) {
            let after = skip_ws_and_cont(bytes, next);
            if matches!(bytes.get(after), Some(b',' | b')')) {
                record_module_literal(lit, out);
                i = after;
                continue;
            }
        }
        let mut depth = 0usize;
        while i < bytes.len() {
            match bytes[i] {
                b'"' | b'\'' => i = skip_gradle_string(bytes, i),
                b'(' | b'[' | b'{' => {
                    depth += 1;
                    i += 1;
                }
                b')' | b']' | b'}' if depth > 0 => {
                    depth -= 1;
                    i += 1;
                }
                b')' => return i + 1,
                b',' => {
                    i += 1;
                    break;
                }
                _ => i += 1,
            }
        }
    }
}

fn parse_groovy_includes(text: &str, mut i: usize, out: &mut Vec<String>) -> usize {
    let bytes = text.as_bytes();
    loop {
        if i >= bytes.len() || matches!(bytes[i], b';' | b'\n' | b'\r' | b'}') {
            return i;
        }
        if let Some((lit, next)) = read_simple_string(text, i) {
            let after = skip_hws_and_cont(bytes, next);
            match bytes.get(after) {
                Some(b',') => {
                    record_module_literal(lit, out);
                    i = skip_ws_and_cont(bytes, after + 1);
                    continue;
                }
                None | Some(b';' | b'\n' | b'\r' | b'}') => {
                    record_module_literal(lit, out);
                    return after;
                }
                _ => {}
            }
        }
        let mut found_comma = false;
        while i < bytes.len() {
            match bytes[i] {
                b'"' | b'\'' => i = skip_gradle_string(bytes, i),
                b';' | b'\n' | b'\r' | b'}' => return i,
                b',' => {
                    i = skip_ws_and_cont(bytes, i + 1);
                    found_comma = true;
                    break;
                }
                _ => i += 1,
            }
        }
        if !found_comma {
            return i;
        }
    }
}

fn record_module_literal(raw: &str, out: &mut Vec<String>) {
    let raw = raw.trim().trim_matches(':');
    if !raw.is_empty() && !raw.contains(['$', '*', ' ', '\t', '\r', '\n', '\\']) {
        let path = raw.replace(':', "/");
        if !path
            .split('/')
            .any(|seg| seg.is_empty() || seg == ".." || seg == ".")
        {
            out.push(path);
        }
    }
}

/// The `src/<set>/...` source set a file belongs to.
pub(super) fn source_set<'a>(directories: &[&'a str]) -> Option<&'a str> {
    let at = directories.iter().position(|dir| *dir == "src")?;
    directories.get(at + 1).copied()
}

/// Whether a file belongs to a test source set (`test`, `androidTest`,
/// `commonTest`, `jvmTest`, `integrationTest`, `testFixtures`, `*Test`, `*Tests`)
/// or, outside `src/<set>`, lives in a `test` / `tests` directory.
pub(super) fn is_test_path(directories: &[&str], set: Option<&str>) -> bool {
    match set {
        Some(set) => set.starts_with("test") || set.ends_with("Test") || set.ends_with("Tests"),
        None => directories
            .iter()
            .any(|dir| matches!(*dir, "test" | "tests")),
    }
}

/// Parse the segments of a Kotlin file's `package` header, skipping BOM,
/// whitespace, comments, and leading `@file:...` annotations.
pub(super) fn declared_package(source: &str) -> Vec<String> {
    let source = source.strip_prefix('\u{feff}').unwrap_or(source);
    let bytes = source.as_bytes();
    let mut pos = 0;
    loop {
        pos = skip_trivia(bytes, pos);
        if bytes.get(pos) == Some(&b'@') {
            pos = skip_annotation(bytes, pos);
            continue;
        }
        break;
    }
    let rest = &source[pos..];
    let Some(after) = rest.strip_prefix("package") else {
        return Vec::new();
    };
    if !after.starts_with(char::is_whitespace) && !after.starts_with("/*") {
        return Vec::new();
    }
    let mut cleaned = String::new();
    let mut tail = after;
    while !tail.is_empty() {
        if let Some(after_block) = tail.strip_prefix("/*") {
            match after_block.find("*/") {
                Some(end) => {
                    tail = &after_block[end + 2..];
                    cleaned.push(' ');
                }
                None => break,
            }
        } else if tail.starts_with("//") || tail.starts_with(';') || tail.starts_with('\n') {
            break;
        } else {
            let ch = tail.chars().next().unwrap();
            cleaned.push(ch);
            tail = &tail[ch.len_utf8()..];
        }
    }
    cleaned
        .trim()
        .split('.')
        .map(|segment| segment.trim().trim_matches('`').to_owned())
        .filter(|segment| !segment.is_empty())
        .collect()
}

fn skip_trivia(bytes: &[u8], mut pos: usize) -> usize {
    while pos < bytes.len() {
        if bytes[pos].is_ascii_whitespace() {
            pos += 1;
        } else if bytes[pos..].starts_with(b"//") {
            pos += 2;
            while pos < bytes.len() && bytes[pos] != b'\n' {
                pos += 1;
            }
        } else if bytes[pos..].starts_with(b"/*") {
            pos += 2;
            while pos + 1 < bytes.len() && !(bytes[pos] == b'*' && bytes[pos + 1] == b'/') {
                pos += 1;
            }
            pos = (pos + 2).min(bytes.len());
        } else {
            break;
        }
    }
    pos
}

fn skip_annotation(bytes: &[u8], mut pos: usize) -> usize {
    pos += 1;
    while pos < bytes.len()
        && (bytes[pos].is_ascii_alphanumeric()
            || matches!(bytes[pos], b'_' | b'$' | b'.' | b':' | b'`'))
    {
        pos += 1;
    }
    pos = skip_trivia(bytes, pos);
    if !matches!(bytes.get(pos), Some(b'(' | b'[')) {
        return pos;
    }
    let mut depth = 0usize;
    while pos < bytes.len() {
        pos = skip_trivia(bytes, pos);
        if pos >= bytes.len() {
            break;
        }
        if bytes[pos..].starts_with(b"\"\"\"") {
            pos += 3;
            while pos + 2 < bytes.len() && !bytes[pos..].starts_with(b"\"\"\"") {
                pos += 1;
            }
            pos = (pos + 3).min(bytes.len());
            continue;
        }
        match bytes[pos] {
            b'"' | b'\'' => {
                let quote = bytes[pos];
                pos += 1;
                while pos < bytes.len() {
                    if bytes[pos] == b'\\' {
                        pos = (pos + 2).min(bytes.len());
                    } else if bytes[pos] == quote {
                        pos += 1;
                        break;
                    } else {
                        pos += 1;
                    }
                }
            }
            b'(' | b'[' => {
                depth += 1;
                pos += 1;
            }
            b')' | b']' => {
                depth = depth.saturating_sub(1);
                pos += 1;
                if depth == 0 {
                    break;
                }
            }
            _ => pos += 1,
        }
    }
    pos
}

#[cfg(test)]
mod tests {
    use super::*;

    fn src(path: &str, text: &str) -> Source {
        Source {
            path: path.to_owned(),
            text: text.to_owned(),
        }
    }

    #[test]
    fn declared_package_skips_bom_comments_and_file_annotations() {
        assert_eq!(
            declared_package(
                "\u{feff}/* header\npackage nope */\n// package nope\n@file:Suppress(\"UNUSED\", \"a)b\")\npackage com.example.`when`\n"
            ),
            ["com", "example", "when"]
        );
        assert_eq!(
            declared_package("@file:[JvmName(\"X\") Suppress(\"Y\")]\npackage a.b; class C\n"),
            ["a", "b"]
        );
        assert!(declared_package("import a.b\npackage c\n").is_empty());
        assert!(declared_package("class packaged {}\n").is_empty());
    }

    #[test]
    fn test_source_sets_cover_android_kmp_and_fallback_dirs() {
        for (dirs, expected) in [
            (&["src", "main", "kotlin"][..], false),
            (&["src", "commonMain", "kotlin"][..], false),
            (&["src", "test", "kotlin"][..], true),
            (&["src", "androidTest", "kotlin"][..], true),
            (&["src", "commonTest", "kotlin"][..], true),
            (&["src", "jvmTest", "kotlin"][..], true),
            (&["src", "integrationTests", "kotlin"][..], true),
            (&["src", "testFixtures", "kotlin"][..], true),
            (&["src", "main", "kotlin", "test"][..], false),
            (&["tests", "unit"][..], true),
            (&["lib"][..], false),
        ] {
            assert_eq!(is_test_path(dirs, source_set(dirs)), expected, "{dirs:?}");
        }
    }

    #[test]
    fn gradle_include_and_resource_build_files_are_handled() {
        let files = vec![
            src(
                "settings.gradle.kts",
                "include(\":core\", \":services:auth\")\n// include(\":ignored\")\n",
            ),
            src("build.gradle.kts", ""),
            src("core/build.gradle.kts", ""),
            src("core/src/main/kotlin/c/Core.kt", "package c\nclass Core\n"),
            src("core/src/test/resources/sample/pom.xml", "<project/>"),
            src(
                "core/src/test/resources/sample/src/main/kotlin/s/S.kt",
                "package s\n",
            ),
            src(
                "services/auth/src/main/kotlin/a/Auth.kt",
                "package a\nclass Auth\n",
            ),
            src(
                "src/androidTest/kotlin/app/AppTest.kt",
                "package app\nclass AppTest\n",
            ),
        ];
        let builds = discover_builds(&files);
        assert!(builds.multi_module);
        assert_eq!(builds.roots, ["", "core", "services/auth"]);

        let kt = discover_kotlin_files(&files, &builds);
        assert_eq!(kt.len(), 4);
        assert_eq!(kt[0].modules, ["core", "c"]);
        assert_eq!(kt[1].build_id, kt[0].build_id);
        assert_eq!(kt[1].modules, ["core", "s"]);
        assert!(kt[1].is_test);
        assert_eq!(kt[2].modules, ["services", "auth", "a"]);
        assert!(!kt[2].is_test);
        assert_eq!(kt[3].modules, ["app"]);
        assert!(kt[3].is_test);
    }

    #[test]
    fn standalone_workspace_omits_build_module_prefix() {
        let files = vec![
            src("build.gradle", ""),
            src(
                "src/main/kotlin/com/example/a/A.kt",
                "package com.example.a\nclass A\n",
            ),
        ];
        let builds = discover_builds(&files);
        assert!(!builds.multi_module);
        let kt = discover_kotlin_files(&files, &builds);
        assert_eq!(kt[0].modules, ["com", "example", "a"]);
        assert!(!kt[0].is_test);
    }

    #[test]
    fn gradle_include_handles_semicolons_multiline_groovy_and_literals_only() {
        assert_eq!(
            gradle_included_dirs("include(\":a\"); include(\":b\")\n"),
            ["a", "b"]
        );
        assert_eq!(
            gradle_included_dirs("include ':a',\n    ':b'\nrootProject.name = ':ignored'\n"),
            ["a", "b"]
        );
        assert_eq!(
            gradle_included_dirs("include ':a', /* comment */\n    ':b'; include ':c'\n"),
            ["a", "b", "c"]
        );
        assert_eq!(
            gradle_included_dirs("include ':a', \\\n    ':b'\n"),
            ["a", "b"]
        );
        assert_eq!(
            gradle_included_dirs(
                "include(\":a(1)\", \":b\" + suffix, helper(\":ignored\"), \":c\",)\n"
            ),
            ["a(1)", "c"]
        );
        assert_eq!(
            gradle_included_dirs(
                "includeBuild(\":ignored\")\nmyinclude(\":ignored2\")\nfoo.include(\":ignored3\")\nval s = \"include(':ignored4')\"\n"
            ),
            Vec::<String>::new()
        );
        assert_eq!(
            gradle_included_dirs(
                "// 註解\ninclude(\":ok\", \"../escape\", \"./x\", \"$dyn\", \"*.kt\")\nval label = \"Café\"\n"
            ),
            ["ok"]
        );
        assert_eq!(
            gradle_included_dirs("include(\":unclosed\""),
            Vec::<String>::new()
        );
    }
}
