//! Manifest discovery, nested CMake project isolation, literal include-path
//! extraction, header reachability, and test classification.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use serde_json::Value;

use super::{
    DiscoveredFile, FileLang, IncludeRef, PackageInfo, Source, SourceKind, WorkspacePlan, extract,
};

const ROOT_PACKAGE: &str = "native";

pub(super) fn discover<'a>(
    files: &'a [Source],
    want_c: bool,
    want_cpp: bool,
    warnings: &mut Vec<(String, String)>,
) -> Result<WorkspacePlan<'a>, crate::Error> {
    let mut classified = Vec::new();
    let mut nested_roots: BTreeSet<String> = BTreeSet::new();

    for source in files {
        let Some(kind) = SourceKind::from_path(&source.path) else {
            continue;
        };
        if kind == SourceKind::CMakeLists {
            let dir = parent_dir(&source.path);
            if !dir.is_empty() && cmake_declares_project(&source.text) {
                nested_roots.insert(dir.to_owned());
            }
        }
        classified.push((source, kind));
    }

    // Build packages: root "native" plus nested CMake project(...) directories.
    let mut packages = vec![PackageInfo {
        name: ROOT_PACKAGE.to_owned(),
        root: String::new(),
        include_dirs: Vec::new(),
    }];
    let mut root_to_pkg: BTreeMap<String, usize> = BTreeMap::new();
    root_to_pkg.insert(String::new(), 0);
    for root in nested_roots {
        let id = packages.len();
        packages.push(PackageInfo {
            name: format!("{ROOT_PACKAGE}/{root}"),
            root: root.clone(),
            include_dirs: Vec::new(),
        });
        root_to_pkg.insert(root, id);
    }

    let assign_package = |path: &str| -> usize {
        let mut dir = parent_dir(path);
        loop {
            if let Some(&id) = root_to_pkg.get(dir) {
                return id;
            }
            if dir.is_empty() {
                return 0;
            }
            dir = parent_dir(dir);
        }
    };

    // Collect candidate source/header entries per package and manifest include paths.
    let mut candidates: Vec<(&'a Source, SourceKind, usize)> = Vec::new();
    let mut package_paths: Vec<Vec<String>> = vec![Vec::new(); packages.len()];
    let mut compile_commands: Vec<(&'a Source, usize)> = Vec::new();
    let mut all_source_paths: BTreeSet<&str> = BTreeSet::new();

    for &(source, kind) in &classified {
        let pkg = assign_package(&source.path);
        match kind {
            SourceKind::CSource
            | SourceKind::CppSource
            | SourceKind::CppHeader
            | SourceKind::PlainHeader => {
                all_source_paths.insert(&source.path);
                candidates.push((source, kind, pkg));
            }
            SourceKind::CMakeLists => {
                let cmake_dir = parent_dir(&source.path);
                let pkg_root = &packages[pkg].root;
                for dir in extract_cmake_include_dirs(&source.text, cmake_dir, pkg_root) {
                    package_paths[pkg].push(dir);
                }
            }
            SourceKind::Makefile => {
                let make_dir = parent_dir(&source.path);
                let pkg_root = &packages[pkg].root;
                for dir in extract_makefile_include_dirs(&source.text, make_dir, pkg_root) {
                    package_paths[pkg].push(dir);
                }
            }
            SourceKind::CompileCommands => {
                compile_commands.push((source, pkg));
            }
        }
    }

    // Parse compile_commands.json entries for per-file -I paths only.
    // Never merge per-TU paths into package-wide include_dirs; unrelated TUs
    // (including tests) must not borrow each other's include directories.
    let mut per_file_includes: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (cc_source, pkg) in compile_commands {
        let pkg_root = &packages[pkg].root;
        match parse_compile_commands(cc_source, pkg_root, &all_source_paths) {
            Ok(file_incs) => {
                for (path, dirs) in file_incs {
                    per_file_includes.entry(path).or_default().extend(dirs);
                }
            }
            Err(msg) => warnings.push((cc_source.path.clone(), msg)),
        }
    }
    for dirs in per_file_includes.values_mut() {
        dedup_preserve_order(dirs);
    }
    for (pkg, mut dirs) in package_paths.into_iter().enumerate() {
        // Include lookup is ordered. Alphabetic sorting can change which header wins.
        dedup_preserve_order(&mut dirs);
        packages[pkg].include_dirs = dirs;
    }

    // Index all physical candidate files by path for include reachability.
    let mut path_to_cand: BTreeMap<&str, usize> = BTreeMap::new();
    let mut pkg_has_concrete = vec![false; packages.len()];
    for (idx, &(source, kind, pkg)) in candidates.iter().enumerate() {
        path_to_cand.insert(&source.path, idx);
        if matches!(
            kind,
            SourceKind::CSource | SourceKind::CppSource | SourceKind::CppHeader
        ) {
            pkg_has_concrete[pkg] = true;
        }
    }

    let mut includes = IncludeIndex {
        candidates: &candidates,
        parsed: vec![None; candidates.len()],
        parsers: extract::Parsers::new()?,
        want_c,
        want_cpp,
    };

    let mut seen_by_c = vec![false; candidates.len()];
    let mut seen_by_cpp = vec![false; candidates.len()];
    let mut queue: VecDeque<(usize, FileLang)> = VecDeque::new();

    for (idx, &(source, kind, pkg)) in candidates.iter().enumerate() {
        match kind {
            SourceKind::CSource if want_c => {
                seen_by_c[idx] = true;
                queue.push_back((idx, FileLang::C));
            }
            SourceKind::CppSource | SourceKind::CppHeader if want_cpp => {
                seen_by_cpp[idx] = true;
                queue.push_back((idx, FileLang::Cpp));
            }
            SourceKind::PlainHeader if !pkg_has_concrete[pkg] => {
                let lang = if want_c && want_cpp {
                    warnings.push((
                        source.path.clone(),
                        "header without a translation unit, select --lang c or --lang cpp"
                            .to_owned(),
                    ));
                    continue;
                } else if want_cpp {
                    FileLang::Cpp
                } else {
                    FileLang::C
                };
                match lang {
                    FileLang::C => seen_by_c[idx] = true,
                    FileLang::Cpp => seen_by_cpp[idx] = true,
                }
                queue.push_back((idx, lang));
            }
            _ => {}
        }
    }

    let effective_incs =
        propagate_header_includes(&mut includes, &packages, &path_to_cand, &per_file_includes)?;

    // BFS transitive include reachability within each package.
    while let Some((idx, lang)) = queue.pop_front() {
        let (source, _, pkg) = candidates[idx];
        let file_incs = effective_incs[idx].as_slice();
        let pkg_incs = packages[pkg].include_dirs.as_slice();
        let pkg_root = &packages[pkg].root;
        for inc in includes.get(idx)? {
            let Some(target_path) =
                resolve_include_path(&source.path, inc, file_incs, pkg_incs, pkg_root, |p| {
                    path_to_cand
                        .get(p)
                        .is_some_and(|&ti| candidates[ti].2 == pkg)
                })
            else {
                continue;
            };
            let target_idx = path_to_cand[target_path.as_str()];
            let target_kind = candidates[target_idx].1;
            if target_kind == SourceKind::PlainHeader {
                let flag = match lang {
                    FileLang::C => &mut seen_by_c[target_idx],
                    FileLang::Cpp => &mut seen_by_cpp[target_idx],
                };
                if !*flag {
                    *flag = true;
                    queue.push_back((target_idx, lang));
                }
            }
        }
    }

    // Build final deterministic list of analyzed physical files (sorted by path).
    let mut selected: Vec<DiscoveredFile<'a>> = Vec::new();
    let mut cand_to_final: Vec<Option<usize>> = vec![None; candidates.len()];
    let mut skipped_headers = Vec::new();
    for (idx, &(source, kind, pkg)) in candidates.iter().enumerate() {
        let c = seen_by_c[idx];
        let cpp = seen_by_cpp[idx];
        if !c && !cpp {
            if kind == SourceKind::PlainHeader && pkg_has_concrete[pkg] {
                skipped_headers.push(source.path.as_str());
            }
            continue;
        }
        let primary_lang = match kind {
            SourceKind::CSource => FileLang::C,
            SourceKind::CppSource | SourceKind::CppHeader => FileLang::Cpp,
            SourceKind::PlainHeader => {
                if c {
                    FileLang::C
                } else {
                    FileLang::Cpp
                }
            }
            _ => unreachable!(),
        };
        let pkg_root = &packages[pkg].root;
        let rel_to_pkg = strip_root(&source.path, pkg_root);
        let (modules, test) = modules_and_test(rel_to_pkg);
        let file_incs = effective_incs[idx].clone();
        let final_idx = selected.len();
        cand_to_final[idx] = Some(final_idx);
        selected.push(DiscoveredFile {
            source,
            package: pkg,
            modules,
            test,
            primary_lang,
            seen_by_cpp: cpp,
            per_file_includes: file_incs,
            includes: Vec::new(),
        });
    }

    if let Some(first) = skipped_headers.first() {
        let count = skipped_headers.len();
        let noun = if count == 1 { "header" } else { "headers" };
        warnings.push((
            (*first).to_owned(),
            format!(
                "skipped {count} .h {noun} with no include path from a selected translation unit"
            ),
        ));
    }

    // Resolve include directives to final file indices (using the same package boundary).
    let final_path_map: BTreeMap<&str, usize> = selected
        .iter()
        .enumerate()
        .map(|(i, f)| (f.source.path.as_str(), i))
        .collect();
    for (idx, final_opt) in cand_to_final.into_iter().enumerate() {
        let Some(final_idx) = final_opt else {
            continue;
        };
        let pkg = selected[final_idx].package;
        let pkg_root = &packages[pkg].root;
        let from_path = &selected[final_idx].source.path;
        let file_incs = &selected[final_idx].per_file_includes;
        let pkg_incs = &packages[pkg].include_dirs;
        let directives = includes.get(idx)?;
        let mut resolved_incs = Vec::with_capacity(directives.len());
        for inc in directives {
            let target = resolve_include_path(from_path, inc, file_incs, pkg_incs, pkg_root, |p| {
                final_path_map
                    .get(p)
                    .is_some_and(|&ti| selected[ti].package == pkg)
            })
            .and_then(|p| final_path_map.get(p.as_str()).copied());
            resolved_incs.push(IncludeRef {
                path: inc.path.clone(),
                quoted: inc.quoted,
                in_extern_c: inc.in_extern_c,
                resolved: target,
            });
        }
        selected[final_idx].includes = resolved_incs;
    }

    Ok(WorkspacePlan {
        packages,
        files: selected,
    })
}

pub(super) fn parent_dir(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(dir, _)| dir)
}

fn strip_root<'a>(path: &'a str, root: &str) -> &'a str {
    if root.is_empty() {
        return path;
    }
    path.strip_prefix(root)
        .and_then(|rest| rest.strip_prefix('/'))
        .unwrap_or(path)
}

fn within_root(path: &str, root: &str) -> bool {
    root.is_empty()
        || path == root
        || path.starts_with(root) && path.as_bytes().get(root.len()) == Some(&b'/')
}

pub(super) fn modules_and_test(rel_path: &str) -> (Vec<String>, bool) {
    let mut parts = rel_path.split('/');
    let file_name = parts.next_back().unwrap_or(rel_path);
    let mut modules = Vec::new();
    let mut test = false;
    for part in parts {
        if !part.is_empty() {
            test |= part.eq_ignore_ascii_case("test") || part.eq_ignore_ascii_case("tests");
            modules.push(part.to_owned());
        }
    }
    let stem = file_name
        .rsplit_once('.')
        .map_or(file_name, |(stem, _)| stem);
    test |= stem == "test"
        || stem == "tests"
        || stem.starts_with("test_")
        || stem.ends_with("_test")
        || stem.ends_with("_tests");
    (modules, test)
}

/// Normalize a relative path lexically using `/` separators.
/// Returns `None` for absolute paths, drive-letter paths, or paths escaping root via `..`.
pub(super) fn normalize_rel_path(base_dir: &str, raw: &str) -> Option<String> {
    let clean = raw.replace('\\', "/");
    if clean.is_empty()
        || clean.starts_with('/')
        || clean.as_bytes().get(1) == Some(&b':')
        || clean.contains('\0')
    {
        return None;
    }
    let mut stack: Vec<&str> = if base_dir.is_empty() {
        Vec::new()
    } else {
        base_dir.split('/').filter(|s| !s.is_empty()).collect()
    };
    for part in clean.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                stack.pop()?;
            }
            other => stack.push(other),
        }
    }
    Some(stack.join("/"))
}

/// Normalize a possibly absolute POSIX-like path lexically for `compile_commands.json` matching.
fn normalize_any_path(base_dir: Option<&str>, raw: &str) -> Option<(bool, String)> {
    let clean = raw.replace('\\', "/");
    if clean.is_empty() || clean.contains('\0') {
        return None;
    }
    let is_abs = clean.starts_with('/') || clean.as_bytes().get(1) == Some(&b':');
    let joined = if is_abs {
        clean
    } else if let Some(base) = base_dir {
        format!("{}/{clean}", base.replace('\\', "/").trim_end_matches('/'))
    } else {
        clean
    };
    let abs = joined.starts_with('/') || joined.as_bytes().get(1) == Some(&b':');
    let drive = if joined.as_bytes().get(1) == Some(&b':') {
        Some(&joined[..2])
    } else {
        None
    };
    let rest = if let Some(d) = drive {
        &joined[d.len()..]
    } else {
        joined.as_str()
    };
    let mut stack: Vec<&str> = Vec::new();
    for part in rest.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                if stack.pop().is_none() && !abs {
                    return None;
                }
            }
            other => stack.push(other),
        }
    }
    let body = stack.join("/");
    let normalized = if let Some(d) = drive {
        if body.is_empty() {
            format!("{d}/")
        } else {
            format!("{d}/{body}")
        }
    } else if abs {
        format!("/{body}")
    } else {
        body
    };
    Some((abs, normalized))
}

pub(super) fn resolve_include_path<F>(
    from_file: &str,
    inc: &IncludeRef,
    file_include_dirs: &[String],
    pkg_include_dirs: &[String],
    pkg_root: &str,
    exists_in_pkg: F,
) -> Option<String>
where
    F: Fn(&str) -> bool,
{
    if inc.quoted {
        let base = parent_dir(from_file);
        if let Some(candidate) = normalize_rel_path(base, &inc.path)
            && within_root(&candidate, pkg_root)
            && exists_in_pkg(&candidate)
        {
            return Some(candidate);
        }
    }
    for dir in file_include_dirs.iter().chain(pkg_include_dirs.iter()) {
        if let Some(candidate) = normalize_rel_path(dir, &inc.path)
            && within_root(&candidate, pkg_root)
            && exists_in_pkg(&candidate)
        {
            return Some(candidate);
        }
    }
    None
}

// A path is needed to establish package boundaries even when its language is
// not selected. Only parse sources reached from an enabled translation unit.
struct IncludeIndex<'a> {
    candidates: &'a [(&'a Source, SourceKind, usize)],
    parsed: Vec<Option<Vec<IncludeRef>>>,
    parsers: extract::Parsers,
    want_c: bool,
    want_cpp: bool,
}

impl IncludeIndex<'_> {
    fn get(&mut self, idx: usize) -> Result<&[IncludeRef], crate::Error> {
        let slot = &mut self.parsed[idx];
        if let Some(parsed) = slot {
            return Ok(parsed);
        }
        let (source, kind, _) = self.candidates[idx];
        let scan_lang = match kind {
            SourceKind::CSource => FileLang::C,
            SourceKind::CppSource | SourceKind::CppHeader => FileLang::Cpp,
            SourceKind::PlainHeader => {
                if self.want_cpp && !self.want_c {
                    FileLang::Cpp
                } else {
                    FileLang::C
                }
            }
            _ => unreachable!(),
        };
        let mut incs = extract::scan_includes(&mut self.parsers, source, scan_lang)?;
        // Plain headers may include C++-guarded headers using `#ifdef __cplusplus extern "C"`.
        if kind == SourceKind::PlainHeader
            && self.want_c
            && self.want_cpp
            && source.text.contains("__cplusplus")
        {
            let cpp_incs = extract::scan_includes(&mut self.parsers, source, FileLang::Cpp)?;
            for inc in cpp_incs {
                if let Some(old) = incs
                    .iter_mut()
                    .find(|old| old.path == inc.path && old.quoted == inc.quoted)
                {
                    old.in_extern_c |= inc.in_extern_c;
                } else {
                    incs.push(inc);
                }
            }
        }
        Ok(slot.insert(incs))
    }
}

fn propagate_header_includes(
    includes: &mut IncludeIndex<'_>,
    packages: &[PackageInfo],
    path_to_cand: &BTreeMap<&str, usize>,
    per_file_includes: &BTreeMap<String, Vec<String>>,
) -> Result<Vec<Vec<String>>, crate::Error> {
    let candidates = includes.candidates;
    let mut effective: Vec<Option<Vec<String>>> = candidates
        .iter()
        .map(|&(source, kind, _)| {
            if let Some(dirs) = per_file_includes.get(&source.path) {
                Some(dirs.clone())
            } else if matches!(kind, SourceKind::CSource | SourceKind::CppSource) {
                Some(Vec::new())
            } else {
                None
            }
        })
        .collect();
    if per_file_includes.is_empty() {
        return Ok(effective
            .into_iter()
            .map(Option::unwrap_or_default)
            .collect());
    }
    // Intersect include dirs across all reaching enabled parents so shared
    // headers never union unrelated TUs' `-I` paths.
    // A header becomes reachable once and can subsequently only lose dirs.
    // Revisit changed headers until stable even for long chains and cycles.
    let mut pending: VecDeque<_> = effective
        .iter()
        .enumerate()
        .filter_map(|(idx, dirs)| dirs.as_ref().map(|_| idx))
        .collect();
    while let Some(idx) = pending.pop_front() {
        let (source, kind, pkg) = candidates[idx];
        let enabled = match kind {
            SourceKind::CSource => includes.want_c,
            SourceKind::CppSource | SourceKind::CppHeader => includes.want_cpp,
            SourceKind::PlainHeader => includes.want_c || includes.want_cpp,
            _ => false,
        };
        if !enabled {
            continue;
        }
        let Some(src_incs) = effective[idx].clone() else {
            continue;
        };
        let pkg_incs = &packages[pkg].include_dirs;
        let pkg_root = &packages[pkg].root;
        for inc in includes.get(idx)? {
            let Some(target_path) =
                resolve_include_path(&source.path, inc, &src_incs, pkg_incs, pkg_root, |p| {
                    path_to_cand
                        .get(p)
                        .is_some_and(|&ti| candidates[ti].2 == pkg)
                })
            else {
                continue;
            };
            let ti = path_to_cand[target_path.as_str()];
            if !matches!(
                candidates[ti].1,
                SourceKind::PlainHeader | SourceKind::CppHeader
            ) || per_file_includes.contains_key(target_path.as_str())
            {
                continue;
            }
            if let Some(dirs) = &mut effective[ti] {
                let old = dirs.len();
                dirs.retain(|d| src_incs.contains(d));
                if dirs.len() == old {
                    continue;
                }
            } else {
                effective[ti] = Some(src_incs.clone());
            }
            pending.push_back(ti);
        }
    }
    Ok(effective
        .into_iter()
        .map(Option::unwrap_or_default)
        .collect())
}

fn dedup_preserve_order(items: &mut Vec<String>) {
    let mut seen = BTreeSet::new();
    items.retain(|item| seen.insert(item.clone()));
}

/// Detect top-level `project(...)` declarations in CMakeLists.txt, ignoring
/// comments (including `#[[...]]`), strings, and `function`/`macro` bodies.
pub(super) fn cmake_declares_project(text: &str) -> bool {
    let cmds = parse_cmake_commands(text);
    let mut fn_depth = 0usize;
    for (name, _) in cmds {
        if name.eq_ignore_ascii_case("function") || name.eq_ignore_ascii_case("macro") {
            fn_depth += 1;
        } else if name.eq_ignore_ascii_case("endfunction") || name.eq_ignore_ascii_case("endmacro")
        {
            fn_depth = fn_depth.saturating_sub(1);
        } else if fn_depth == 0 && name.eq_ignore_ascii_case("project") {
            return true;
        }
    }
    false
}

pub(super) fn extract_cmake_include_dirs(
    text: &str,
    cmake_dir: &str,
    pkg_root: &str,
) -> Vec<String> {
    let cmds = parse_cmake_commands(text);
    let mut out = Vec::new();
    let mut fn_depth = 0usize;
    for (name, args) in cmds {
        if name.eq_ignore_ascii_case("function") || name.eq_ignore_ascii_case("macro") {
            fn_depth += 1;
            continue;
        }
        if name.eq_ignore_ascii_case("endfunction") || name.eq_ignore_ascii_case("endmacro") {
            fn_depth = fn_depth.saturating_sub(1);
            continue;
        }
        if fn_depth > 0 {
            continue;
        }
        let slice = if name.eq_ignore_ascii_case("include_directories") {
            args.as_slice()
        } else if name.eq_ignore_ascii_case("target_include_directories") && args.len() > 1 {
            &args[1..]
        } else {
            continue;
        };
        for arg in slice {
            let raw = arg.trim();
            // The build tree is the only context analyzed. Ignore installation
            // paths and any nested generator expression requiring evaluation.
            let trimmed = raw
                .strip_prefix("$<BUILD_INTERFACE:")
                .and_then(|arg| arg.strip_suffix('>'))
                .unwrap_or(raw);
            if matches!(
                trimmed,
                "SYSTEM" | "BEFORE" | "AFTER" | "PUBLIC" | "PRIVATE" | "INTERFACE"
            ) || trimmed.is_empty()
                || trimmed.contains("$<")
            {
                continue;
            }
            let Some((expanded, was_var)) = expand_cmake_dir_vars(trimmed, cmake_dir, pkg_root)
            else {
                continue;
            };
            let base = if was_var { "" } else { cmake_dir };
            if let Some(norm) = normalize_rel_path(base, &expanded)
                && within_root(&norm, pkg_root)
            {
                out.push(norm);
            }
        }
    }
    dedup_preserve_order(&mut out);
    out
}

fn expand_cmake_dir_vars(arg: &str, cmake_dir: &str, pkg_root: &str) -> Option<(String, bool)> {
    let mut s = arg.to_owned();
    let mut was_var = false;
    for (var, val) in [
        ("${CMAKE_CURRENT_SOURCE_DIR}", cmake_dir),
        ("${CMAKE_CURRENT_LIST_DIR}", cmake_dir),
        ("${CMAKE_SOURCE_DIR}", pkg_root),
        ("${PROJECT_SOURCE_DIR}", pkg_root),
    ] {
        if s.starts_with(var) {
            was_var = true;
            let rest = &s[var.len()..];
            let rest = if rest.is_empty() {
                ""
            } else {
                rest.strip_prefix('/')?
            };
            s = if val.is_empty() {
                rest.to_owned()
            } else if rest.is_empty() {
                val.to_owned()
            } else {
                format!("{val}/{rest}")
            };
            break;
        }
    }
    if s.contains('$') {
        return None;
    }
    Some((s, was_var))
}

fn parse_cmake_commands(text: &str) -> Vec<(String, Vec<String>)> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let bytes = text.as_bytes();
    let mut i = 0;
    let mut out = Vec::new();
    while i < bytes.len() {
        i = skip_cmake_ws_and_comments(bytes, i);
        if i >= bytes.len() {
            break;
        }
        let name_start = i;
        while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
            i += 1;
        }
        if i == name_start {
            i += 1;
            continue;
        }
        let name = &text[name_start..i];
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] != b'(' {
            continue;
        }
        i += 1;
        let mut args = Vec::new();
        let mut depth = 1usize;
        while i < bytes.len() && depth > 0 {
            i = skip_cmake_ws_and_comments(bytes, i);
            if i >= bytes.len() {
                break;
            }
            if bytes[i] == b')' {
                depth -= 1;
                i += 1;
                if depth == 0 {
                    break;
                }
                continue;
            }
            if bytes[i] == b'(' {
                depth += 1;
                i += 1;
                continue;
            }
            if bytes[i] == b'"' {
                i += 1;
                let mut val = String::new();
                while i < bytes.len() && bytes[i] != b'"' {
                    if bytes[i] == b'\\' && i + 1 < bytes.len() {
                        i += 1;
                    }
                    val.push(bytes[i] as char);
                    i += 1;
                }
                if i < bytes.len() {
                    i += 1;
                }
                if depth == 1 && !val.is_empty() {
                    args.push(val);
                }
            } else {
                let start = i;
                while i < bytes.len()
                    && !bytes[i].is_ascii_whitespace()
                    && !matches!(bytes[i], b')' | b'(' | b';' | b'#')
                {
                    i += 1;
                }
                if i > start && depth == 1 {
                    args.push(text[start..i].to_owned());
                } else if i < bytes.len() && bytes[i] == b';' {
                    i += 1;
                }
            }
        }
        out.push((name.to_owned(), args));
    }
    out
}

fn skip_cmake_ws_and_comments(bytes: &[u8], mut i: usize) -> usize {
    while i < bytes.len() {
        if bytes[i].is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if bytes[i] == b'#' {
            if i + 2 < bytes.len() && bytes[i + 1] == b'[' && bytes[i + 2] == b'[' {
                i += 3;
                while i + 1 < bytes.len() && !(bytes[i] == b']' && bytes[i + 1] == b']') {
                    i += 1;
                }
                i = (i + 2).min(bytes.len());
            } else {
                while i < bytes.len() && bytes[i] != b'\n' {
                    i += 1;
                }
            }
            continue;
        }
        break;
    }
    i
}

pub(super) fn extract_makefile_include_dirs(
    text: &str,
    make_dir: &str,
    pkg_root: &str,
) -> Vec<String> {
    let mut logical_lines = Vec::new();
    let mut current = String::new();
    for line in text.lines() {
        let trimmed = line.strip_suffix('\r').unwrap_or(line);
        if let Some(before) = trimmed.strip_suffix('\\') {
            current.push_str(before);
            current.push(' ');
        } else {
            current.push_str(trimmed);
            logical_lines.push(std::mem::take(&mut current));
        }
    }
    if !current.is_empty() {
        logical_lines.push(current);
    }

    let mut out = Vec::new();
    for line in logical_lines {
        let stripped = strip_shell_comment(&line);
        let tokens = split_command_line(stripped);
        let mut iter = tokens.into_iter();
        while let Some(tok) = iter.next() {
            let Some(dir) = next_include_flag(&tok, &mut iter) else {
                continue;
            };
            if dir.is_empty() || dir.contains('$') || dir.contains('`') || dir.contains('*') {
                continue;
            }
            if let Some(norm) = normalize_rel_path(make_dir, &dir)
                && within_root(&norm, pkg_root)
            {
                out.push(norm);
            }
        }
    }
    dedup_preserve_order(&mut out);
    out
}

fn strip_shell_comment(line: &str) -> &str {
    let bytes = line.as_bytes();
    let mut quote = 0u8;
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if quote != 0 {
            if b == b'\\' && quote == b'"' && i + 1 < bytes.len() {
                i += 2;
                continue;
            }
            if b == quote {
                quote = 0;
            }
        } else if b == b'\'' || b == b'"' {
            quote = b;
        } else if b == b'#' {
            return &line[..i];
        }
        i += 1;
    }
    line
}

pub(super) fn split_command_line(command: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut chars = command.chars().peekable();
    let mut in_token = false;
    let mut quote = '\0';
    while let Some(ch) = chars.next() {
        match quote {
            '\'' => {
                if ch == '\'' {
                    quote = '\0';
                } else {
                    cur.push(ch);
                }
            }
            '"' => {
                if ch == '\\' {
                    if let Some(next) = chars.next() {
                        cur.push(next);
                    }
                } else if ch == '"' {
                    quote = '\0';
                } else {
                    cur.push(ch);
                }
            }
            _ => match ch {
                '\'' | '"' => {
                    quote = ch;
                    in_token = true;
                }
                '\\' => {
                    in_token = true;
                    if let Some(next) = chars.next() {
                        cur.push(next);
                    }
                }
                c if c.is_ascii_whitespace() => {
                    if in_token {
                        out.push(std::mem::take(&mut cur));
                        in_token = false;
                    }
                }
                c => {
                    in_token = true;
                    cur.push(c);
                }
            },
        }
    }
    if in_token {
        out.push(cur);
    }
    out
}

fn next_include_flag(tok: &str, iter: &mut impl Iterator<Item = String>) -> Option<String> {
    if tok == "-I" || tok == "-iquote" {
        iter.next()
    } else if let Some(rest) = tok.strip_prefix("-I") {
        (rest != "-").then(|| rest.to_owned())
    } else {
        tok.strip_prefix("-iquote").map(str::to_owned)
    }
}

type CompileIncludes = BTreeMap<String, Vec<String>>;

fn parse_compile_commands(
    cc_source: &Source,
    pkg_root: &str,
    all_sources: &BTreeSet<&str>,
) -> Result<CompileIncludes, String> {
    let text = cc_source
        .text
        .strip_prefix('\u{feff}')
        .unwrap_or(&cc_source.text);
    let value: Value =
        serde_json::from_str(text).map_err(|e| format!("invalid compile_commands.json: {e}"))?;
    let Some(entries) = value.as_array() else {
        return Err("invalid compile_commands.json: expected JSON array".to_owned());
    };

    let mut file_incs: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for entry in entries {
        let Some(obj) = entry.as_object() else {
            continue;
        };
        let directory = obj.get("directory").and_then(Value::as_str);
        let Some(raw_file) = obj.get("file").and_then(Value::as_str) else {
            continue;
        };
        let Some((file_abs, norm_file)) = normalize_any_path(directory, raw_file) else {
            continue;
        };
        let args: Vec<String> = if let Some(arr) = obj.get("arguments").and_then(Value::as_array) {
            arr.iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        } else if let Some(cmd) = obj.get("command").and_then(Value::as_str) {
            split_command_line(cmd)
        } else {
            continue;
        };

        // Match the compilation entry back to a workspace-relative source path to infer checkout root.
        let Some((rel_file, prefix)) = match_compile_file(&norm_file, file_abs, all_sources) else {
            continue;
        };
        if !within_root(&rel_file, pkg_root) {
            continue;
        }
        let root_prefix = prefix.as_deref();

        let mut extracted = Vec::new();
        let mut iter = args.into_iter();
        while let Some(tok) = iter.next() {
            let Some(raw_dir) = next_include_flag(&tok, &mut iter) else {
                continue;
            };
            let Some((dir_abs, norm_dir)) = normalize_any_path(directory, &raw_dir) else {
                continue;
            };
            let rel_dir = if dir_abs {
                root_prefix.and_then(|prefix| strip_abs_prefix(&norm_dir, prefix))
            } else {
                Some(norm_dir.as_str())
            };
            if let Some(rel) = rel_dir
                && within_root(rel, pkg_root)
            {
                extracted.push(rel.to_owned());
            }
        }
        file_incs.entry(rel_file).or_default().extend(extracted);
    }
    Ok(file_incs)
}

fn match_compile_file(
    norm_file: &str,
    file_abs: bool,
    all_sources: &BTreeSet<&str>,
) -> Option<(String, Option<String>)> {
    if !file_abs {
        return all_sources
            .contains(norm_file)
            .then(|| (norm_file.to_owned(), None));
    }
    all_sources
        .iter()
        .filter_map(|&rel| {
            let prefix = strip_abs_suffix(norm_file, rel)?;
            Some((rel.len(), rel, prefix))
        })
        .max_by_key(|(len, _, _)| *len)
        .map(|(_, rel, prefix)| (rel.to_owned(), Some(prefix)))
}

fn strip_abs_suffix(abs_path: &str, rel_path: &str) -> Option<String> {
    let before = abs_path.strip_suffix(rel_path)?;
    if before.ends_with('/') {
        let trimmed = before.trim_end_matches('/');
        Some(if trimmed.is_empty() {
            "/".to_owned()
        } else {
            trimmed.to_owned()
        })
    } else {
        None
    }
}

fn strip_abs_prefix<'a>(abs_path: &'a str, prefix: &str) -> Option<&'a str> {
    if prefix == "/" {
        return abs_path.strip_prefix('/');
    }
    if abs_path == prefix {
        return Some("");
    }
    abs_path
        .strip_prefix(prefix)
        .and_then(|rest| rest.strip_prefix('/'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cmake_ignores_comments_strings_and_function_bodies() {
        let text = "\u{feff}# project(commented)\n\
            #[[ project(bracket) ]]\n\
            function(make_sub)\n  project(inside_fn)\nendfunction()\n\
            set(X \"project(in_string)\")\n";
        assert!(!cmake_declares_project(text));
        assert!(cmake_declares_project(
            "\u{feff}PROJECT (real LANGUAGES CXX)\n"
        ));
    }

    #[test]
    fn cmake_and_makefile_extract_only_local_literal_include_dirs() {
        let cmake = r#"
            include_directories(${CMAKE_CURRENT_SOURCE_DIR}/inc ../shared /usr/include ${UNKNOWN}/h)
            target_include_directories(app PUBLIC SYSTEM "$<BUILD_INTERFACE:${CMAKE_SOURCE_DIR}/public>" "$<INSTALL_INTERFACE:bad>" include)
        "#;
        assert_eq!(
            extract_cmake_include_dirs(cmake, "sub", ""),
            vec!["sub/inc", "shared", "public", "sub/include"]
        );
        let makefile = "CFLAGS = -Iinc -I ./api \\\n  -I/opt/ext -I$(GEN) -I ../escape -iquote \"sub dir\" # -Iignored\n";
        assert_eq!(
            extract_makefile_include_dirs(makefile, "core", "core"),
            vec!["core/inc", "core/api", "core/sub dir"]
        );
    }

    #[test]
    fn normalize_and_resolve_includes_block_escape_and_restrict_angle_to_include_dirs() {
        assert_eq!(normalize_rel_path("a", "../b/h.h"), Some("b/h.h".into()));
        assert_eq!(normalize_rel_path("a", "../../b/h.h"), None);
        assert_eq!(normalize_rel_path("a", "/abs/h.h"), None);

        let files: BTreeSet<&str> = ["api/x.h", "inc/y.h", "other/z.h"].into_iter().collect();
        let quoted = IncludeRef {
            path: "../api/x.h".into(),
            quoted: true,
            in_extern_c: false,
            resolved: None,
        };
        assert_eq!(
            resolve_include_path("core/a.c", &quoted, &[], &[], "", |p| files.contains(p)),
            Some("api/x.h".into())
        );
        let angle_unlisted = IncludeRef {
            path: "z.h".into(),
            quoted: false,
            in_extern_c: false,
            resolved: None,
        };
        assert_eq!(
            resolve_include_path("core/a.c", &angle_unlisted, &[], &["inc".into()], "", |p| {
                files.contains(p)
            }),
            None
        );
        let angle_listed = IncludeRef {
            path: "y.h".into(),
            quoted: false,
            in_extern_c: false,
            resolved: None,
        };
        assert_eq!(
            resolve_include_path("core/a.c", &angle_listed, &[], &["inc".into()], "", |p| {
                files.contains(p)
            }),
            Some("inc/y.h".into())
        );
    }

    #[test]
    fn compile_commands_maps_absolute_checkout_paths_to_relative_include_dirs() {
        let cc = Source {
            path: "compile_commands.json".into(),
            text: r#"[
              {
                "directory": "/checkout/build",
                "file": "/checkout/src/main.cpp",
                "arguments": ["clang++", "-I../include", "-I/checkout/third_party/local", "-I/usr/include", "-c", "/checkout/src/main.cpp"]
              }
            ]"#.into(),
        };
        let sources: BTreeSet<&str> = ["src/main.cpp"].into_iter().collect();
        let per_file = parse_compile_commands(&cc, "", &sources).unwrap();
        assert_eq!(
            per_file["src/main.cpp"],
            vec!["include", "third_party/local"]
        );
        assert_eq!(per_file.len(), 1);
    }

    #[test]
    fn plain_header_cplusplus_extern_c_include_preserves_in_extern_c_flag() {
        let files = vec![
            Source {
                path: "outer.h".into(),
                text: "#ifdef __cplusplus\nextern \"C\" {\n#endif\n#include \"inner.h\"\n#ifdef __cplusplus\n}\n#endif\n".into(),
            },
            Source {
                path: "inner.h".into(),
                text: "int inner_fn(void);\n".into(),
            },
            Source {
                path: "a.c".into(),
                text: "#include \"outer.h\"\nint inner_fn(void) { return 1; }\n".into(),
            },
            Source {
                path: "b.cpp".into(),
                text: "#include \"outer.h\"\nint caller() { return inner_fn(); }\n".into(),
            },
        ];
        let mut warnings = Vec::new();
        let plan = discover(&files, true, true, &mut warnings).unwrap();
        let outer = plan
            .files
            .iter()
            .find(|f| f.source.path == "outer.h")
            .unwrap();
        assert!(outer.seen_by_cpp);
        let inc = outer.includes.iter().find(|i| i.path == "inner.h").unwrap();
        assert!(inc.in_extern_c);
    }

    #[test]
    fn compile_commands_isolates_per_tu_includes_and_intersects_shared_headers() {
        let files = vec![
            Source {
                path: "compile_commands.json".into(),
                text: r#"[
                  {"directory":"/repo/build","file":"/repo/a/a.c","arguments":["cc","-I../inc_a","-c","/repo/a/a.c"]},
                  {"directory":"/repo/build","file":"/repo/b/b.c","arguments":["cc","-I../inc_b","-c","/repo/b/b.c"]},
                  {"directory":"/repo/build","file":"/repo/tests/test_a.c","arguments":["cc","-I../test_inc","-c","/repo/tests/test_a.c"]},
                  {"directory":"/repo/build","file":"/repo/gen/missing.c","arguments":["cc","-I../test_inc","-c","/repo/gen/missing.c"]},
                  {"directory":"/repo/build","file":"/repo/c/c.c","arguments":["cc","-I../inc_c","-c","/repo/c/c.c"]},
                  {"directory":"/repo/build","file":"/repo/d/d.c","arguments":["cc","-I../inc_d","-I../common","-c","/repo/d/d.c"]},
                  {"directory":"/repo/build","file":"/repo/e/e.c","arguments":["cc","-I../inc_e","-I../common","-c","/repo/e/e.c"]}
                ]"#
                .into(),
            },
            Source { path: "inc_a/ha.h".into(), text: "int fa(void);\n".into() },
            Source { path: "inc_b/hb.h".into(), text: "int fb(void);\n".into() },
            Source { path: "test_inc/mock.h".into(), text: "int mock_fn(void);\n".into() },
            Source { path: "inc_c/c_top.h".into(), text: "#include <c_sub.h>\n".into() },
            Source { path: "inc_c/c_sub.h".into(), text: "int c_sub(void);\n".into() },
            Source { path: "common/common_sub.h".into(), text: "int common_sub(void);\n".into() },
            Source { path: "inc_d/d_only.h".into(), text: "int d_only(void);\n".into() },
            Source {
                path: "shared/shared.h".into(),
                text: "#include <common_sub.h>\n#include <d_only.h>\n".into(),
            },
            Source {
                path: "a/a.c".into(),
                text: "#include <hb.h>\n#include <mock.h>\nint fa(void) { return 0; }\n".into(),
            },
            Source {
                path: "b/b.c".into(),
                text: "#include <ha.h>\nint fb(void) { return 0; }\n".into(),
            },
            Source {
                path: "tests/test_a.c".into(),
                text: "#include <mock.h>\n".into(),
            },
            Source {
                path: "c/c.c".into(),
                text: "#include <c_top.h>\nint c_fn(void) { return c_sub(); }\n".into(),
            },
            Source {
                path: "d/d.c".into(),
                text: "#include \"../shared/shared.h\"\n".into(),
            },
            Source {
                path: "e/e.c".into(),
                text: "#include \"../shared/shared.h\"\n".into(),
            },
        ];
        let mut warnings = Vec::new();
        let plan = discover(&files, true, false, &mut warnings).unwrap();
        let file = |p: &str| plan.files.iter().find(|f| f.source.path == p).unwrap();
        assert!(file("a/a.c").includes.iter().all(|i| i.resolved.is_none()));
        assert!(file("b/b.c").includes.iter().all(|i| i.resolved.is_none()));
        let c_top = file("inc_c/c_top.h");
        assert!(
            c_top
                .includes
                .iter()
                .any(|i| i.path == "c_sub.h" && i.resolved.is_some())
        );
        let shared = file("shared/shared.h");
        assert!(
            shared
                .includes
                .iter()
                .any(|i| i.path == "common_sub.h" && i.resolved.is_some())
        );
        assert!(
            shared
                .includes
                .iter()
                .any(|i| i.path == "d_only.h" && i.resolved.is_none())
        );
    }
}
