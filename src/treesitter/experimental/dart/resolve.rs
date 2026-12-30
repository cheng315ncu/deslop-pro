use std::collections::{HashMap, HashSet};

use super::Symbol;
use super::extract::{Combinator, Decl, Directive, FileExtraction, PartOf};
use super::pubspec::{PackageIndex, UriTarget};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Binding<T = Symbol> {
    Unique(T),
    Ambiguous,
}

impl<T: Copy + Eq> Binding<T> {
    fn merge(&mut self, sym: T) {
        match *self {
            Binding::Unique(existing) if existing == sym => {}
            Binding::Unique(_) => *self = Binding::Ambiguous,
            Binding::Ambiguous => {}
        }
    }

    pub(super) fn unique(self) -> Option<T> {
        match self {
            Binding::Unique(sym) => Some(sym),
            Binding::Ambiguous => None,
        }
    }
}

#[derive(Debug, Clone)]
pub(super) struct LibraryGroup {
    /// Physical file indices (into the analyzed Dart files slice). First is the owner library file.
    pub files: Vec<usize>,
    /// Owner file index into analyzed Dart files slice.
    pub owner: usize,
    /// Stable module path shared by the library and all its attached parts.
    pub modules: Vec<String>,
    /// Whether this library is test code.
    pub is_test: bool,
}

pub(super) struct GroupedFiles {
    pub libraries: Vec<LibraryGroup>,
    pub file_to_lib: Vec<usize>,
    pub warnings: Vec<(String, String)>,
}

/// Groups physical `.dart` files into Dart libraries using `part` / `part of` directives.
pub(super) fn group_libraries(
    paths: &[&str],
    extractions: &[FileExtraction],
    packages: &PackageIndex,
) -> GroupedFiles {
    let mut warnings = Vec::new();
    let path_to_idx: HashMap<&str, usize> = paths
        .iter()
        .enumerate()
        .map(|(idx, &path)| (path, idx))
        .collect();

    let mut named_libs: HashMap<&str, Vec<usize>> = HashMap::new();
    for (idx, ext) in extractions.iter().enumerate() {
        if ext.part_of.is_some() || ext.is_augment_library {
            continue;
        }
        if let Some(name) = ext.library_name.as_deref() {
            named_libs.entry(name).or_default().push(idx);
        }
    }

    // Track which library files claim each part file via `part '...'`.
    let mut claimed_by: HashMap<usize, Vec<usize>> = HashMap::new();
    for (owner_idx, ext) in extractions.iter().enumerate() {
        if ext.part_of.is_some() {
            if !ext.parts.is_empty() {
                warnings.push((
                    paths[owner_idx].to_owned(),
                    "part file declares nested `part` directive".to_owned(),
                ));
            }
            continue;
        }
        for (uri, line) in &ext.parts {
            match packages.resolve_uri(paths[owner_idx], uri) {
                UriTarget::Internal(target_path) => {
                    if let Some(&part_idx) = path_to_idx.get(target_path.as_str()) {
                        if part_idx == owner_idx {
                            warnings.push((
                                paths[owner_idx].to_owned(),
                                format!("line {line}: library lists itself as a part"),
                            ));
                        } else {
                            claimed_by.entry(part_idx).or_default().push(owner_idx);
                        }
                    } else {
                        warnings.push((
                            paths[owner_idx].to_owned(),
                            format!("line {line}: missing part `{uri}`"),
                        ));
                    }
                }
                UriTarget::ExcludedGenerated(_) => {
                    // Generated `.g.dart` / `.freezed.dart` parts are intentionally excluded inputs.
                }
                UriTarget::OutsideWorkspace => {
                    warnings.push((
                        paths[owner_idx].to_owned(),
                        format!("line {line}: part `{uri}` resolves outside workspace"),
                    ));
                }
                UriTarget::External | UriTarget::AmbiguousPackage | UriTarget::Invalid => {
                    warnings.push((
                        paths[owner_idx].to_owned(),
                        format!("line {line}: invalid or unresolved part `{uri}`"),
                    ));
                }
            }
        }
    }

    let mut attached_owner: Vec<Option<usize>> = vec![None; paths.len()];
    for (part_idx, ext) in extractions.iter().enumerate() {
        let Some(part_of) = &ext.part_of else {
            continue;
        };
        let declared_owner = match part_of {
            PartOf::Uri { uri, line } => match packages.resolve_uri(paths[part_idx], uri) {
                UriTarget::Internal(owner_path) => match path_to_idx.get(owner_path.as_str()) {
                    Some(&idx) if extractions[idx].part_of.is_none() => Some(idx),
                    Some(_) => {
                        warnings.push((
                            paths[part_idx].to_owned(),
                            format!("line {line}: part-of target `{uri}` is itself a part file"),
                        ));
                        None
                    }
                    None => {
                        warnings.push((
                            paths[part_idx].to_owned(),
                            format!("line {line}: missing part-of library `{uri}`"),
                        ));
                        None
                    }
                },
                UriTarget::OutsideWorkspace => {
                    warnings.push((
                        paths[part_idx].to_owned(),
                        format!("line {line}: part-of `{uri}` resolves outside workspace"),
                    ));
                    None
                }
                _ => {
                    warnings.push((
                        paths[part_idx].to_owned(),
                        format!("line {line}: unresolved part-of `{uri}`"),
                    ));
                    None
                }
            },
            PartOf::Name { name, line } => match named_libs.get(name.as_str()).map(Vec::as_slice) {
                Some([owner]) => Some(*owner),
                Some([]) | None => {
                    warnings.push((
                        paths[part_idx].to_owned(),
                        format!("line {line}: missing named library `{name}` for part-of"),
                    ));
                    None
                }
                Some(_) => {
                    warnings.push((
                        paths[part_idx].to_owned(),
                        format!("line {line}: ambiguous named library `{name}` for part-of"),
                    ));
                    None
                }
            },
        };

        let claimers = claimed_by.get(&part_idx).map(Vec::as_slice).unwrap_or(&[]);
        if claimers.len() > 1 {
            warnings.push((
                paths[part_idx].to_owned(),
                "part file is claimed by multiple libraries".to_owned(),
            ));
            continue;
        }
        if let Some(owner_idx) = declared_owner {
            if claimers == [owner_idx] {
                attached_owner[part_idx] = Some(owner_idx);
            } else {
                warnings.push((
                    paths[part_idx].to_owned(),
                    "part-of library does not list this file in a matching `part` directive"
                        .to_owned(),
                ));
            }
        }
    }

    // Warn if a library claims a file that lacks a matching `part of` directive.
    for (&part_idx, claimers) in &claimed_by {
        if claimers.len() == 1
            && attached_owner[part_idx].is_none()
            && extractions[part_idx].part_of.is_none()
        {
            warnings.push((
                paths[claimers[0]].to_owned(),
                format!(
                    "part `{}` does not contain a matching `part of` directive",
                    paths[part_idx]
                ),
            ));
        }
    }

    let mut libraries = Vec::new();
    let mut owner_to_lib: HashMap<usize, usize> = HashMap::new();
    let mut file_to_lib = vec![0usize; paths.len()];

    for idx in 0..paths.len() {
        if attached_owner[idx].is_some() {
            continue;
        }
        let lib_idx = libraries.len();
        owner_to_lib.insert(idx, lib_idx);
        file_to_lib[idx] = lib_idx;
        libraries.push(LibraryGroup {
            files: vec![idx],
            owner: idx,
            modules: packages.module_path(paths[idx]),
            is_test: packages.is_test_path(paths[idx]),
        });
    }

    for (part_idx, owner) in attached_owner.into_iter().enumerate() {
        if let Some(owner_idx) = owner
            && let Some(&lib_idx) = owner_to_lib.get(&owner_idx)
        {
            libraries[lib_idx].files.push(part_idx);
            file_to_lib[part_idx] = lib_idx;
        }
    }

    GroupedFiles {
        libraries,
        file_to_lib,
        warnings,
    }
}

#[derive(Debug, Default)]
pub(super) struct DeclaredSymbols {
    /// Indexed by `file_idx`, aligned with `extractions[file_idx].decls`.
    pub top_symbols: Vec<Vec<Symbol>>,
    /// Maps owning type `Symbol` -> member name -> `Binding` (handles getters/setters & duplicates).
    pub type_members: HashMap<Symbol, HashMap<String, MemberBinding>>,
    /// Maps owning type `Symbol` -> set of member names (for shadowing inside type bodies).
    pub type_member_names: HashMap<Symbol, HashSet<String>>,
    /// Maps type `Symbol` -> whether it is a `Type` declaration.
    pub type_symbols: HashSet<Symbol>,
    /// Maps type `Symbol` -> resolved direct supertypes / mixin / interface / `on`-target symbols.
    pub type_supertypes: HashMap<Symbol, Vec<Symbol>>,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct MemberBinding {
    pub symbol: Symbol,
    pub is_accessor: bool,
    pub is_static: bool,
    pub is_constructor: bool,
    pub is_ambiguous: bool,
}

/// Finite-height set filter representing names potentially introduced by an
/// unresolvable conditional `import` or `export`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum NameFilter {
    /// Matches every public name not present in `hidden`.
    AllExcept(HashSet<String>),
    /// Matches only names present in `shown`.
    Only(HashSet<String>),
}

impl NameFilter {
    fn from_combinators(combinators: &[Combinator]) -> Self {
        Self::AllExcept(HashSet::new()).and_combinators(combinators)
    }

    fn and_combinators(&self, combinators: &[Combinator]) -> Self {
        let mut out = self.clone();
        for comb in combinators {
            match (&mut out, comb) {
                (Self::AllExcept(hidden), Combinator::Show(shown)) => {
                    let next: HashSet<String> = shown
                        .iter()
                        .filter(|name| !hidden.contains(*name))
                        .cloned()
                        .collect();
                    out = Self::Only(next);
                }
                (Self::AllExcept(hidden), Combinator::Hide(more)) => {
                    hidden.extend(more.iter().cloned());
                }
                (Self::Only(shown), Combinator::Show(filter)) => {
                    shown.retain(|name| filter.contains(name));
                }
                (Self::Only(shown), Combinator::Hide(more)) => {
                    shown.retain(|name| !more.contains(name));
                }
            }
        }
        out
    }

    fn hide_names<'a>(mut self, names: impl IntoIterator<Item = &'a String>) -> Self {
        match &mut self {
            Self::AllExcept(hidden) => hidden.extend(names.into_iter().cloned()),
            Self::Only(shown) => {
                for name in names {
                    shown.remove(name);
                }
            }
        }
        self
    }

    fn is_empty(&self) -> bool {
        matches!(self, Self::Only(shown) if shown.is_empty())
    }

    fn matches(&self, name: &str) -> bool {
        match self {
            Self::AllExcept(hidden) => !hidden.contains(name),
            Self::Only(shown) => shown.contains(name),
        }
    }

    fn union_with(&mut self, other: Self) -> bool {
        match (self, other) {
            (Self::AllExcept(h1), Self::AllExcept(h2)) => {
                let before = h1.len();
                h1.retain(|name| h2.contains(name));
                h1.len() != before
            }
            (Self::AllExcept(hidden), Self::Only(shown)) => {
                let before = hidden.len();
                for name in shown {
                    hidden.remove(&name);
                }
                hidden.len() != before
            }
            (slot @ Self::Only(_), Self::AllExcept(mut hidden)) => {
                if let Self::Only(shown) = slot {
                    for name in shown.iter() {
                        hidden.remove(name);
                    }
                }
                *slot = Self::AllExcept(hidden);
                true
            }
            (Self::Only(s1), Self::Only(s2)) => {
                let before = s1.len();
                s1.extend(s2);
                s1.len() != before
            }
        }
    }
}

fn union_opt_filter(slot: &mut Option<NameFilter>, incoming: NameFilter) -> bool {
    if incoming.is_empty() {
        return false;
    }
    match slot {
        None => {
            *slot = Some(incoming);
            true
        }
        Some(existing) => existing.union_with(incoming),
    }
}

#[derive(Debug, Default)]
pub(super) struct LibraryEnv {
    /// All top-level declarations in this library (public AND private).
    pub local_decls: HashMap<String, Binding>,
    /// All type symbols declared inside this library (owner + parts).
    pub local_types: HashSet<Symbol>,
    /// Public export surface (own public declarations + re-exported symbols).
    pub exports: HashMap<String, Binding>,
    /// Unprefixed imported symbols (already filtered by combinators, public only).
    pub imports: HashMap<String, Binding>,
    /// Names tainted by unprefixed conditional imports/re-exports with unknown branches.
    pub import_taint: Option<NameFilter>,
    /// Prefixed imported namespaces keyed by alias.
    pub prefixes: HashMap<String, PrefixEnv>,
}

impl LibraryEnv {
    pub(super) fn is_import_tainted(&self, name: &str) -> bool {
        self.import_taint.as_ref().is_some_and(|f| f.matches(name))
    }
}

#[derive(Debug, Default)]
pub(super) struct PrefixEnv {
    pub conditional: bool,
    pub symbols: HashMap<String, Binding>,
    pub taint: Option<NameFilter>,
}

impl PrefixEnv {
    pub(super) fn is_tainted(&self, name: &str) -> bool {
        self.taint.as_ref().is_some_and(|f| f.matches(name))
    }
}

#[derive(Debug, Default)]
struct LocalDeclEntry {
    binding: Option<Binding>,
    is_accessor: bool,
}

pub(super) fn build_library_envs(
    paths: &[&str],
    extractions: &[FileExtraction],
    grouped: &GroupedFiles,
    packages: &PackageIndex,
    declared: &DeclaredSymbols,
) -> (Vec<LibraryEnv>, Vec<(String, String)>) {
    let mut warnings = Vec::new();
    let path_to_lib: HashMap<&str, usize> = paths
        .iter()
        .enumerate()
        .map(|(idx, &path)| (path, grouped.file_to_lib[idx]))
        .collect();

    let mut envs: Vec<LibraryEnv> = (0..grouped.libraries.len())
        .map(|_| LibraryEnv::default())
        .collect();

    let lib_has_parse_error: Vec<bool> = grouped
        .libraries
        .iter()
        .map(|group| {
            group
                .files
                .iter()
                .any(|&f| extractions[f].parse_error_line.is_some())
        })
        .collect();

    // Seed each library's own top-level declarations (and public exports).
    for (lib_idx, group) in grouped.libraries.iter().enumerate() {
        let mut local_entries: HashMap<String, LocalDeclEntry> = HashMap::new();
        for &file_idx in &group.files {
            for (decl_idx, decl) in extractions[file_idx].decls.iter().enumerate() {
                let sym = declared.top_symbols[file_idx][decl_idx];
                if declared.type_symbols.contains(&sym) {
                    envs[lib_idx].local_types.insert(sym);
                }
                record_local_decl(&mut local_entries, decl, sym);
            }
        }
        for (name, entry) in local_entries {
            if let Some(binding) = entry.binding {
                envs[lib_idx].local_decls.insert(name.clone(), binding);
                if !is_private(&name) {
                    envs[lib_idx].exports.insert(name, binding);
                }
            }
        }
    }

    // Resolve export edges once (cycle-safe fixed-point propagates surfaces and taints below).
    let mut export_edges: Vec<Vec<(usize, Vec<Combinator>)>> =
        vec![Vec::new(); grouped.libraries.len()];
    let mut conditional_export_edges: Vec<Vec<(usize, Vec<Combinator>)>> =
        vec![Vec::new(); grouped.libraries.len()];
    let mut export_taints: Vec<Option<NameFilter>> = vec![None; grouped.libraries.len()];
    for (lib_idx, group) in grouped.libraries.iter().enumerate() {
        let owner_path = paths[group.owner];
        for dir in &extractions[group.owner].exports {
            if dir.conditional {
                match resolve_conditional_targets(
                    owner_path,
                    dir,
                    &path_to_lib,
                    &lib_has_parse_error,
                    packages,
                ) {
                    Some(targets) => {
                        for target_lib in targets {
                            if target_lib != lib_idx {
                                conditional_export_edges[lib_idx]
                                    .push((target_lib, dir.combinators.clone()));
                            }
                        }
                    }
                    None => {
                        let filter = NameFilter::from_combinators(&dir.combinators)
                            .hide_names(envs[lib_idx].local_decls.keys());
                        union_opt_filter(&mut export_taints[lib_idx], filter);
                    }
                }
                continue;
            }
            match packages.resolve_uri(owner_path, &dir.uri) {
                UriTarget::Internal(target_path) => {
                    if let Some(&target_lib) = path_to_lib.get(target_path.as_str())
                        && target_lib != lib_idx
                    {
                        export_edges[lib_idx].push((target_lib, dir.combinators.clone()));
                    }
                }
                UriTarget::OutsideWorkspace => {
                    warnings.push((
                        owner_path.to_owned(),
                        format!(
                            "line {}: export `{}` resolves outside workspace",
                            dir.line, dir.uri
                        ),
                    ));
                }
                UriTarget::ExcludedGenerated(_)
                | UriTarget::External
                | UriTarget::AmbiguousPackage
                | UriTarget::Invalid => {}
            }
        }
    }

    // Fixed-point propagation of conditional export taints from unknown/external branches.
    loop {
        let mut changed = false;
        for lib_idx in 0..grouped.libraries.len() {
            let edges = export_edges[lib_idx]
                .iter()
                .chain(conditional_export_edges[lib_idx].iter());
            for (target_lib, combinators) in edges {
                if let Some(target_taint) = &export_taints[*target_lib] {
                    let propagated = target_taint
                        .and_combinators(combinators)
                        .hide_names(envs[lib_idx].local_decls.keys());
                    changed |= union_opt_filter(&mut export_taints[lib_idx], propagated);
                }
            }
        }
        if !changed {
            break;
        }
    }

    // Fixed-point export propagation. Own declarations always override re-exports (Dart spec).
    // Ambiguity is monotone (`Unique` -> `Ambiguous`) over a finite key set, so this always terminates.
    let mut reexports: Vec<HashMap<String, Binding>> = (0..grouped.libraries.len())
        .map(|_| HashMap::new())
        .collect();
    loop {
        let mut changed = false;
        for lib_idx in 0..grouped.libraries.len() {
            let mut incoming: Vec<(String, Binding)> = Vec::new();
            for (target_lib, combinators) in &export_edges[lib_idx] {
                for (name, &binding) in &envs[*target_lib].exports {
                    if is_private(name) || !allows_all(combinators, name) {
                        continue;
                    }
                    incoming.push((name.clone(), binding));
                }
            }
            for (target_lib, combinators) in &conditional_export_edges[lib_idx] {
                for name in envs[*target_lib].exports.keys() {
                    if is_private(name) || !allows_all(combinators, name) {
                        continue;
                    }
                    incoming.push((name.clone(), Binding::Ambiguous));
                }
            }
            for (name, binding) in incoming {
                if envs[lib_idx].local_decls.contains_key(&name) {
                    continue;
                }
                changed |= merge_binding_entry(&mut reexports[lib_idx], name, binding);
            }
        }
        // Keep `exports` synchronized with `local_decls` overriding `reexports`.
        if changed {
            for lib_idx in 0..grouped.libraries.len() {
                for (name, &binding) in &reexports[lib_idx] {
                    if !envs[lib_idx].local_decls.contains_key(name) {
                        envs[lib_idx].exports.insert(name.clone(), binding);
                    }
                }
            }
        } else {
            break;
        }
    }

    // Ensure any re-exported symbol matched by a conditional export taint is marked ambiguous.
    for (lib_idx, taint) in export_taints.iter().enumerate() {
        let Some(filter) = taint else {
            continue;
        };
        let env = &mut envs[lib_idx];
        let local_decls = &env.local_decls;
        for (name, binding) in &mut env.exports {
            if !local_decls.contains_key(name) && filter.matches(name) {
                *binding = Binding::Ambiguous;
            }
        }
    }

    let import_ctx = ImportEnvCtx {
        path_to_lib: &path_to_lib,
        lib_has_parse_error: &lib_has_parse_error,
        export_taints: &export_taints,
        packages,
    };

    // Build import environments from finalized export surfaces.
    for (lib_idx, group) in grouped.libraries.iter().enumerate() {
        let owner_path = paths[group.owner];
        for dir in &extractions[group.owner].imports {
            apply_import_directive(
                lib_idx,
                owner_path,
                dir,
                &import_ctx,
                &mut envs,
                &mut warnings,
            );
        }
    }

    (envs, warnings)
}

fn record_local_decl(map: &mut HashMap<String, LocalDeclEntry>, decl: &Decl, sym: Symbol) {
    let entry = map.entry(decl.name.clone()).or_default();
    match entry.binding {
        None => {
            entry.binding = Some(Binding::Unique(sym));
            entry.is_accessor = decl.is_accessor;
        }
        Some(Binding::Unique(_)) if entry.is_accessor && decl.is_accessor => {
            // Getter + setter pair for the same property resolves to the first declared symbol.
        }
        Some(ref mut b) => {
            b.merge(sym);
            entry.is_accessor = false;
        }
    }
}

fn merge_binding_entry(
    map: &mut HashMap<String, Binding>,
    name: String,
    incoming: Binding,
) -> bool {
    match map.get_mut(&name) {
        None => {
            map.insert(name, incoming);
            true
        }
        Some(existing) => {
            let before = *existing;
            match incoming {
                Binding::Unique(sym) => existing.merge(sym),
                Binding::Ambiguous => *existing = Binding::Ambiguous,
            }
            *existing != before
        }
    }
}

struct ImportEnvCtx<'a> {
    path_to_lib: &'a HashMap<&'a str, usize>,
    lib_has_parse_error: &'a [bool],
    export_taints: &'a [Option<NameFilter>],
    packages: &'a PackageIndex,
}

fn resolve_conditional_targets(
    owner_path: &str,
    dir: &Directive,
    path_to_lib: &HashMap<&str, usize>,
    lib_has_parse_error: &[bool],
    packages: &PackageIndex,
) -> Option<Vec<usize>> {
    let mut targets = Vec::with_capacity(1 + dir.conditional_uris.len());
    for uri in std::iter::once(&dir.uri).chain(&dir.conditional_uris) {
        let UriTarget::Internal(target_path) = packages.resolve_uri(owner_path, uri) else {
            return None;
        };
        let &target_lib = path_to_lib.get(target_path.as_str())?;
        if lib_has_parse_error[target_lib] {
            return None;
        }
        targets.push(target_lib);
    }
    Some(targets)
}

fn apply_import_directive(
    lib_idx: usize,
    owner_path: &str,
    dir: &Directive,
    ctx: &ImportEnvCtx<'_>,
    envs: &mut [LibraryEnv],
    warnings: &mut Vec<(String, String)>,
) {
    if dir.conditional {
        if let Some(alias) = &dir.alias {
            envs[lib_idx]
                .prefixes
                .entry(alias.clone())
                .or_default()
                .conditional = true;
            return;
        }
        match resolve_conditional_targets(
            owner_path,
            dir,
            ctx.path_to_lib,
            ctx.lib_has_parse_error,
            ctx.packages,
        ) {
            Some(targets) => {
                for target_lib in targets {
                    let names: Vec<String> = envs[target_lib]
                        .exports
                        .keys()
                        .filter(|name| !is_private(name) && allows_all(&dir.combinators, name))
                        .cloned()
                        .collect();
                    for name in names {
                        merge_binding_entry(&mut envs[lib_idx].imports, name, Binding::Ambiguous);
                    }
                    if let Some(target_taint) = &ctx.export_taints[target_lib] {
                        let filter = target_taint.and_combinators(&dir.combinators);
                        union_opt_filter(&mut envs[lib_idx].import_taint, filter);
                    }
                }
            }
            None => {
                let filter = NameFilter::from_combinators(&dir.combinators);
                union_opt_filter(&mut envs[lib_idx].import_taint, filter);
            }
        }
        return;
    }

    let target_lib = match ctx.packages.resolve_uri(owner_path, &dir.uri) {
        UriTarget::Internal(target_path) => match ctx.path_to_lib.get(target_path.as_str()) {
            Some(&target) => target,
            None => return,
        },
        UriTarget::OutsideWorkspace => {
            warnings.push((
                owner_path.to_owned(),
                format!(
                    "line {}: import `{}` resolves outside workspace",
                    dir.line, dir.uri
                ),
            ));
            return;
        }
        UriTarget::ExcludedGenerated(_)
        | UriTarget::External
        | UriTarget::AmbiguousPackage
        | UriTarget::Invalid => return,
    };

    let exported: Vec<(String, Binding)> = envs[target_lib]
        .exports
        .iter()
        .filter(|(name, _)| !is_private(name) && allows_all(&dir.combinators, name))
        .map(|(name, &binding)| (name.clone(), binding))
        .collect();
    let incoming_taint = ctx.export_taints[target_lib]
        .as_ref()
        .map(|f| f.and_combinators(&dir.combinators));

    if let Some(alias) = &dir.alias {
        let prefix = envs[lib_idx].prefixes.entry(alias.clone()).or_default();
        if prefix.conditional {
            return;
        }
        for (name, binding) in exported {
            merge_binding_entry(&mut prefix.symbols, name, binding);
        }
        if let Some(filter) = incoming_taint {
            union_opt_filter(&mut prefix.taint, filter);
        }
    } else {
        for (name, binding) in exported {
            merge_binding_entry(&mut envs[lib_idx].imports, name, binding);
        }
        if let Some(filter) = incoming_taint {
            union_opt_filter(&mut envs[lib_idx].import_taint, filter);
        }
    }
}

pub(super) fn allows_all(combinators: &[Combinator], name: &str) -> bool {
    combinators.iter().all(|c| c.allows(name))
}

pub(super) fn is_private(name: &str) -> bool {
    name.starts_with('_')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn combinators_apply_in_order() {
        let show_ab = Combinator::Show(["A".to_owned(), "B".to_owned()].into_iter().collect());
        let hide_b = Combinator::Hide(["B".to_owned()].into_iter().collect());
        assert!(allows_all(&[show_ab.clone(), hide_b.clone()], "A"));
        assert!(!allows_all(&[show_ab.clone(), hide_b.clone()], "B"));
        assert!(!allows_all(&[show_ab, hide_b], "C"));
    }

    #[test]
    fn private_visibility_helper_matches_leading_underscore() {
        assert!(is_private("_hidden"));
        assert!(!is_private("public"));
    }

    #[test]
    fn binding_dedups_same_symbol_and_flags_conflict() {
        let mut binding = Binding::Unique(1u32);
        binding.merge(1u32);
        assert_eq!(binding, Binding::Unique(1u32));
        binding.merge(2u32);
        assert_eq!(binding, Binding::Ambiguous);
        assert_eq!(binding.unique(), None);
    }
}
