//! Workspace-wide Kotlin symbol declaration, indexing, and unique reference
//! resolution.
//!
//! Design principles:
//! - Never emit references from import/package headers.
//! - Never guess when resolution is ambiguous (overloads with matching arity,
//!   multiple other builds defining the same name, unknown receiver types).
//! - Respect Kotlin scoping rules: locals shadow imports/members, explicit
//!   imports (even external ones) shadow same-package and star imports,
//!   `private` stays in file/owner, `internal` stays in build, and non-test
//!   code never resolves to test declarations.

use std::collections::{HashMap, HashSet};

use super::ItemKind;
use super::discovery::KotlinFile;
use super::extract::{
    CallShape, EnclosingCtx, ExprRef, InitValue, ParsedFile, RawDecl, RawImport, RawRef,
    RawRefKind, RawType, Visibility, flatten_expr_segments,
};
use super::{Project, Symbol};

/// Identifier for a declared item in `WorkspaceIndex::decls`.
type DeclId = usize;

const EMPTY_ENCLOSING: EnclosingCtx = EnclosingCtx {
    owners: Vec::new(),
    extension_receiver: None,
    static_context: false,
};

#[derive(Debug, Clone)]
struct DeclEntry {
    file_idx: usize,
    build_id: usize,
    is_test: bool,
    owner: Option<DeclId>,
    bare_name: String,
    kind: ItemKind,
    visibility: Visibility,
    is_static: bool,
    is_object: bool,
    companion_name: Option<String>,
    receiver_type: Option<RawType>,
    value_type: Option<RawType>,
    init: Option<InitValue>,
    supertypes: Vec<RawType>,
    min_arity: usize,
    max_arity: usize,
    is_callable: bool,
    symbol: Symbol,
}

#[derive(Debug, Clone)]
struct FileImports {
    /// Local name -> full path segments (`import a.b.Foo` or `import a.b.Foo as Bar`).
    /// An entry shadows same-package and star imports even when its target is external.
    explicit: HashMap<String, Vec<Vec<String>>>,
    /// Package or object prefixes from `import pkg.*`.
    stars: Vec<Vec<String>>,
}

#[derive(Debug, Clone)]
enum ResolvedType {
    /// A known workspace declaration (`class`, `interface`, `object`, `typealias`).
    Workspace { decl_id: DeclId, nullable: bool },
    /// A known non-workspace / stdlib type (e.g. `["String"]` or `["com", "foo", "Bar"]`).
    External { path: Vec<String>, nullable: bool },
}

#[derive(Debug, Clone)]
enum ExprTarget {
    /// A package prefix (`["com", "example"]`).
    Package(Vec<String>),
    /// A workspace type/object owner (for static/companion/nested access).
    Owner(DeclId),
    /// A specific named companion scope on an owner class.
    Companion { owner: DeclId, name: String },
    /// A value of known type (for instance member/extension access).
    Value(ResolvedType),
    /// Shadowed/external/unknown expression — do not resolve members.
    Unknown,
}

#[derive(Clone, Copy)]
struct LookupCtx<'a> {
    file_idx: usize,
    from_owners: &'a [DeclId],
}

#[derive(Clone, Copy)]
struct LookupSite<'a> {
    ctx: LookupCtx<'a>,
    raw: &'a RawRef,
    enclosing: &'a EnclosingCtx,
}

#[derive(Clone, Copy)]
enum MemberScope<'a> {
    InstanceOnly,
    StaticOnly,
    Any,
    Companion(&'a str),
}

impl MemberScope<'_> {
    fn from_instance_access(allow_instance: bool) -> Self {
        if allow_instance {
            Self::Any
        } else {
            Self::StaticOnly
        }
    }

    fn walks_supertypes(self) -> bool {
        matches!(self, Self::InstanceOnly | Self::Any)
    }
}

#[derive(Clone, Copy)]
struct MemberQuery<'a> {
    call: CallShape,
    scope: MemberScope<'a>,
}

#[derive(Clone, Copy)]
struct MemberFilter {
    call: CallShape,
    kind: Option<ItemKind>,
}

#[derive(Clone, Copy)]
enum ExtensionTarget {
    Value,
    Companion,
}

enum ImplicitLookup {
    Found(DeclId),
    Blocked,
    Continue,
}

pub(super) struct WorkspaceIndex {
    decls: Vec<DeclEntry>,
    /// `(file_idx, local_decl_index)` -> global `DeclId`.
    file_decl_map: HashMap<(usize, usize), DeclId>,
    /// `(pkg_segments, bare_name)` -> top-level `DeclId`s (all builds).
    by_pkg_name: HashMap<(Vec<String>, String), Vec<DeclId>>,
    /// `(owner_decl_id, bare_name)` -> member `DeclId`s.
    by_owner_name: HashMap<(DeclId, String), Vec<DeclId>>,
    /// `(owner_decl_id, companion_name)` for O(1) companion qualifier lookup.
    companion_names: HashSet<(DeclId, String)>,
    /// All known package prefixes (including intermediate prefixes).
    known_packages: HashSet<Vec<String>>,
    /// Per-file parsed imports.
    file_imports: Vec<FileImports>,
    /// Per-file `build_id`, `pkg`, `is_test`, `project_file_id`.
    file_meta: Vec<FileMeta>,
    /// Direct resolved supertypes per owner `DeclId` (depth-1).
    resolved_supertypes: HashMap<DeclId, Vec<DeclId>>,
}

#[derive(Debug, Clone)]
struct FileMeta {
    project_file_id: usize,
    build_id: usize,
    pkg: Vec<String>,
    is_test: bool,
}

/// Build the workspace index, register declarations & signatures with `project`,
/// and emit all uniquely resolved reference edges.
pub(super) fn index_and_resolve(
    kt_files: &[KotlinFile<'_>],
    parsed: &[ParsedFile],
    project_file_ids: &[usize],
    project: &mut Project<'_>,
) {
    let file_imports: Vec<FileImports> = parsed
        .iter()
        .map(|pf| build_file_imports(&pf.imports))
        .collect();
    let actual_keys = collect_actual_keys(kt_files, parsed, &file_imports);
    let mut index = WorkspaceIndex {
        decls: Vec::new(),
        file_decl_map: HashMap::new(),
        by_pkg_name: HashMap::new(),
        by_owner_name: HashMap::new(),
        companion_names: HashSet::new(),
        known_packages: HashSet::new(),
        file_imports,
        file_meta: Vec::with_capacity(kt_files.len()),
        resolved_supertypes: HashMap::new(),
    };

    for (file_idx, (kf, pf)) in kt_files.iter().zip(parsed.iter()).enumerate() {
        let project_file_id = project_file_ids[file_idx];
        index.file_meta.push(FileMeta {
            project_file_id,
            build_id: kf.build_id,
            pkg: kf.pkg_segments.clone(),
            is_test: kf.is_test,
        });
        // Register all intermediate package prefixes for qualified path matching.
        for len in 1..=kf.pkg_segments.len() {
            index.known_packages.insert(kf.pkg_segments[..len].to_vec());
        }

        // Register declarations, skipping `expect` when a matching `actual` exists.
        let mut skipped_decls = HashSet::new();
        for (local_idx, decl) in pf.decls.iter().enumerate() {
            if decl.is_expect
                && actual_keys.contains(&expect_key(kf, decl, &index.file_imports[file_idx]))
            {
                skipped_decls.insert(local_idx);
                continue;
            }
            let symbol =
                project.declare(project_file_id, &decl.declared_name, decl.line, decl.kind);
            let owner = decl
                .owner
                .and_then(|local_owner| index.file_decl_map.get(&(file_idx, local_owner)).copied());
            let decl_id = index.decls.len();
            index.file_decl_map.insert((file_idx, local_idx), decl_id);
            if let (Some(owner_id), Some(comp)) = (owner, &decl.companion_name) {
                index.companion_names.insert((owner_id, comp.clone()));
            }
            index.decls.push(DeclEntry {
                file_idx,
                build_id: kf.build_id,
                is_test: kf.is_test,
                owner,
                bare_name: decl.bare_name.clone(),
                kind: decl.kind,
                visibility: decl.visibility,
                is_static: decl.is_static,
                is_object: decl.is_object,
                companion_name: decl.companion_name.clone(),
                receiver_type: decl.receiver_type.clone(),
                value_type: decl.value_type.clone(),
                init: decl.init.clone(),
                supertypes: decl.supertypes.clone(),
                min_arity: decl.min_arity,
                max_arity: decl.max_arity,
                is_callable: decl.is_callable,
                symbol,
            });
            if let Some(owner_id) = owner {
                index
                    .by_owner_name
                    .entry((owner_id, decl.bare_name.clone()))
                    .or_default()
                    .push(decl_id);
            } else {
                index
                    .by_pkg_name
                    .entry((kf.pkg_segments.clone(), decl.bare_name.clone()))
                    .or_default()
                    .push(decl_id);
            }
        }

        for sig in &pf.signatures {
            if skipped_decls.contains(&sig.decl_index) {
                continue;
            }
            project.signature(
                project_file_id,
                sig.line,
                &sig.name,
                sig.arity,
                sig.booleans,
            );
        }
    }

    // Pre-resolve direct supertypes for classes/interfaces/objects (depth-1).
    let owner_ids: Vec<DeclId> = (0..index.decls.len())
        .filter(|&id| {
            index.decls[id].kind == ItemKind::Type && !index.decls[id].supertypes.is_empty()
        })
        .collect();
    for id in owner_ids {
        let sups = index.decls[id].supertypes.clone();
        let file_idx = index.decls[id].file_idx;
        let enclosing = index.enclosing_chain(id);
        let ctx = LookupCtx {
            file_idx,
            from_owners: &enclosing,
        };
        let mut resolved = Vec::new();
        for sup in &sups {
            if let Some(ResolvedType::Workspace { decl_id, .. }) =
                index.resolve_type_path(ctx, &sup.path, false)
                && decl_id != id
            {
                resolved.push(decl_id);
            }
        }
        if !resolved.is_empty() {
            index.resolved_supertypes.insert(id, resolved);
        }
    }

    // Resolve references per file.
    for (file_idx, pf) in parsed.iter().enumerate() {
        let project_file_id = index.file_meta[file_idx].project_file_id;
        let mut lookups = crate::model::Lookups::default();
        for raw_ref in &pf.refs {
            if let Some(target_id) = lookups.record(index.resolve_ref(file_idx, raw_ref)) {
                let target_sym = index.decls[target_id].symbol;
                project.refer(project_file_id, raw_ref.line, target_sym);
            }
        }
        project.lookups(project_file_id, lookups);
    }
}

#[derive(Hash, PartialEq, Eq)]
struct NormalizedType {
    path: Vec<String>,
    nullable: bool,
}

#[derive(Hash, PartialEq, Eq)]
struct ExpectParam {
    ty: Option<NormalizedType>,
    is_vararg: bool,
}

#[derive(Hash, PartialEq, Eq)]
struct ExpectKey {
    build_id: usize,
    is_test: bool,
    pkg: Vec<String>,
    owner_path: Vec<String>,
    kind: ItemKindKey,
    bare_name: String,
    min_arity: usize,
    max_arity: usize,
    receiver: Option<NormalizedType>,
    param_types: Vec<ExpectParam>,
}

#[derive(Hash, PartialEq, Eq)]
enum ItemKindKey {
    Type,
    Function,
    Constant,
    Field,
}

fn normalize_expect_type(raw: &RawType, imports: &FileImports) -> NormalizedType {
    let mut path = if let Some((first, rest)) = raw.path.split_first()
        && let Some(paths) = imports.explicit.get(first)
        && let [only] = paths.as_slice()
    {
        let mut qualified = only.clone();
        qualified.extend(rest.iter().cloned());
        qualified
    } else {
        raw.path.clone()
    };
    if path.len() == 2 && path[0] == "kotlin" && path[1] == "Boolean" {
        path = vec!["Boolean".to_owned()];
    }
    NormalizedType {
        path,
        nullable: raw.nullable,
    }
}

fn expect_key(kf: &KotlinFile<'_>, decl: &RawDecl, imports: &FileImports) -> ExpectKey {
    let kind = match decl.kind {
        ItemKind::Type => ItemKindKey::Type,
        ItemKind::Function => ItemKindKey::Function,
        ItemKind::Constant => ItemKindKey::Constant,
        _ => ItemKindKey::Field,
    };
    ExpectKey {
        build_id: kf.build_id,
        is_test: kf.is_test,
        pkg: kf.pkg_segments.clone(),
        owner_path: decl.owner_path.clone(),
        kind,
        bare_name: decl.bare_name.clone(),
        min_arity: decl.min_arity,
        max_arity: decl.max_arity,
        receiver: decl
            .receiver_type
            .as_ref()
            .map(|t| normalize_expect_type(t, imports)),
        param_types: decl
            .param_types
            .iter()
            .map(|param| ExpectParam {
                ty: param.ty.as_ref().map(|t| normalize_expect_type(t, imports)),
                is_vararg: param.is_vararg,
            })
            .collect(),
    }
}

fn collect_actual_keys(
    kt_files: &[KotlinFile<'_>],
    parsed: &[ParsedFile],
    file_imports: &[FileImports],
) -> HashSet<ExpectKey> {
    let mut keys = HashSet::new();
    for ((kf, pf), imports) in kt_files.iter().zip(parsed.iter()).zip(file_imports.iter()) {
        for decl in &pf.decls {
            if decl.is_actual {
                keys.insert(expect_key(kf, decl, imports));
            }
        }
    }
    keys
}

fn build_file_imports(imports: &[RawImport]) -> FileImports {
    let mut explicit: HashMap<String, Vec<Vec<String>>> = HashMap::new();
    let mut stars = Vec::new();
    for imp in imports {
        if imp.wildcard {
            if !imp.segments.is_empty() {
                stars.push(imp.segments.clone());
            }
        } else if let Some(last) = imp.segments.last() {
            let local_name = imp.alias.clone().unwrap_or_else(|| last.clone());
            explicit
                .entry(local_name)
                .or_default()
                .push(imp.segments.clone());
        }
    }
    FileImports { explicit, stars }
}

impl WorkspaceIndex {
    fn enclosing_chain(&self, decl_id: DeclId) -> Vec<DeclId> {
        let mut chain = Vec::new();
        let mut cur = self.decls[decl_id].owner;
        while let Some(owner) = cur {
            chain.push(owner);
            cur = self.decls[owner].owner;
        }
        chain.reverse();
        chain.push(decl_id);
        chain
    }

    fn is_visible(&self, ctx: LookupCtx<'_>, candidate: DeclId) -> bool {
        let from = &self.file_meta[ctx.file_idx];
        let entry = &self.decls[candidate];
        // Non-test code must never resolve to test declarations.
        if !from.is_test && entry.is_test {
            return false;
        }
        match entry.visibility {
            Visibility::Public => true,
            Visibility::Internal => from.build_id == entry.build_id,
            Visibility::Private => match entry.owner {
                None => ctx.file_idx == entry.file_idx,
                Some(owner_id) => ctx.from_owners.contains(&owner_id),
            },
            Visibility::Protected => match entry.owner {
                None => ctx.file_idx == entry.file_idx,
                Some(owner_id) => {
                    ctx.from_owners.contains(&owner_id)
                        || ctx
                            .from_owners
                            .iter()
                            .any(|&o| self.is_subclass_of(o, owner_id))
                }
            },
        }
    }

    fn is_subclass_of(&self, sub: DeclId, sup: DeclId) -> bool {
        let mut visited = HashSet::new();
        let mut stack = vec![sub];
        while let Some(cur) = stack.pop() {
            if cur == sup {
                return true;
            }
            if !visited.insert(cur) {
                continue;
            }
            if let Some(parents) = self.resolved_supertypes.get(&cur) {
                stack.extend(parents.iter().copied());
            }
        }
        false
    }

    fn resolve_ref(&self, file_idx: usize, raw: &RawRef) -> Option<DeclId> {
        let from_owners = self.map_owners(file_idx, &raw.enclosing_owner_ids);
        let ctx = LookupCtx {
            file_idx,
            from_owners: &from_owners,
        };
        match &raw.kind {
            RawRefKind::TypePath {
                segments,
                in_type_params,
            } => {
                if segments.len() == 1 && in_type_params.contains(&segments[0]) {
                    return None;
                }
                match self.resolve_type_path(ctx, segments, false) {
                    Some(ResolvedType::Workspace { decl_id, .. }) => Some(decl_id),
                    _ => None,
                }
            }
            RawRefKind::Bare {
                name,
                call,
                enclosing,
            } => {
                let site = LookupSite {
                    ctx,
                    raw,
                    enclosing,
                };
                self.resolve_bare(site, name, *call)
            }
            RawRefKind::Member {
                expr,
                member,
                call,
                enclosing,
            } => {
                let site = LookupSite {
                    ctx,
                    raw,
                    enclosing,
                };
                self.resolve_member_expr(site, expr, member, *call)
            }
            RawRefKind::CallableRef {
                target,
                name,
                enclosing,
            } => {
                let site = LookupSite {
                    ctx,
                    raw,
                    enclosing,
                };
                match target {
                    None => self.resolve_bare(site, name, CallShape::Value),
                    Some(expr) => self.resolve_member_expr(site, expr, name, CallShape::Value),
                }
            }
        }
    }

    fn map_owners(&self, file_idx: usize, local_ids: &[usize]) -> Vec<DeclId> {
        local_ids
            .iter()
            .filter_map(|&l| self.file_decl_map.get(&(file_idx, l)).copied())
            .collect()
    }

    fn resolve_in_implicit_receivers(
        &self,
        site: LookupSite<'_>,
        name: &str,
        call: CallShape,
    ) -> ImplicitLookup {
        for recv in site.raw.lambda_receivers.iter().rev() {
            match recv {
                Some(recv_raw) => {
                    let Some(recv_ty) = self.resolve_raw_type(site.ctx, recv_raw) else {
                        return ImplicitLookup::Blocked;
                    };
                    if let Some(hit) = self.resolve_on_value(site.ctx, &recv_ty, name, call, 0) {
                        return ImplicitLookup::Found(hit);
                    }
                    if matches!(recv_ty, ResolvedType::External { .. }) {
                        // External receiver's members are unknown; don't leak to outer scope.
                        return ImplicitLookup::Blocked;
                    }
                }
                None => return ImplicitLookup::Blocked,
            }
        }

        if site.raw.lambda_receivers.is_empty()
            && let Some(ext_raw) = site.enclosing.extension_receiver.as_ref()
            && let Some(ext_ty) = self.resolve_raw_type(site.ctx, ext_raw)
            && let Some(hit) = self.resolve_on_value(site.ctx, &ext_ty, name, call, 0)
        {
            return ImplicitLookup::Found(hit);
        }

        ImplicitLookup::Continue
    }

    fn resolve_in_enclosing_owners(
        &self,
        site: LookupSite<'_>,
        name: &str,
        call: CallShape,
    ) -> Option<DeclId> {
        let mut instance_accessible = !site.enclosing.static_context;
        for owner_snap in site.enclosing.owners.iter().rev() {
            let Some(&owner_id) = self
                .file_decl_map
                .get(&(site.ctx.file_idx, owner_snap.decl_index))
            else {
                instance_accessible = instance_accessible && owner_snap.is_inner;
                continue;
            };
            let query = MemberQuery {
                call,
                scope: MemberScope::from_instance_access(instance_accessible),
            };
            if let Some(hit) = self.lookup_owner_member(site.ctx, owner_id, name, query) {
                return Some(hit);
            }
            // Only `inner class` captures an enclosing class's instance.
            instance_accessible = instance_accessible && owner_snap.is_inner;
        }
        None
    }

    fn resolve_bare(&self, site: LookupSite<'_>, name: &str, call: CallShape) -> Option<DeclId> {
        // 1. Locals, parameters, local functions/types always shadow everything.
        if site.raw.shadowed_names.contains(name) {
            return None;
        }

        // 2. Implicit lambda receivers and extension receiver.
        match self.resolve_in_implicit_receivers(site, name, call) {
            ImplicitLookup::Found(hit) => return Some(hit),
            ImplicitLookup::Blocked => return None,
            ImplicitLookup::Continue => {}
        }

        // 3. Enclosing class/object/companion members (innermost first).
        if let Some(hit) = self.resolve_in_enclosing_owners(site, name, call) {
            return Some(hit);
        }

        // 4. Top-level / import resolution (respecting precedence & shadowing).
        self.resolve_top_level_name(site.ctx, name, MemberFilter { call, kind: None })
    }

    fn resolve_member_expr(
        &self,
        site: LookupSite<'_>,
        expr: &ExprRef,
        member: &str,
        call: CallShape,
    ) -> Option<DeclId> {
        match self.resolve_expr_target(site, expr, 0) {
            ExprTarget::Package(prefix) => {
                let mut full = prefix;
                full.push(member.to_owned());
                self.resolve_exact_path(site.ctx, &full, MemberFilter { call, kind: None })
            }
            ExprTarget::Owner(owner_id) => {
                let query = MemberQuery {
                    call,
                    scope: MemberScope::StaticOnly,
                };
                self.lookup_owner_member(site.ctx, owner_id, member, query)
                    .or_else(|| {
                        let comp_ty = ResolvedType::Workspace {
                            decl_id: owner_id,
                            nullable: false,
                        };
                        self.resolve_extension(
                            site.ctx,
                            &comp_ty,
                            member,
                            call,
                            ExtensionTarget::Companion,
                        )
                    })
            }
            ExprTarget::Companion { owner, name } => {
                let query = MemberQuery {
                    call,
                    scope: MemberScope::Companion(name.as_str()),
                };
                self.lookup_owner_member(site.ctx, owner, member, query)
            }
            ExprTarget::Value(ty) => self.resolve_on_value(site.ctx, &ty, member, call, 0),
            ExprTarget::Unknown => None,
        }
    }

    fn resolve_expr_target(
        &self,
        site: LookupSite<'_>,
        expr: &ExprRef,
        depth: usize,
    ) -> ExprTarget {
        if depth > 8 {
            return ExprTarget::Unknown;
        }
        match expr {
            ExprRef::This { label } => self.resolve_this_target(site, label.as_deref()),
            ExprRef::Super => {
                if let Some(owner_snap) = site.enclosing.owners.last()
                    && let Some(&id) = self
                        .file_decl_map
                        .get(&(site.ctx.file_idx, owner_snap.decl_index))
                    && let Some([only_sup]) = self.resolved_supertypes.get(&id).map(Vec::as_slice)
                {
                    return ExprTarget::Value(ResolvedType::Workspace {
                        decl_id: *only_sup,
                        nullable: false,
                    });
                }
                ExprTarget::Unknown
            }
            ExprRef::Typed(raw_ty) => self
                .resolve_raw_type(site.ctx, raw_ty)
                .map_or(ExprTarget::Unknown, ExprTarget::Value),
            ExprRef::Name(name) => self.resolve_name_target(site, name, depth),
            ExprRef::Member { receiver, name } => {
                self.resolve_member_target(site, receiver, name, depth)
            }
            ExprRef::Call {
                receiver,
                name,
                arg_count,
            } => {
                let call = CallShape::Call(*arg_count);
                let hit = match receiver {
                    None => self.resolve_bare(site, name, call),
                    Some(recv) => self.resolve_member_expr(site, recv, name, call),
                };
                hit.and_then(|id| self.resolve_decl_value_type(id, depth + 1))
                    .map_or(ExprTarget::Unknown, ExprTarget::Value)
            }
            ExprRef::Unknown => ExprTarget::Unknown,
        }
    }

    fn resolve_this_target(&self, site: LookupSite<'_>, label: Option<&str>) -> ExprTarget {
        if let Some(label) = label {
            let mut instance_accessible = !site.enclosing.static_context;
            for owner_snap in site.enclosing.owners.iter().rev() {
                if instance_accessible
                    && owner_snap.path.last().map(String::as_str) == Some(label)
                    && let Some(&id) = self
                        .file_decl_map
                        .get(&(site.ctx.file_idx, owner_snap.decl_index))
                {
                    return ExprTarget::Value(ResolvedType::Workspace {
                        decl_id: id,
                        nullable: false,
                    });
                }
                instance_accessible = instance_accessible && owner_snap.is_inner;
            }
            if site.raw.lambda_receivers.is_empty()
                && let Some(ext) = site.enclosing.extension_receiver.as_ref()
                && let Some(ty) = self.resolve_raw_type(site.ctx, ext)
            {
                return ExprTarget::Value(ty);
            }
            return ExprTarget::Unknown;
        }
        if let Some(last_recv) = site.raw.lambda_receivers.last() {
            return match last_recv {
                Some(r) => self
                    .resolve_raw_type(site.ctx, r)
                    .map_or(ExprTarget::Unknown, ExprTarget::Value),
                None => ExprTarget::Unknown,
            };
        }
        if let Some(ext) = site.enclosing.extension_receiver.as_ref() {
            return self
                .resolve_raw_type(site.ctx, ext)
                .map_or(ExprTarget::Unknown, ExprTarget::Value);
        }
        if !site.enclosing.static_context
            && let Some(owner_snap) = site.enclosing.owners.last()
            && let Some(&id) = self
                .file_decl_map
                .get(&(site.ctx.file_idx, owner_snap.decl_index))
        {
            return ExprTarget::Value(ResolvedType::Workspace {
                decl_id: id,
                nullable: false,
            });
        }
        ExprTarget::Unknown
    }

    fn resolve_name_target(&self, site: LookupSite<'_>, name: &str, depth: usize) -> ExprTarget {
        // 1. Local binding shadows receivers, members, imports, and packages.
        if let Some(binding) = site.raw.locals.iter().rev().find(|l| l.name == name) {
            if let Some(ty) = &binding.ty {
                return self
                    .resolve_raw_type(site.ctx, ty)
                    .map_or(ExprTarget::Unknown, ExprTarget::Value);
            }
            if let Some(init) = &binding.init {
                return self
                    .resolve_init_type(site.ctx, site.raw, init, depth + 1)
                    .map_or(ExprTarget::Unknown, ExprTarget::Value);
            }
            return ExprTarget::Unknown;
        }
        if site.raw.shadowed_names.contains(name) {
            return ExprTarget::Unknown;
        }

        // 2. Implicit lambda receivers and extension receiver.
        match self.resolve_in_implicit_receivers(site, name, CallShape::Value) {
            ImplicitLookup::Found(id) => return self.decl_as_target(id, depth + 1),
            ImplicitLookup::Blocked => return ExprTarget::Unknown,
            ImplicitLookup::Continue => {}
        }

        // 3. Enclosing class/object member property or nested type.
        if let Some(id) = self.resolve_in_enclosing_owners(site, name, CallShape::Value) {
            return self.decl_as_target(id, depth + 1);
        }

        // 4. Explicit import / same package / star import symbol.
        let filter = MemberFilter {
            call: CallShape::Value,
            kind: None,
        };
        if let Some(id) = self.resolve_top_level_name(site.ctx, name, filter) {
            return self.decl_as_target(id, depth + 1);
        }
        // An explicit import (even external) shadows packages.
        if self.file_imports[site.ctx.file_idx]
            .explicit
            .contains_key(name)
        {
            return ExprTarget::Unknown;
        }

        // 5. Package prefix (`p` in `p.a.Queue`).
        let pkg = vec![name.to_owned()];
        if self.known_packages.contains(&pkg) {
            return ExprTarget::Package(pkg);
        }
        ExprTarget::Unknown
    }

    fn resolve_member_target(
        &self,
        site: LookupSite<'_>,
        receiver: &ExprRef,
        name: &str,
        depth: usize,
    ) -> ExprTarget {
        match self.resolve_expr_target(site, receiver, depth + 1) {
            ExprTarget::Package(prefix) => {
                let mut next = prefix;
                next.push(name.to_owned());
                let filter = MemberFilter {
                    call: CallShape::Value,
                    kind: None,
                };
                if let Some(id) = self.resolve_exact_path(site.ctx, &next, filter) {
                    return self.decl_as_target(id, depth + 1);
                }
                if self.known_packages.contains(&next) {
                    return ExprTarget::Package(next);
                }
                ExprTarget::Unknown
            }
            ExprTarget::Owner(owner_id) => {
                if self.has_companion(owner_id, name) {
                    return ExprTarget::Companion {
                        owner: owner_id,
                        name: name.to_owned(),
                    };
                }
                let query = MemberQuery {
                    call: CallShape::Value,
                    scope: MemberScope::StaticOnly,
                };
                if let Some(id) = self.lookup_owner_member(site.ctx, owner_id, name, query) {
                    return self.decl_as_target(id, depth + 1);
                }
                ExprTarget::Unknown
            }
            ExprTarget::Companion { owner, name: comp } => {
                let query = MemberQuery {
                    call: CallShape::Value,
                    scope: MemberScope::Companion(comp.as_str()),
                };
                if let Some(id) = self.lookup_owner_member(site.ctx, owner, name, query) {
                    return self.decl_as_target(id, depth + 1);
                }
                ExprTarget::Unknown
            }
            ExprTarget::Value(ty) => {
                if let Some(id) = self.resolve_on_value(site.ctx, &ty, name, CallShape::Value, 0) {
                    return self
                        .resolve_decl_value_type(id, depth + 1)
                        .map_or(ExprTarget::Unknown, ExprTarget::Value);
                }
                ExprTarget::Unknown
            }
            ExprTarget::Unknown => ExprTarget::Unknown,
        }
    }

    fn decl_as_target(&self, decl_id: DeclId, depth: usize) -> ExprTarget {
        let entry = &self.decls[decl_id];
        if entry.kind == ItemKind::Type {
            if entry.is_object {
                ExprTarget::Value(ResolvedType::Workspace {
                    decl_id,
                    nullable: false,
                })
            } else {
                ExprTarget::Owner(decl_id)
            }
        } else {
            self.resolve_decl_value_type(decl_id, depth)
                .map_or(ExprTarget::Unknown, ExprTarget::Value)
        }
    }

    fn resolve_decl_value_type(&self, decl_id: DeclId, depth: usize) -> Option<ResolvedType> {
        if depth > 6 {
            return None;
        }
        let entry = &self.decls[decl_id];
        let owners = self.enclosing_chain(decl_id);
        let ctx = LookupCtx {
            file_idx: entry.file_idx,
            from_owners: &owners,
        };
        if entry.kind == ItemKind::Type {
            return Some(ResolvedType::Workspace {
                decl_id,
                nullable: false,
            });
        }
        if let Some(ty) = &entry.value_type {
            return self.resolve_raw_type(ctx, ty);
        }
        if let Some(init) = &entry.init {
            return self.resolve_decl_init(ctx, init, depth + 1);
        }
        None
    }

    fn resolve_decl_init(
        &self,
        ctx: LookupCtx<'_>,
        init: &InitValue,
        depth: usize,
    ) -> Option<ResolvedType> {
        if depth > 6 {
            return None;
        }
        match init {
            InitValue::KnownType(t) => self.resolve_raw_type(ctx, t),
            InitValue::Call {
                receiver: None,
                name,
                arg_count,
                ..
            } => {
                let filter = MemberFilter {
                    call: CallShape::Call(*arg_count),
                    kind: None,
                };
                let id = self.resolve_top_level_name(ctx, name, filter)?;
                self.resolve_decl_value_type(id, depth + 1)
            }
            InitValue::Call {
                receiver: Some(recv),
                name,
                arg_count,
                ..
            } => {
                let mut segs = Vec::new();
                if flatten_expr_segments(recv, &mut segs) {
                    segs.push(name.clone());
                    let call = CallShape::Call(*arg_count);
                    if let Some(id) =
                        self.resolve_exact_path(ctx, &segs, MemberFilter { call, kind: None })
                    {
                        return self.resolve_decl_value_type(id, depth + 1);
                    }
                    if let [owner_name] = segs[..segs.len() - 1].as_ref()
                        && let Some(owner_id) = self.resolve_top_level_name(
                            ctx,
                            owner_name,
                            MemberFilter {
                                call: CallShape::Value,
                                kind: None,
                            },
                        )
                        && self.decls[owner_id].kind == ItemKind::Type
                        && let Some(id) = self.lookup_owner_member(
                            ctx,
                            owner_id,
                            name,
                            MemberQuery {
                                call,
                                scope: MemberScope::StaticOnly,
                            },
                        )
                    {
                        return self.resolve_decl_value_type(id, depth + 1);
                    }
                }
                None
            }
            _ => None,
        }
    }

    fn resolve_init_type(
        &self,
        ctx: LookupCtx<'_>,
        raw: &RawRef,
        init: &InitValue,
        depth: usize,
    ) -> Option<ResolvedType> {
        if depth > 6 {
            return None;
        }
        let site = LookupSite {
            ctx,
            raw,
            enclosing: &EMPTY_ENCLOSING,
        };
        let target = match init {
            InitValue::KnownType(t) => return self.resolve_raw_type(ctx, t),
            InitValue::Name(other) => {
                self.resolve_expr_target(site, &ExprRef::Name(other.clone()), depth + 1)
            }
            InitValue::Member { receiver, name } => self.resolve_expr_target(
                site,
                &ExprRef::Member {
                    receiver: receiver.clone(),
                    name: name.clone(),
                },
                depth + 1,
            ),
            InitValue::Call {
                receiver,
                name,
                arg_count,
                ..
            } => self.resolve_expr_target(
                site,
                &ExprRef::Call {
                    receiver: receiver.clone(),
                    name: name.clone(),
                    arg_count: *arg_count,
                },
                depth + 1,
            ),
        };
        match target {
            ExprTarget::Value(ty) => Some(ty),
            _ => None,
        }
    }

    fn has_companion(&self, owner_id: DeclId, name: &str) -> bool {
        self.companion_names.contains(&(owner_id, name.to_owned()))
    }

    fn resolve_on_value(
        &self,
        ctx: LookupCtx<'_>,
        ty: &ResolvedType,
        member: &str,
        call: CallShape,
        depth: usize,
    ) -> Option<DeclId> {
        if depth > 6 {
            return None;
        }
        match ty {
            ResolvedType::Workspace { decl_id, nullable } => {
                let query = MemberQuery {
                    call,
                    scope: MemberScope::InstanceOnly,
                };
                if let Some(hit) = self.lookup_owner_member(ctx, *decl_id, member, query) {
                    return Some(hit);
                }
                // Follow typealias target if `decl_id` is a typealias.
                let entry = &self.decls[*decl_id];
                if entry.kind == ItemKind::Type
                    && let Some(alias_raw) = &entry.value_type
                    && let Some(alias_ty) = self.resolve_raw_type(
                        LookupCtx {
                            file_idx: entry.file_idx,
                            from_owners: &self.enclosing_chain(*decl_id),
                        },
                        alias_raw,
                    )
                    && !matches!(alias_ty, ResolvedType::Workspace { decl_id: d, .. } if d == *decl_id)
                {
                    let eff_ty = match (alias_ty, *nullable) {
                        (ResolvedType::Workspace { decl_id, .. }, true) => {
                            ResolvedType::Workspace {
                                decl_id,
                                nullable: true,
                            }
                        }
                        (ResolvedType::External { path, .. }, true) => ResolvedType::External {
                            path,
                            nullable: true,
                        },
                        (other, _) => other,
                    };
                    if let Some(hit) = self.resolve_on_value(ctx, &eff_ty, member, call, depth + 1)
                    {
                        return Some(hit);
                    }
                }
                self.resolve_extension(ctx, ty, member, call, ExtensionTarget::Value)
            }
            ResolvedType::External { .. } => {
                self.resolve_extension(ctx, ty, member, call, ExtensionTarget::Value)
            }
        }
    }

    fn lookup_owner_member(
        &self,
        ctx: LookupCtx<'_>,
        owner_id: DeclId,
        name: &str,
        query: MemberQuery<'_>,
    ) -> Option<DeclId> {
        let mut visited = HashSet::new();
        let mut queue = vec![owner_id];
        while let Some(cur) = queue.pop() {
            if !visited.insert(cur) {
                continue;
            }
            if let Some(cands) = self.by_owner_name.get(&(cur, name.to_owned())) {
                let matching: Vec<DeclId> = cands
                    .iter()
                    .copied()
                    .filter(|&id| {
                        let d = &self.decls[id];
                        if !self.is_visible(ctx, id) {
                            return false;
                        }
                        // Companion members are never inherited by subclasses.
                        if cur != owner_id && d.companion_name.is_some() {
                            return false;
                        }
                        let is_static_or_type = d.is_static || d.kind == ItemKind::Type;
                        let kind_ok = match query.scope {
                            MemberScope::Companion(comp) => {
                                d.companion_name.as_deref() == Some(comp)
                            }
                            MemberScope::Any => true,
                            MemberScope::StaticOnly => {
                                self.decls[cur].is_object || is_static_or_type
                            }
                            MemberScope::InstanceOnly => {
                                self.decls[cur].is_object || !is_static_or_type
                            }
                        };
                        if !kind_ok {
                            return false;
                        }
                        match query.call {
                            CallShape::Call(args) => {
                                if d.is_callable {
                                    args >= d.min_arity && args <= d.max_arity
                                } else {
                                    d.kind == ItemKind::Type
                                }
                            }
                            CallShape::Value => true,
                        }
                    })
                    .collect();
                if let Some(unique) = pick_unique(
                    &matching,
                    self.file_meta[ctx.file_idx].build_id,
                    &self.decls,
                ) {
                    return Some(unique);
                }
                if matching.len() > 1 {
                    return None; // Ambiguous overload on same owner.
                }
            }
            if query.scope.walks_supertypes()
                && let Some(parents) = self.resolved_supertypes.get(&cur)
            {
                queue.extend(parents.iter().copied());
            }
        }
        None
    }

    fn resolve_extension(
        &self,
        ctx: LookupCtx<'_>,
        recv_ty: &ResolvedType,
        name: &str,
        call: CallShape,
        target: ExtensionTarget,
    ) -> Option<DeclId> {
        let from_build = self.file_meta[ctx.file_idx].build_id;
        // Strict Kotlin scope precedence:
        // 1. Same file private
        // 2. Explicit imports
        // 3. Same package
        // 4. Star imports
        let tiers = [
            self.collect_file_private(ctx.file_idx, name),
            self.collect_explicit_imports(ctx.file_idx, name),
            self.collect_same_pkg(ctx.file_idx, name),
            self.collect_star_imports(ctx.file_idx, name),
        ];
        for tier in tiers {
            let matches: Vec<DeclId> = tier
                .into_iter()
                .filter(|&id| {
                    let d = &self.decls[id];
                    let Some(ext_raw) = &d.receiver_type else {
                        return false;
                    };
                    if !self.is_visible(ctx, id) {
                        return false;
                    }
                    if let CallShape::Call(args) = call
                        && d.is_callable
                        && (args < d.min_arity || args > d.max_arity)
                    {
                        return false;
                    }
                    match target {
                        ExtensionTarget::Companion => {
                            let Some(last) = ext_raw.path.last() else {
                                return false;
                            };
                            if last != "Companion" || ext_raw.path.len() < 2 {
                                return false;
                            }
                            let parent_path = &ext_raw.path[..ext_raw.path.len() - 1];
                            let owners = self.enclosing_chain(id);
                            let ext_ctx = LookupCtx {
                                file_idx: d.file_idx,
                                from_owners: &owners,
                            };
                            matches!(
                                (self.resolve_type_path(ext_ctx, parent_path, false), recv_ty),
                                (
                                    Some(ResolvedType::Workspace { decl_id: a, .. }),
                                    ResolvedType::Workspace { decl_id: b, .. }
                                ) if a == *b
                            )
                        }
                        ExtensionTarget::Value => {
                            self.receiver_matches(d.file_idx, id, ext_raw, recv_ty)
                        }
                    }
                })
                .collect();
            if matches.is_empty() {
                continue;
            }
            return pick_unique(&matches, from_build, &self.decls);
        }
        None
    }

    fn receiver_matches(
        &self,
        decl_file: usize,
        decl_id: DeclId,
        ext_raw: &RawType,
        actual: &ResolvedType,
    ) -> bool {
        let ext_owners = self.enclosing_chain(decl_id);
        let ext_ctx = LookupCtx {
            file_idx: decl_file,
            from_owners: &ext_owners,
        };
        let Some(ext_ty) = self.resolve_raw_type(ext_ctx, ext_raw) else {
            return false;
        };
        match (&ext_ty, actual) {
            (
                ResolvedType::Workspace {
                    decl_id: ext_id,
                    nullable: ext_null,
                },
                ResolvedType::Workspace {
                    decl_id: act_id,
                    nullable: act_null,
                },
            ) => {
                if *act_null && !*ext_null {
                    return false;
                }
                *ext_id == *act_id || self.is_subclass_of(*act_id, *ext_id)
            }
            (
                ResolvedType::External {
                    path: ext_path,
                    nullable: ext_null,
                },
                ResolvedType::External {
                    path: act_path,
                    nullable: act_null,
                },
            ) => (!*act_null || *ext_null) && ext_path == act_path,
            (
                ResolvedType::External {
                    path: ext_path,
                    nullable: ext_null,
                },
                ResolvedType::Workspace {
                    decl_id: act_id,
                    nullable: act_null,
                },
            ) => {
                if *act_null && !*ext_null {
                    return false;
                }
                self.has_external_supertype(*act_id, ext_path)
            }
            _ => false,
        }
    }

    fn has_external_supertype(&self, start: DeclId, ext_path: &[String]) -> bool {
        let mut visited = HashSet::new();
        let mut stack = vec![start];
        while let Some(cur) = stack.pop() {
            if !visited.insert(cur) {
                continue;
            }
            let entry = &self.decls[cur];
            let owners = self.enclosing_chain(cur);
            let ctx = LookupCtx {
                file_idx: entry.file_idx,
                from_owners: &owners,
            };
            for sup in &entry.supertypes {
                if let Some(ResolvedType::External { path, .. }) =
                    self.resolve_type_path(ctx, &sup.path, false)
                    && path == ext_path
                {
                    return true;
                }
            }
            if let Some(parents) = self.resolved_supertypes.get(&cur) {
                stack.extend(parents.iter().copied());
            }
        }
        false
    }

    fn has_type_candidate(&self, segments: &[String]) -> bool {
        self.lookup_path_candidates(segments)
            .iter()
            .any(|&id| self.decls[id].kind == ItemKind::Type)
    }

    fn resolve_raw_type(&self, ctx: LookupCtx<'_>, raw: &RawType) -> Option<ResolvedType> {
        self.resolve_type_path(ctx, &raw.path, raw.nullable)
    }

    fn resolve_type_path(
        &self,
        ctx: LookupCtx<'_>,
        segments: &[String],
        nullable: bool,
    ) -> Option<ResolvedType> {
        if segments.is_empty() {
            return None;
        }
        let type_filter = MemberFilter {
            call: CallShape::Value,
            kind: Some(ItemKind::Type),
        };
        if segments.len() == 1 {
            let name = &segments[0];
            for &owner_id in ctx.from_owners.iter().rev() {
                if self.decls[owner_id].bare_name == *name {
                    return Some(ResolvedType::Workspace {
                        decl_id: owner_id,
                        nullable,
                    });
                }
                let query = MemberQuery {
                    call: CallShape::Value,
                    scope: MemberScope::StaticOnly,
                };
                if let Some(hit) = self.lookup_owner_member(ctx, owner_id, name, query)
                    && self.decls[hit].kind == ItemKind::Type
                {
                    return Some(ResolvedType::Workspace {
                        decl_id: hit,
                        nullable,
                    });
                }
            }
            if let Some(id) = self.resolve_top_level_name(ctx, name, type_filter) {
                return Some(ResolvedType::Workspace {
                    decl_id: id,
                    nullable,
                });
            }
            if let Some(paths) = self.file_imports[ctx.file_idx].explicit.get(name) {
                return match paths.as_slice() {
                    [only] if !self.has_type_candidate(only) => Some(ResolvedType::External {
                        path: only.clone(),
                        nullable,
                    }),
                    _ => None,
                };
            }
            return Some(ResolvedType::External {
                path: vec![name.clone()],
                nullable,
            });
        }
        if let Some(id) = self.resolve_exact_path(ctx, segments, type_filter) {
            return Some(ResolvedType::Workspace {
                decl_id: id,
                nullable,
            });
        }
        // Support `Outer.Inner` relative to enclosing/imported `Outer`.
        if let Some((first, rest)) = segments.split_first()
            && let Some(first_id) = self.resolve_top_level_name(ctx, first, type_filter)
            && let Some(hit) = self.walk_owner_segments(ctx, first_id, rest, type_filter)
        {
            return Some(ResolvedType::Workspace {
                decl_id: hit,
                nullable,
            });
        }
        if self.has_type_candidate(segments) {
            return None;
        }
        let path = if let Some((first, rest)) = segments.split_first()
            && let Some(paths) = self.file_imports[ctx.file_idx].explicit.get(first)
        {
            match paths.as_slice() {
                [only] => {
                    let mut qualified = only.clone();
                    qualified.extend(rest.iter().cloned());
                    if self.has_type_candidate(&qualified) {
                        return None;
                    }
                    qualified
                }
                _ => return None,
            }
        } else {
            segments.to_vec()
        };
        Some(ResolvedType::External { path, nullable })
    }

    fn resolve_top_level_name(
        &self,
        ctx: LookupCtx<'_>,
        name: &str,
        filter: MemberFilter,
    ) -> Option<DeclId> {
        let from_build = self.file_meta[ctx.file_idx].build_id;
        // 1. File-private declarations in this file.
        let priv_hits: Vec<DeclId> = self
            .collect_file_private(ctx.file_idx, name)
            .into_iter()
            .filter(|&id| self.matches_filter(ctx, id, filter))
            .collect();
        if !priv_hits.is_empty() {
            return pick_unique(&priv_hits, from_build, &self.decls);
        }

        // 2. Explicit imports (including aliases). Even if unresolved/external,
        //    an explicit import shadows same-package and star imports.
        if self.file_imports[ctx.file_idx].explicit.contains_key(name) {
            let imp_hits: Vec<DeclId> = self
                .collect_explicit_imports(ctx.file_idx, name)
                .into_iter()
                .filter(|&id| self.matches_filter(ctx, id, filter))
                .collect();
            return pick_unique(&imp_hits, from_build, &self.decls);
        }

        // 3. Same package declarations.
        let pkg_hits: Vec<DeclId> = self
            .collect_same_pkg(ctx.file_idx, name)
            .into_iter()
            .filter(|&id| self.matches_filter(ctx, id, filter))
            .collect();
        if !pkg_hits.is_empty() {
            return pick_unique(&pkg_hits, from_build, &self.decls);
        }

        // 4. Star imports.
        let star_hits: Vec<DeclId> = self
            .collect_star_imports(ctx.file_idx, name)
            .into_iter()
            .filter(|&id| self.matches_filter(ctx, id, filter))
            .collect();
        pick_unique(&star_hits, from_build, &self.decls)
    }

    fn matches_filter(&self, ctx: LookupCtx<'_>, id: DeclId, filter: MemberFilter) -> bool {
        let d = &self.decls[id];
        if d.receiver_type.is_some() {
            return false;
        }
        if !self.is_visible(ctx, id) {
            return false;
        }
        if let Some(k) = filter.kind
            && d.kind != k
        {
            return false;
        }
        match filter.call {
            CallShape::Call(args) => {
                if d.is_callable {
                    args >= d.min_arity && args <= d.max_arity
                } else {
                    d.kind == ItemKind::Type
                }
            }
            CallShape::Value => true,
        }
    }

    fn collect_file_private(&self, file_idx: usize, name: &str) -> Vec<DeclId> {
        let pkg = &self.file_meta[file_idx].pkg;
        self.by_pkg_name
            .get(&(pkg.clone(), name.to_owned()))
            .into_iter()
            .flatten()
            .copied()
            .filter(|&id| {
                let d = &self.decls[id];
                d.file_idx == file_idx && d.visibility == Visibility::Private
            })
            .collect()
    }

    fn collect_same_pkg(&self, file_idx: usize, name: &str) -> Vec<DeclId> {
        let pkg = &self.file_meta[file_idx].pkg;
        self.by_pkg_name
            .get(&(pkg.clone(), name.to_owned()))
            .cloned()
            .unwrap_or_default()
    }

    fn collect_explicit_imports(&self, file_idx: usize, local_name: &str) -> Vec<DeclId> {
        let Some(paths) = self.file_imports[file_idx].explicit.get(local_name) else {
            return Vec::new();
        };
        let mut hits = Vec::new();
        for path in paths {
            hits.extend(self.lookup_path_candidates(path));
        }
        hits.sort_unstable();
        hits.dedup();
        hits
    }

    fn collect_star_imports(&self, file_idx: usize, name: &str) -> Vec<DeclId> {
        let mut hits = Vec::new();
        for prefix in &self.file_imports[file_idx].stars {
            let mut full = prefix.clone();
            full.push(name.to_owned());
            hits.extend(self.lookup_path_candidates(&full));
        }
        hits.sort_unstable();
        hits.dedup();
        hits
    }

    fn resolve_exact_path(
        &self,
        ctx: LookupCtx<'_>,
        segments: &[String],
        filter: MemberFilter,
    ) -> Option<DeclId> {
        let from_build = self.file_meta[ctx.file_idx].build_id;
        let cands: Vec<DeclId> = self
            .lookup_path_candidates(segments)
            .into_iter()
            .filter(|&id| self.matches_filter(ctx, id, filter))
            .collect();
        pick_unique(&cands, from_build, &self.decls)
    }

    /// Resolve a dotted path `a.b.C[.Inner][.member]` against all workspace
    /// packages (longest package prefix first).
    fn lookup_path_candidates(&self, segments: &[String]) -> Vec<DeclId> {
        if segments.is_empty() {
            return Vec::new();
        }
        for split in (0..segments.len()).rev() {
            let (pkg, rest) = segments.split_at(split);
            if !pkg.is_empty() && !self.known_packages.contains(pkg) {
                continue;
            }
            let Some((first, tail)) = rest.split_first() else {
                continue;
            };
            let Some(roots) = self.by_pkg_name.get(&(pkg.to_vec(), first.clone())) else {
                continue;
            };
            if tail.is_empty() {
                return roots.clone();
            }
            let mut out = Vec::new();
            for &root_id in roots {
                if self.decls[root_id].kind == ItemKind::Type {
                    self.collect_owner_tail(root_id, tail, &mut out);
                }
            }
            if !out.is_empty() {
                return out;
            }
        }
        Vec::new()
    }

    fn collect_owner_tail(&self, owner_id: DeclId, tail: &[String], out: &mut Vec<DeclId>) {
        let Some((seg, rest)) = tail.split_first() else {
            return;
        };
        if let Some(next_ids) = self.by_owner_name.get(&(owner_id, seg.clone())) {
            if rest.is_empty() {
                out.extend(next_ids.iter().copied());
            } else {
                for &nid in next_ids {
                    if self.decls[nid].kind == ItemKind::Type {
                        self.collect_owner_tail(nid, rest, out);
                    }
                }
            }
        }
        // Allow companion qualifiers (`Channel.Factory.CONFLATED` / `Foo.Companion.bar`).
        if rest.len() == 1
            && self.has_companion(owner_id, seg)
            && let Some(cands) = self.by_owner_name.get(&(owner_id, rest[0].clone()))
        {
            for &cid in cands {
                if self.decls[cid].companion_name.as_deref() == Some(seg.as_str()) {
                    out.push(cid);
                }
            }
        }
    }

    fn walk_owner_segments(
        &self,
        ctx: LookupCtx<'_>,
        owner_id: DeclId,
        rest: &[String],
        filter: MemberFilter,
    ) -> Option<DeclId> {
        let mut out = Vec::new();
        self.collect_owner_tail(owner_id, rest, &mut out);
        let filtered: Vec<DeclId> = out
            .into_iter()
            .filter(|&id| self.matches_filter(ctx, id, filter))
            .collect();
        pick_unique(
            &filtered,
            self.file_meta[ctx.file_idx].build_id,
            &self.decls,
        )
    }
}

/// Choose a unique target from `candidates`.
///
/// Rules:
/// - If any candidate lives in the caller's own build, consider only those.
/// - Otherwise, if multiple candidates remain across OTHER builds (even with
///   the same owner/name), it is ambiguous and returns `None`.
/// - Within the remaining candidates, return `Some(id)` ONLY if there is
///   exactly one candidate.
fn pick_unique(candidates: &[DeclId], from_build: usize, decls: &[DeclEntry]) -> Option<DeclId> {
    if candidates.is_empty() {
        return None;
    }
    if candidates.len() == 1 {
        return Some(candidates[0]);
    }
    let own: Vec<DeclId> = candidates
        .iter()
        .copied()
        .filter(|&id| decls[id].build_id == from_build)
        .collect();
    if own.len() == 1 {
        return Some(own[0]);
    }
    if own.len() > 1 {
        return None; // Ambiguous inside own build.
    }
    // Multiple candidates in other builds -> ambiguous.
    None
}
