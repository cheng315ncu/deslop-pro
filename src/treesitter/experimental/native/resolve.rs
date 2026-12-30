//! Include-graph visibility, unique declaration-to-definition linking, linkage
//! enforcement, overload ambiguity filtering, and reference resolution.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use super::{
    ExtractedDecl, ExtractedFile, ExtractedRef, FileLang, Linkage, RefKind, WorkspacePlan,
};
use crate::model::{ItemKind, Lookups};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(super) struct GlobalDeclKey {
    pub(super) file_idx: usize,
    pub(super) decl_idx: usize,
}

#[derive(Debug)]
pub(super) struct EmittedDecl {
    pub(super) key: GlobalDeclKey,
    pub(super) file_idx: usize,
    pub(super) name: String,
    pub(super) line: u32,
    pub(super) kind: ItemKind,
}

#[derive(Debug)]
pub(super) struct EmittedSig {
    pub(super) file_idx: usize,
    pub(super) line: u32,
    pub(super) name: String,
    pub(super) arity: usize,
    pub(super) booleans: usize,
}

#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct EmittedRef {
    pub(super) file_idx: usize,
    pub(super) line: u32,
    pub(super) target: GlobalDeclKey,
}

#[derive(Debug)]
pub(super) struct ResolvedWorkspace {
    pub(super) lookups: Vec<Lookups>,
    pub(super) emitted_decls: Vec<EmittedDecl>,
    pub(super) emitted_sigs: Vec<EmittedSig>,
    pub(super) emitted_refs: Vec<EmittedRef>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LinkTarget {
    SelfDecl,
    Unique(GlobalDeclKey),
    Ambiguous,
}

struct LinkTable(Vec<Vec<LinkTarget>>);

impl LinkTable {
    fn get(&self, key: GlobalDeclKey) -> LinkTarget {
        self.targets_for(key.file_idx)[key.decl_idx]
    }

    fn targets_for(&self, file_idx: usize) -> &[LinkTarget] {
        &self.0[file_idx]
    }

    fn follow(&self, key: GlobalDeclKey) -> Option<GlobalDeclKey> {
        match self.get(key) {
            LinkTarget::SelfDecl => Some(key),
            LinkTarget::Unique(target) => Some(target),
            LinkTarget::Ambiguous => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum DefLinkKey {
    CppFunc {
        pkg: usize,
        name: String,
        sig: String,
    },
    CFunc {
        pkg: usize,
        name: String,
    },
    Type {
        pkg: usize,
        name: String,
    },
    Value {
        pkg: usize,
        name: String,
        kind: u8,
        linkage: Linkage,
    },
    StaticMember {
        pkg: usize,
        name: String,
        kind: u8,
    },
}

fn kind_rank(kind: ItemKind) -> u8 {
    match kind {
        ItemKind::Function => 0,
        ItemKind::Type => 1,
        ItemKind::Constant => 2,
        ItemKind::Field => 3,
        _ => 4,
    }
}

fn needs_linkage_check(decl: &ExtractedDecl) -> bool {
    decl.kind == ItemKind::Function
        || (!decl.is_member && matches!(decl.kind, ItemKind::Constant | ItemKind::Field))
}

struct ViewBuildCtx<'a> {
    primary_units: &'a [ExtractedFile],
    cpp_shared_views: &'a BTreeMap<usize, ExtractedFile>,
    primary_lookup: &'a [BTreeMap<(String, u8, u32), usize>],
    links: &'a LinkTable,
}

struct TypeQuery<'a> {
    raw: &'a str,
    namespace_ctx: &'a str,
    enclosing_class: Option<&'a str>,
    global_qualified: bool,
    using_ns: &'a [String],
    using_aliases: &'a [(String, String)],
}

/// A visible declaration entry indexed for fast lookup in a single file's view.
struct ViewEntry<'a> {
    primary_key: GlobalDeclKey,
    decl: &'a ExtractedDecl,
    effective_linkage: Linkage,
}

struct FileView<'a> {
    file_lang: FileLang,
    primary_units: &'a [ExtractedFile],
    links: &'a LinkTable,
    by_full: BTreeMap<String, Vec<ViewEntry<'a>>>,
    by_owner: BTreeMap<String, BTreeMap<String, Vec<ViewEntry<'a>>>>,
    type_aliases: BTreeMap<String, BTreeSet<(String, String)>>,
    header_using_ns: Vec<String>,
    header_using_aliases: Vec<(String, String)>,
}

impl<'a> FileView<'a> {
    fn build(
        ctx: &ViewBuildCtx<'a>,
        self_idx: usize,
        file_lang: FileLang,
        visible: &[(usize, bool)],
    ) -> Self {
        let mut view = Self {
            file_lang,
            primary_units: ctx.primary_units,
            links: ctx.links,
            by_full: BTreeMap::new(),
            by_owner: BTreeMap::new(),
            type_aliases: BTreeMap::new(),
            header_using_ns: Vec::new(),
            header_using_aliases: Vec::new(),
        };
        for &(vis_idx, via_extern_c) in visible {
            let use_cpp_view =
                file_lang == FileLang::Cpp && ctx.cpp_shared_views.contains_key(&vis_idx);
            let unit = if use_cpp_view {
                &ctx.cpp_shared_views[&vis_idx]
            } else {
                &ctx.primary_units[vis_idx]
            };
            if vis_idx != self_idx {
                for ud in &unit.using_namespaces {
                    if ud.enclosing_ns.is_empty() {
                        view.header_using_ns.push(ud.namespace.clone());
                    }
                }
                for ua in &unit.using_aliases {
                    if ua.enclosing_ns.is_empty() {
                        view.header_using_aliases
                            .push((ua.short_name.clone(), ua.target_qualified.clone()));
                    }
                }
            }
            for alias in &unit.type_aliases {
                view.type_aliases
                    .entry(alias.name.clone())
                    .or_default()
                    .insert((alias.namespace.clone(), alias.target.clone()));
            }
            for (di, decl) in unit.decls.iter().enumerate() {
                if decl.suppress_emit {
                    continue;
                }
                let primary_key = if use_cpp_view {
                    let Some(&pdi) = ctx.primary_lookup[vis_idx].get(&(
                        decl.name.clone(),
                        kind_rank(decl.kind),
                        decl.line,
                    )) else {
                        continue;
                    };
                    GlobalDeclKey {
                        file_idx: vis_idx,
                        decl_idx: pdi,
                    }
                } else {
                    GlobalDeclKey {
                        file_idx: vis_idx,
                        decl_idx: di,
                    }
                };
                let effective_linkage = if via_extern_c
                    && decl.namespace.is_empty()
                    && decl.owner_class.is_none()
                    && decl.linkage.is_external()
                {
                    Linkage::ExternC
                } else {
                    decl.linkage
                };
                view.insert(primary_key, decl, effective_linkage);
            }
        }
        view
    }

    fn insert(&mut self, primary_key: GlobalDeclKey, decl: &'a ExtractedDecl, linkage: Linkage) {
        self.by_full
            .entry(decl.name.clone())
            .or_default()
            .push(ViewEntry {
                primary_key,
                decl,
                effective_linkage: linkage,
            });
        if let Some(ref owner) = decl.owner_class {
            self.by_owner
                .entry(owner.clone())
                .or_default()
                .entry(decl.short_name.clone())
                .or_default()
                .push(ViewEntry {
                    primary_key,
                    decl,
                    effective_linkage: linkage,
                });
        }
    }

    fn unique_linked_target(&self, entries: &[&ViewEntry<'_>]) -> Option<GlobalDeclKey> {
        if entries.is_empty() {
            return None;
        }
        let mut targets = BTreeSet::new();
        for entry in entries {
            let linked = self.links.follow(entry.primary_key)?;
            // In mixed C/C++ builds, a shared header parsed without `extern "C"`
            // in C++ must not cross-link to an `extern "C"` definition in C.
            if linked != entry.primary_key
                && needs_linkage_check(entry.decl)
                && entry.effective_linkage.is_external()
            {
                let target_decl = &self.primary_units[linked.file_idx].decls[linked.decl_idx];
                if !entry.effective_linkage.compatible(target_decl.linkage) {
                    return None;
                }
            }
            targets.insert(linked);
        }
        (targets.len() == 1)
            .then(|| targets.into_iter().next())
            .flatten()
    }

    fn has_type(&self, full_name: &str) -> bool {
        self.by_full
            .get(full_name)
            .is_some_and(|list| list.iter().any(|e| e.decl.kind == ItemKind::Type))
    }

    fn lookup_type_candidates(&self, query: &TypeQuery<'_>) -> Vec<&ViewEntry<'a>> {
        let mut matches = Vec::new();
        if query.global_qualified {
            if let Some(list) = self.by_full.get(query.raw) {
                matches.extend(list.iter().filter(|e| e.decl.kind == ItemKind::Type));
            }
            return matches;
        }
        if let Some(cls) = query.enclosing_class {
            let nested = qualify_in(cls, query.raw);
            if let Some(list) = self.by_full.get(&nested) {
                matches.extend(list.iter().filter(|e| e.decl.kind == ItemKind::Type));
            }
        }
        if matches.is_empty() {
            for prefix in scope_prefixes(query.namespace_ctx) {
                let q = qualify_in(&prefix, query.raw);
                if let Some(list) = self.by_full.get(&q) {
                    let typed: Vec<_> = list
                        .iter()
                        .filter(|e| e.decl.kind == ItemKind::Type)
                        .collect();
                    if !typed.is_empty() {
                        matches.extend(typed);
                        break;
                    }
                }
            }
        }
        if matches.is_empty() && !query.raw.contains("::") {
            for (short, target) in query
                .using_aliases
                .iter()
                .chain(self.header_using_aliases.iter())
            {
                if short == query.raw
                    && let Some(list) = self.by_full.get(target)
                {
                    matches.extend(list.iter().filter(|e| e.decl.kind == ItemKind::Type));
                }
            }
        }
        if matches.is_empty() {
            for ns in query.using_ns.iter().chain(self.header_using_ns.iter()) {
                let q = qualify_in(ns, query.raw);
                if let Some(list) = self.by_full.get(&q) {
                    matches.extend(list.iter().filter(|e| e.decl.kind == ItemKind::Type));
                }
            }
        }
        matches
    }

    fn resolve_type_name(&self, query: &TypeQuery<'_>) -> Option<String> {
        let names: BTreeSet<&str> = self
            .lookup_type_candidates(query)
            .into_iter()
            .map(|e| e.decl.name.as_str())
            .collect();
        if names.len() != 1 {
            return None;
        }
        let mut current = (*names.iter().next()?).to_owned();
        for _ in 0..8 {
            let Some(targets) = self.type_aliases.get(&current) else {
                break;
            };
            if targets.len() != 1 {
                return None;
            }
            let (alias_ns, next) = targets.iter().next()?.clone();
            let resolved_next = scope_prefixes(&alias_ns)
                .into_iter()
                .map(|p| qualify_in(&p, &next))
                .find(|cand| self.has_type(cand));
            let Some(next_full) = resolved_next else {
                break;
            };
            if next_full == current {
                break;
            }
            current = next_full;
        }
        Some(current)
    }

    fn resolve_ref(&self, r: &ExtractedRef) -> Option<GlobalDeclKey> {
        match r.kind {
            RefKind::Type => self.resolve_type_ref(r),
            RefKind::Member | RefKind::MemberCall | RefKind::FieldInit => {
                self.resolve_member_ref(r)
            }
            RefKind::Call | RefKind::Value => self.resolve_value_or_call_ref(r),
        }
    }

    fn resolve_type_ref(&self, r: &ExtractedRef) -> Option<GlobalDeclKey> {
        let query = TypeQuery {
            raw: &r.name,
            namespace_ctx: &r.namespace_ctx,
            enclosing_class: r.enclosing_class.as_deref(),
            global_qualified: r.global_qualified,
            using_ns: &r.local_using_ns,
            using_aliases: &r.local_using_aliases,
        };
        let matches = self.lookup_type_candidates(&query);
        self.unique_linked_target(&matches)
    }

    fn resolve_member_ref(&self, r: &ExtractedRef) -> Option<GlobalDeclKey> {
        let raw_recv = r.receiver_type.as_deref()?;
        let recv_type = self
            .resolve_type_name(&TypeQuery {
                raw: raw_recv,
                namespace_ctx: &r.namespace_ctx,
                enclosing_class: r.enclosing_class.as_deref(),
                global_qualified: false,
                using_ns: &r.local_using_ns,
                using_aliases: &r.local_using_aliases,
            })
            .unwrap_or_else(|| raw_recv.to_owned());

        let members = self.by_owner.get(&recv_type)?.get(&r.name)?;
        if r.kind == RefKind::MemberCall {
            // Calling a data member holding a function pointer references the field itself,
            // never an inferred free function of the same name.
            let data_fp: Vec<_> = members
                .iter()
                .filter(|e| e.decl.kind != ItemKind::Function && e.decl.is_data_member_fn_ptr)
                .collect();
            if !data_fp.is_empty() {
                return self.unique_linked_target(&data_fp);
            }
            let funcs: Vec<_> = members
                .iter()
                .filter(|e| {
                    e.decl.kind == ItemKind::Function && arity_matches(e.decl, r.call_arity)
                })
                .collect();
            return self.unique_linked_target(&funcs);
        }
        let non_type: Vec<_> = members
            .iter()
            .filter(|e| e.decl.kind != ItemKind::Type)
            .collect();
        self.unique_linked_target(&non_type)
    }

    fn resolve_value_or_call_ref(&self, r: &ExtractedRef) -> Option<GlobalDeclKey> {
        let is_call = r.kind == RefKind::Call;
        let mut matches: Vec<&ViewEntry<'a>> = Vec::new();
        if r.global_qualified {
            if let Some(list) = self.by_full.get(&r.name) {
                matches.extend(list.iter().filter(|e| e.decl.kind != ItemKind::Type));
            }
        } else if r.name.contains("::") {
            // Qualified reference: resolve along enclosing namespaces / class scopes outward.
            for prefix in scope_prefixes(&r.namespace_ctx) {
                let q = qualify_in(&prefix, &r.name);
                if let Some(list) = self.by_full.get(&q) {
                    let hits: Vec<_> = list
                        .iter()
                        .filter(|e| e.decl.kind != ItemKind::Type)
                        .collect();
                    if !hits.is_empty() {
                        matches.extend(hits);
                        break;
                    }
                }
            }
            if matches.is_empty() {
                for ns in r.local_using_ns.iter().chain(self.header_using_ns.iter()) {
                    let q = qualify_in(ns, &r.name);
                    if let Some(list) = self.by_full.get(&q) {
                        matches.extend(list.iter().filter(|e| e.decl.kind != ItemKind::Type));
                    }
                }
            }
        } else {
            // Unqualified lookup inside a member function checks class members first.
            if let Some(ref cls) = r.enclosing_class {
                let resolved_cls = self
                    .resolve_type_name(&TypeQuery {
                        raw: cls,
                        namespace_ctx: &r.namespace_ctx,
                        enclosing_class: None,
                        global_qualified: false,
                        using_ns: &r.local_using_ns,
                        using_aliases: &r.local_using_aliases,
                    })
                    .unwrap_or_else(|| cls.clone());
                if let Some(member_hits) = self
                    .by_owner
                    .get(&resolved_cls)
                    .and_then(|m| m.get(&r.name))
                {
                    let hits: Vec<_> = member_hits
                        .iter()
                        .filter(|e| e.decl.kind != ItemKind::Type)
                        .collect();
                    if !hits.is_empty() {
                        matches.extend(hits);
                    }
                }
            }
            if matches.is_empty() {
                // Check enclosing namespaces from innermost out to global.
                for prefix in scope_prefixes(&r.namespace_ctx) {
                    let q = qualify_in(&prefix, &r.name);
                    if let Some(list) = self.by_full.get(&q) {
                        let hits: Vec<_> = list
                            .iter()
                            .filter(|e| {
                                e.decl.kind != ItemKind::Type
                                    && (!e.decl.is_member || e.decl.is_unscoped_enum_item)
                            })
                            .collect();
                        if !hits.is_empty() {
                            matches.extend(hits);
                            break;
                        }
                    }
                }
            }
            if matches.is_empty() {
                // Check unscoped enumerators visible in enclosing namespace or using aliases.
                for (short, target) in r
                    .local_using_aliases
                    .iter()
                    .chain(self.header_using_aliases.iter())
                {
                    if short == &r.name
                        && let Some(list) = self.by_full.get(target)
                    {
                        matches.extend(list.iter().filter(|e| e.decl.kind != ItemKind::Type));
                    }
                }
            }
            if matches.is_empty() {
                let mut from_using = Vec::new();
                for ns in r.local_using_ns.iter().chain(self.header_using_ns.iter()) {
                    let q = qualify_in(ns, &r.name);
                    if let Some(list) = self.by_full.get(&q) {
                        from_using.extend(list.iter().filter(|e| {
                            e.decl.kind != ItemKind::Type
                                && (!e.decl.is_member || e.decl.is_unscoped_enum_item)
                        }));
                    }
                }
                matches.extend(from_using);
            }
        }

        // In C mode, restrict external matches to C-compatible linkage.
        if self.file_lang == FileLang::C {
            matches.retain(|e| {
                e.effective_linkage == Linkage::Internal || e.effective_linkage == Linkage::ExternC
            });
        }

        if is_call {
            // Never infer a function target if a visible function-pointer variable shares the name.
            if matches
                .iter()
                .any(|e| e.decl.kind != ItemKind::Function && e.decl.is_data_member_fn_ptr)
            {
                let fps: Vec<_> = matches
                    .iter()
                    .copied()
                    .filter(|e| e.decl.kind != ItemKind::Function && e.decl.is_data_member_fn_ptr)
                    .collect();
                return self.unique_linked_target(&fps);
            }
            matches.retain(|e| {
                e.decl.kind == ItemKind::Function && arity_matches(e.decl, r.call_arity)
            });
        }

        self.unique_linked_target(&matches)
    }
}

pub(super) fn resolve(
    plan: &WorkspacePlan<'_>,
    primary_units: &[ExtractedFile],
    cpp_shared_views: &BTreeMap<usize, ExtractedFile>,
) -> ResolvedWorkspace {
    let n = plan.files.len();
    let visible_per_file = compute_visibility(plan);
    let visible_types = build_visible_types(primary_units, cpp_shared_views, &visible_per_file);
    let primary_lookup = build_primary_lookup(primary_units);
    let def_index = build_def_index(plan, primary_units, &visible_types);
    let links = build_link_table(plan, primary_units, &def_index, &visible_types);

    let mut emitted_decls = Vec::new();
    let mut emitted_sigs = Vec::new();
    for (fi, unit) in primary_units.iter().enumerate() {
        for (di, decl) in unit.decls.iter().enumerate() {
            if decl.suppress_emit {
                continue;
            }
            let key = GlobalDeclKey {
                file_idx: fi,
                decl_idx: di,
            };
            if !decl.is_definition && links.get(key) != LinkTarget::SelfDecl {
                continue;
            }
            emitted_decls.push(EmittedDecl {
                key,
                file_idx: fi,
                name: decl.name.clone(),
                line: decl.line,
                kind: decl.kind,
            });
        }
        for sig in &unit.signatures {
            let emit = match sig.owner_decl {
                None => true,
                Some(di) => {
                    let key = GlobalDeclKey {
                        file_idx: fi,
                        decl_idx: di,
                    };
                    unit.decls[di].is_definition || links.get(key) == LinkTarget::SelfDecl
                }
            };
            if emit {
                emitted_sigs.push(EmittedSig {
                    file_idx: fi,
                    line: sig.line,
                    name: sig.name.clone(),
                    arity: sig.arity,
                    booleans: sig.booleans,
                });
            }
        }
    }

    let ctx = ViewBuildCtx {
        primary_units,
        cpp_shared_views,
        primary_lookup: &primary_lookup,
        links: &links,
    };
    let mut lookups = vec![Lookups::default(); n];
    let mut emitted_refs_set: BTreeSet<EmittedRef> = BTreeSet::new();
    for (fi, unit) in primary_units.iter().enumerate() {
        if unit.refs.is_empty() {
            continue;
        }
        let file_lang = plan.files[fi].primary_lang;
        let view = FileView::build(&ctx, fi, file_lang, &visible_per_file[fi]);
        for r in &unit.refs {
            if let Some(target) = lookups[fi].record(view.resolve_ref(r)) {
                emitted_refs_set.insert(EmittedRef {
                    file_idx: fi,
                    line: r.line,
                    target,
                });
            }
        }
    }

    debug_assert_eq!(primary_lookup.len(), n);
    ResolvedWorkspace {
        lookups,
        emitted_decls,
        emitted_sigs,
        emitted_refs: emitted_refs_set.into_iter().collect(),
    }
}

fn build_primary_lookup(
    primary_units: &[ExtractedFile],
) -> Vec<BTreeMap<(String, u8, u32), usize>> {
    let mut primary_lookup = Vec::with_capacity(primary_units.len());
    for unit in primary_units {
        let mut map = BTreeMap::new();
        for (di, d) in unit.decls.iter().enumerate() {
            if !d.suppress_emit {
                map.entry((d.name.clone(), kind_rank(d.kind), d.line))
                    .or_insert(di);
            }
        }
        primary_lookup.push(map);
    }
    primary_lookup
}

enum OutOfLineMethodName {
    Resolved(String),
    Ambiguous,
    Keep,
}

fn build_visible_types<'a>(
    primary_units: &'a [ExtractedFile],
    cpp_shared_views: &'a BTreeMap<usize, ExtractedFile>,
    visible_per_file: &[Vec<(usize, bool)>],
) -> Vec<BTreeSet<&'a str>> {
    visible_per_file
        .iter()
        .map(|vis| {
            let mut types = BTreeSet::new();
            for &(vis_idx, _) in vis {
                for d in &primary_units[vis_idx].decls {
                    if d.kind == ItemKind::Type {
                        types.insert(d.name.as_str());
                    }
                }
                if let Some(cpp_view) = cpp_shared_views.get(&vis_idx) {
                    for d in &cpp_view.decls {
                        if d.kind == ItemKind::Type {
                            types.insert(d.name.as_str());
                        }
                    }
                }
            }
            types
        })
        .collect()
}

fn resolve_out_of_line_method_name(
    decl: &ExtractedDecl,
    unit: &ExtractedFile,
    visible_types: &BTreeSet<&str>,
) -> OutOfLineMethodName {
    if decl.kind != ItemKind::Function
        || !decl.is_member
        || decl.linkage != Linkage::ExternalCpp
        || decl.signature.is_none()
        || unit.using_namespaces.is_empty()
    {
        return OutOfLineMethodName::Keep;
    }
    let Some(ref owner) = decl.owner_class else {
        return OutOfLineMethodName::Keep;
    };
    let rel_owner = if decl.namespace.is_empty() {
        owner.as_str()
    } else {
        owner
            .strip_prefix(&decl.namespace)
            .and_then(|s| s.strip_prefix("::"))
            .unwrap_or(owner.as_str())
    };
    if rel_owner.contains("::") {
        return OutOfLineMethodName::Keep;
    }
    let prefixes = scope_prefixes(&decl.namespace);
    let mut matched_owners = BTreeSet::new();
    for prefix in &prefixes {
        let cand = qualify_in(prefix, rel_owner);
        if visible_types.contains(cand.as_str()) {
            matched_owners.insert(cand);
        }
    }
    for ud in &unit.using_namespaces {
        if !prefixes.iter().any(|p| p == &ud.enclosing_ns) {
            continue;
        }
        for prefix in scope_prefixes(&ud.enclosing_ns) {
            let ns = qualify_in(&prefix, &ud.namespace);
            let cand = qualify_in(&ns, rel_owner);
            if visible_types.contains(cand.as_str()) {
                matched_owners.insert(cand);
            }
        }
    }
    match matched_owners.len() {
        0 => OutOfLineMethodName::Keep,
        1 => {
            let only = matched_owners.into_iter().next().unwrap();
            OutOfLineMethodName::Resolved(format!("{only}::{}", decl.short_name))
        }
        _ => OutOfLineMethodName::Ambiguous,
    }
}

fn build_def_index<'a>(
    plan: &WorkspacePlan<'_>,
    primary_units: &'a [ExtractedFile],
    visible_types: &[BTreeSet<&str>],
) -> BTreeMap<DefLinkKey, Vec<(GlobalDeclKey, &'a ExtractedDecl)>> {
    let mut def_index: BTreeMap<DefLinkKey, Vec<(GlobalDeclKey, &'a ExtractedDecl)>> =
        BTreeMap::new();
    for (fi, unit) in primary_units.iter().enumerate() {
        let pkg = plan.files[fi].package;
        for (di, decl) in unit.decls.iter().enumerate() {
            // Internal linkage (`static`, anonymous namespace, C++ non-extern const)
            // never participates in cross-TU definition linking.
            if decl.suppress_emit || !decl.is_definition || !decl.linkage.is_external() {
                continue;
            }
            let override_name =
                match resolve_out_of_line_method_name(decl, unit, &visible_types[fi]) {
                    OutOfLineMethodName::Ambiguous => continue,
                    OutOfLineMethodName::Resolved(name) => Some(name),
                    OutOfLineMethodName::Keep => None,
                };
            let key = GlobalDeclKey {
                file_idx: fi,
                decl_idx: di,
            };
            for lk in def_link_keys(pkg, decl, override_name.as_deref()) {
                def_index.entry(lk).or_default().push((key, decl));
            }
        }
    }
    def_index
}

fn build_link_table(
    plan: &WorkspacePlan<'_>,
    primary_units: &[ExtractedFile],
    def_index: &BTreeMap<DefLinkKey, Vec<(GlobalDeclKey, &ExtractedDecl)>>,
    visible_types: &[BTreeSet<&str>],
) -> LinkTable {
    let mut uncertain: BTreeMap<(usize, &str, Linkage), Vec<Option<&str>>> = BTreeMap::new();
    for (unit, file) in primary_units.iter().zip(&plan.files) {
        for uf in &unit.uncertain_functions {
            uncertain
                .entry((file.package, uf.name.as_str(), uf.linkage))
                .or_default()
                .push(uf.signature.as_deref());
        }
    }
    let mut table = Vec::with_capacity(primary_units.len());
    for (fi, unit) in primary_units.iter().enumerate() {
        let pkg = plan.files[fi].package;
        let mut targets = Vec::with_capacity(unit.decls.len());
        for (di, decl) in unit.decls.iter().enumerate() {
            let self_key = GlobalDeclKey {
                file_idx: fi,
                decl_idx: di,
            };
            if decl.suppress_emit {
                targets.push(LinkTarget::Ambiguous);
                continue;
            }
            if decl.is_definition {
                targets.push(LinkTarget::SelfDecl);
                continue;
            }
            if !decl.linkage.is_external() {
                let same_file_defs: Vec<GlobalDeclKey> = unit
                    .decls
                    .iter()
                    .enumerate()
                    .filter(|&(_, other)| {
                        !other.suppress_emit
                            && other.is_definition
                            && !other.linkage.is_external()
                            && other.kind == decl.kind
                            && other.name == decl.name
                            && (decl.kind != ItemKind::Function
                                || other.signature == decl.signature)
                    })
                    .map(|(odi, _)| GlobalDeclKey {
                        file_idx: fi,
                        decl_idx: odi,
                    })
                    .collect();
                let target = match same_file_defs.as_slice() {
                    [] => LinkTarget::SelfDecl,
                    [only] => LinkTarget::Unique(*only),
                    _ => LinkTarget::Ambiguous,
                };
                targets.push(target);
                continue;
            }
            let override_name =
                match resolve_out_of_line_method_name(decl, unit, &visible_types[fi]) {
                    OutOfLineMethodName::Ambiguous => {
                        targets.push(LinkTarget::Ambiguous);
                        continue;
                    }
                    OutOfLineMethodName::Resolved(name) => Some(name),
                    OutOfLineMethodName::Keep => None,
                };
            let decl_name = override_name.as_deref().unwrap_or(decl.name.as_str());
            if decl.kind == ItemKind::Function
                && decl.linkage.is_external()
                && let Some(sigs) = uncertain.get(&(pkg, decl_name, decl.linkage))
                && (decl.linkage == Linkage::ExternC
                    || sigs
                        .iter()
                        .any(|s| s.is_none() || *s == decl.signature.as_deref()))
            {
                targets.push(LinkTarget::Ambiguous);
                continue;
            }
            let candidates = lookup_def_candidates(def_index, pkg, decl, override_name.as_deref());
            let target = match candidates.as_slice() {
                [] => LinkTarget::SelfDecl,
                [only] if *only == self_key => LinkTarget::SelfDecl,
                [only] => LinkTarget::Unique(*only),
                _ => LinkTarget::Ambiguous,
            };
            targets.push(target);
        }
        table.push(targets);
    }
    LinkTable(table)
}

fn compute_visibility(plan: &WorkspacePlan<'_>) -> Vec<Vec<(usize, bool)>> {
    let n = plan.files.len();
    let mut stamp = 0u32;
    let mut visited = vec![0u32; n];
    let mut visible_per_file = Vec::with_capacity(n);
    for start in 0..n {
        stamp += 1;
        let mut queue = VecDeque::new();
        let mut vis = Vec::new();
        visited[start] = stamp;
        vis.push((start, false));
        queue.push_back((start, false));
        while let Some((cur, cur_extern_c)) = queue.pop_front() {
            for inc in &plan.files[cur].includes {
                let Some(next) = inc.resolved else {
                    continue;
                };
                if visited[next] == stamp {
                    continue;
                }
                visited[next] = stamp;
                let next_extern_c = cur_extern_c || inc.in_extern_c;
                vis.push((next, next_extern_c));
                queue.push_back((next, next_extern_c));
            }
        }
        visible_per_file.push(vis);
    }
    visible_per_file
}

fn def_link_keys(pkg: usize, decl: &ExtractedDecl, override_name: Option<&str>) -> Vec<DefLinkKey> {
    let name = override_name.unwrap_or(decl.name.as_str());
    let mut keys = Vec::new();
    match decl.kind {
        ItemKind::Function => {
            if decl.linkage == Linkage::ExternC {
                keys.push(DefLinkKey::CFunc {
                    pkg,
                    name: name.to_owned(),
                });
            } else if decl.linkage == Linkage::ExternalCpp
                && let Some(ref sig) = decl.signature
            {
                keys.push(DefLinkKey::CppFunc {
                    pkg,
                    name: name.to_owned(),
                    sig: sig.clone(),
                });
            }
        }
        ItemKind::Type => {
            keys.push(DefLinkKey::Type {
                pkg,
                name: name.to_owned(),
            });
        }
        ItemKind::Constant | ItemKind::Field => {
            if decl.is_member {
                keys.push(DefLinkKey::StaticMember {
                    pkg,
                    name: name.to_owned(),
                    kind: kind_rank(decl.kind),
                });
            } else {
                keys.push(DefLinkKey::Value {
                    pkg,
                    name: name.to_owned(),
                    kind: kind_rank(decl.kind),
                    linkage: decl.linkage,
                });
            }
        }
        _ => {}
    }
    keys
}

fn lookup_def_candidates(
    def_index: &BTreeMap<DefLinkKey, Vec<(GlobalDeclKey, &ExtractedDecl)>>,
    pkg: usize,
    decl: &ExtractedDecl,
    override_name: Option<&str>,
) -> Vec<GlobalDeclKey> {
    let mut raw: Vec<(GlobalDeclKey, &ExtractedDecl)> = Vec::new();
    for k in def_link_keys(pkg, decl, override_name) {
        if let Some(entries) = def_index.get(&k) {
            raw.extend(entries.iter().copied());
        }
    }
    // For C linkage functions, confirm signature compatibility (allowing `()` <-> `(void)`).
    if decl.kind == ItemKind::Function && decl.linkage == Linkage::ExternC {
        raw.retain(|(_, def_decl)| c_sigs_compatible(decl, def_decl));
    }
    let mut unique = BTreeSet::new();
    for (key, _) in raw {
        unique.insert(key);
    }
    unique.into_iter().collect()
}

pub(super) fn c_sigs_compatible(a: &ExtractedDecl, b: &ExtractedDecl) -> bool {
    let (Some(sa), Some(sb)) = (a.signature.as_deref(), b.signature.as_deref()) else {
        return true;
    };
    if sa == sb {
        return true;
    }
    // In C, empty `()` in an old-style declaration matches any non-variadic prototype with the same linkage.
    sa == "()" || sb == "()"
}

fn scope_prefixes(namespace_ctx: &str) -> Vec<String> {
    let mut out = Vec::new();
    if !namespace_ctx.is_empty() {
        let mut cur = namespace_ctx;
        loop {
            out.push(cur.to_owned());
            match cur.rsplit_once("::") {
                Some((parent, _)) => cur = parent,
                None => break,
            }
        }
    }
    out.push(String::new());
    out
}

fn qualify_in(prefix: &str, name: &str) -> String {
    if prefix.is_empty() {
        name.to_owned()
    } else {
        format!("{prefix}::{name}")
    }
}

fn arity_matches(decl: &ExtractedDecl, call_arity: Option<usize>) -> bool {
    let Some(arity) = call_arity else {
        return true;
    };
    arity >= decl.min_arity && (decl.variadic || arity <= decl.max_arity)
}

#[cfg(test)]
mod tests {
    use super::super::{Source, discovery, extract};
    use super::*;

    fn dummy_decl(name: &str, sig: &str, min_arity: usize, max_arity: usize) -> ExtractedDecl {
        ExtractedDecl {
            name: name.into(),
            short_name: name.into(),
            namespace: String::new(),
            owner_class: None,
            kind: ItemKind::Function,
            linkage: Linkage::ExternalCpp,
            is_definition: true,
            is_member: false,
            is_unscoped_enum_item: false,
            is_data_member_fn_ptr: false,
            line: 1,
            signature: Some(sig.into()),
            min_arity,
            max_arity,
            variadic: false,
            suppress_emit: false,
        }
    }

    fn resolve_sources(sources: &[Source]) -> (WorkspacePlan<'_>, ResolvedWorkspace) {
        let mut warnings = Vec::new();
        let plan = discovery::discover(sources, true, true, &mut warnings).unwrap();
        let mut parsers = extract::Parsers::new().unwrap();
        let mut primary = Vec::with_capacity(plan.files.len());
        let mut cpp_views = BTreeMap::new();
        for (idx, file) in plan.files.iter().enumerate() {
            primary
                .push(extract::extract_file(&mut parsers, file.source, file.primary_lang).unwrap());
            if file.primary_lang == FileLang::C && file.seen_by_cpp {
                cpp_views.insert(
                    idx,
                    extract::extract_file(&mut parsers, file.source, FileLang::Cpp).unwrap(),
                );
            }
        }
        let resolved = resolve(&plan, &primary, &cpp_views);
        (plan, resolved)
    }

    fn ref_targets<'a>(
        plan: &'a WorkspacePlan<'a>,
        resolved: &'a ResolvedWorkspace,
        from_path: &str,
    ) -> Vec<(&'a str, &'a str)> {
        let from_idx = plan
            .files
            .iter()
            .position(|f| f.source.path == from_path)
            .unwrap();
        let decl_map: BTreeMap<GlobalDeclKey, (&str, &str)> = resolved
            .emitted_decls
            .iter()
            .map(|d| {
                (
                    d.key,
                    (plan.files[d.file_idx].source.path.as_str(), d.name.as_str()),
                )
            })
            .collect();
        resolved
            .emitted_refs
            .iter()
            .filter(|r| r.file_idx == from_idx)
            .filter_map(|r| decl_map.get(&r.target).copied())
            .collect()
    }

    #[test]
    fn c_signature_compatibility_allows_empty_parens() {
        let a = dummy_decl("f", "()", 0, 0);
        let b = dummy_decl("f", "(int)", 1, 1);
        let c = dummy_decl("f", "(int,int)", 2, 2);
        assert!(c_sigs_compatible(&a, &b));
        assert!(!c_sigs_compatible(&b, &c));
    }

    #[test]
    fn arity_matching_respects_defaults() {
        let d = dummy_decl("g", "(int,bool)", 1, 2);
        assert!(!arity_matches(&d, Some(0)));
        assert!(arity_matches(&d, Some(1)));
        assert!(arity_matches(&d, Some(2)));
        assert!(!arity_matches(&d, Some(3)));
    }

    #[test]
    fn cpp_including_unguarded_c_header_without_extern_c_does_not_link_to_c_def() {
        let sources = vec![
            Source {
                path: "api.h".into(),
                text: "int shared(int x);\nextern int shared_global;\n".into(),
            },
            Source {
                path: "impl.c".into(),
                text: "#include \"api.h\"\nint shared_global = 7;\nint shared(int x) { return x + shared_global; }\n".into(),
            },
            Source {
                path: "main.cpp".into(),
                text: "#include \"api.h\"\nint caller() { return shared(1) + shared_global; }\n".into(),
            },
        ];
        let (plan, resolved) = resolve_sources(&sources);
        let cpp_targets = ref_targets(&plan, &resolved, "main.cpp");
        assert!(
            cpp_targets.iter().all(|&(path, _)| path != "impl.c"),
            "unexpected C++ -> C link without extern \"C\": {cpp_targets:?}"
        );
    }

    #[test]
    fn cpp_extern_c_include_and_guarded_headers_link_to_c_defs() {
        let sources = vec![
            Source {
                path: "raw.h".into(),
                text: "int raw_fn(int x);\nextern int raw_global;\n".into(),
            },
            Source {
                path: "inner.h".into(),
                text: "int inner_fn(void);\n".into(),
            },
            Source {
                path: "guarded.h".into(),
                text: concat!(
                    "#ifdef __cplusplus\n",
                    "extern \"C\" {\n",
                    "#endif\n",
                    "#include \"inner.h\"\n",
                    "int guarded_fn(int x);\n",
                    "#ifdef __cplusplus\n",
                    "}\n",
                    "#endif\n",
                )
                .into(),
            },
            Source {
                path: "impl.c".into(),
                text: concat!(
                    "#include \"raw.h\"\n",
                    "#include \"guarded.h\"\n",
                    "int raw_global = 3;\n",
                    "int raw_fn(int x) { return x; }\n",
                    "int inner_fn(void) { return 2; }\n",
                    "int guarded_fn(int x) { return x + 1; }\n",
                )
                .into(),
            },
            Source {
                path: "main.cpp".into(),
                text: concat!(
                    "extern \"C\" {\n",
                    "#include \"raw.h\"\n",
                    "}\n",
                    "#include \"guarded.h\"\n",
                    "int caller() { return raw_fn(1) + raw_global + inner_fn() + guarded_fn(2); }\n",
                )
                .into(),
            },
        ];
        let (plan, resolved) = resolve_sources(&sources);
        let cpp_targets = ref_targets(&plan, &resolved, "main.cpp");
        for expected in ["raw_fn", "raw_global", "inner_fn", "guarded_fn"] {
            assert!(
                cpp_targets.contains(&("impl.c", expected)),
                "missing expected extern \"C\" link to {expected}: {cpp_targets:?}"
            );
        }
    }

    #[test]
    fn c_links_only_to_extern_c_cpp_definitions() {
        let sources = vec![
            Source {
                path: "bridge.h".into(),
                text: "int cpp_only(int x);\nint c_exported(int x);\n".into(),
            },
            Source {
                path: "bridge.cpp".into(),
                text: concat!(
                    "int cpp_only(int x) { return x * 2; }\n",
                    "extern \"C\" int c_exported(int x) { return x + 10; }\n",
                )
                .into(),
            },
            Source {
                path: "client.c".into(),
                text: concat!(
                    "#include \"bridge.h\"\n",
                    "int run(void) { return cpp_only(1) + c_exported(2); }\n",
                )
                .into(),
            },
        ];
        let (plan, resolved) = resolve_sources(&sources);
        let c_targets = ref_targets(&plan, &resolved, "client.c");
        assert!(
            c_targets.contains(&("bridge.cpp", "c_exported")),
            "expected C -> extern \"C\" C++ link: {c_targets:?}"
        );
        assert!(
            !c_targets.contains(&("bridge.cpp", "cpp_only")),
            "unexpected C -> C++ mangled link: {c_targets:?}"
        );
    }

    #[test]
    fn cpp_conditional_defs_suppress_only_matching_external_targets() {
        let suppressed = vec![
            Source {
                path: "unix/api.hpp".into(),
                text: "int stop();\n".into(),
            },
            Source {
                path: "win/api.hpp".into(),
                text: "int close_tty();\n".into(),
            },
            Source {
                path: "unix/loop.cpp".into(),
                text: "#include \"api.hpp\"\nint close_tty() { return stop(); }\n".into(),
            },
            Source {
                path: "win/loop.cpp".into(),
                text: "#include \"api.hpp\"\nint stop() { return close_tty(); }\n".into(),
            },
            Source {
                path: "unix/async.cpp".into(),
                text: "#if PLATFORM\nint stop() { return 0; }\n#endif\n".into(),
            },
            Source {
                path: "win/tty.cpp".into(),
                text: "#if PLATFORM\nint close_tty() { return 0; }\n#endif\n".into(),
            },
        ];
        let (plan, resolved) = resolve_sources(&suppressed);
        assert!(ref_targets(&plan, &resolved, "unix/loop.cpp").is_empty());
        assert!(ref_targets(&plan, &resolved, "win/loop.cpp").is_empty());

        let unsuppressed_cpp = vec![
            Source {
                path: "a/a.hpp".into(),
                text: "int fa();\n".into(),
            },
            Source {
                path: "b/b.hpp".into(),
                text: "int fb();\n".into(),
            },
            Source {
                path: "a/a.cpp".into(),
                text: "#include \"../b/b.hpp\"\nint fa() { return fb(); }\n".into(),
            },
            Source {
                path: "b/b.cpp".into(),
                text: "#include \"../a/a.hpp\"\nint fb() { return fa(); }\n".into(),
            },
            Source {
                path: "other/plat.cpp".into(),
                text: concat!(
                    "#if PLATFORM\n",
                    "static int fb() { return 0; }\n",
                    "namespace unrelated { int fb() { return 0; } }\n",
                    "namespace { int fb() { return 0; } }\n",
                    "int fb(int x) { return x; }\n",
                    "#endif\n",
                )
                .into(),
            },
        ];
        let (plan, resolved) = resolve_sources(&unsuppressed_cpp);
        assert!(ref_targets(&plan, &resolved, "a/a.cpp").contains(&("b/b.cpp", "fb")));
        assert!(ref_targets(&plan, &resolved, "b/b.cpp").contains(&("a/a.cpp", "fa")));

        let unsuppressed_c = vec![
            Source {
                path: "a/a.h".into(),
                text: "int fa(void);\n".into(),
            },
            Source {
                path: "b/b.h".into(),
                text: "int fb(void);\n".into(),
            },
            Source {
                path: "a/a.c".into(),
                text: "#include \"../b/b.h\"\nint fa(void) { return fb(); }\n".into(),
            },
            Source {
                path: "b/b.c".into(),
                text: "#include \"../a/a.h\"\nint fb(void) { return fa(); }\n".into(),
            },
            Source {
                path: "other/plat.c".into(),
                text: "#if PLATFORM\nstatic int fb(void) { return 0; }\n#endif\n".into(),
            },
        ];
        let (plan, resolved) = resolve_sources(&unsuppressed_c);
        assert!(ref_targets(&plan, &resolved, "a/a.c").contains(&("b/b.c", "fb")));
        assert!(ref_targets(&plan, &resolved, "b/b.c").contains(&("a/a.c", "fa")));
    }

    #[test]
    fn c_static_prototype_does_not_leak_or_mask_external_function() {
        let sources = vec![
            Source {
                path: "a/a.c".into(),
                text: "#include \"../b/b_pub.h\"\nstatic int helper(void);\nint helper(void) { return entry_b(); }\n".into(),
            },
            Source { path: "b/b_pub.h".into(), text: "int entry_b(void);\n".into() },
            Source { path: "b/b_priv.h".into(), text: "int helper(void);\n".into() },
            Source {
                path: "b/b.c".into(),
                text: "#include \"b_priv.h\"\nint entry_b(void) { return helper(); }\n".into(),
            },
            Source {
                path: "c/c.c".into(),
                text: "int helper(void) { return 42; }\n".into(),
            },
        ];
        let (plan, resolved) = resolve_sources(&sources);
        let b_targets = ref_targets(&plan, &resolved, "b/b.c");
        assert!(
            !b_targets.iter().any(|&(p, _)| p == "a/a.c"),
            "static helper in a/a.c leaked into b/b.c: {b_targets:?}"
        );
        assert!(
            b_targets.contains(&("c/c.c", "helper")),
            "real external helper in c/c.c was masked: {b_targets:?}"
        );
    }

    #[test]
    fn cpp_using_namespace_out_of_line_method_binds_only_unique_visible_type() {
        let sources = vec![
            Source {
                path: "a/a.hpp".into(),
                text: "namespace ns1 { struct Widget { void run(); }; }\n".into(),
            },
            Source {
                path: "a/a.cpp".into(),
                text: concat!(
                    "#include \"a.hpp\"\n",
                    "#include \"../b/b_api.hpp\"\n",
                    "using namespace ns1;\n",
                    "using namespace ns2;\n",
                    "void Widget::run() { pong(); }\n",
                )
                .into(),
            },
            Source {
                path: "b/b_api.hpp".into(),
                text: "namespace ns2 { int pong(); }\n".into(),
            },
            Source {
                path: "b/b.hpp".into(),
                text: "namespace ns2 { struct Widget { void run(); }; }\n".into(),
            },
            Source {
                path: "b/b.cpp".into(),
                text: concat!(
                    "#include \"b.hpp\"\n",
                    "#include \"b_api.hpp\"\n",
                    "namespace ns2 { int pong() { return 1; } void use(Widget* w) { w->run(); } }\n",
                )
                .into(),
            },
            Source {
                path: "c/c.cpp".into(),
                text: "#include \"../a/a.hpp\"\nvoid call_ns1(ns1::Widget* w) { w->run(); }\n".into(),
            },
            Source {
                path: "d/d.cpp".into(),
                text: concat!(
                    "#include \"../a/a.hpp\"\n",
                    "#include \"../b/b.hpp\"\n",
                    "using namespace ns1;\n",
                    "using namespace ns2;\n",
                    "void Widget::run() {}\n",
                )
                .into(),
            },
        ];
        let (plan, resolved) = resolve_sources(&sources);
        let b_targets = ref_targets(&plan, &resolved, "b/b.cpp");
        assert!(
            b_targets
                .iter()
                .all(|&(p, _)| p != "a/a.cpp" && p != "d/d.cpp"),
            "unrelated Widget::run stole ns2::Widget::run: {b_targets:?}"
        );
        let c_targets = ref_targets(&plan, &resolved, "c/c.cpp");
        assert!(
            c_targets.contains(&("a/a.cpp", "Widget::run")),
            "expected unique ns1::Widget::run binding to a/a.cpp: {c_targets:?}"
        );
        assert!(
            !c_targets.iter().any(|&(p, _)| p == "d/d.cpp"),
            "ambiguous d/d.cpp must not bind ns1::Widget::run: {c_targets:?}"
        );
    }
}
