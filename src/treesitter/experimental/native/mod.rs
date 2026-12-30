//! Native C and C++ workspace analyzer using pinned `tree-sitter-c` and
//! `tree-sitter-cpp` grammars without host toolchains or filesystem access.

mod discovery;
mod extract;
mod resolve;

use std::collections::BTreeSet;

use super::{Project, Source, Symbol};
use crate::model::{ItemKind, Language};

/// Analyze C and/or C++ sources and matching manifests supplied in `files`.
///
/// Manifests (`CMakeLists.txt`, `Makefile`, `compile_commands.json`) inform
/// package isolation and project-local include paths but are never registered
/// via [`Project::add_file`].
pub(super) fn analyze(files: &[Source], project: &mut Project<'_>) -> Result<(), crate::Error> {
    let want_c = project.requested(Language::C);
    let want_cpp = project.requested(Language::Cpp);
    if !want_c && !want_cpp {
        return Ok(());
    }

    let mut warnings = Vec::new();
    let plan = discovery::discover(files, want_c, want_cpp, &mut warnings)?;
    for (path, message) in warnings {
        project.warn(&path, &message);
    }
    if plan.files.is_empty() {
        return Ok(());
    }

    let mut parsers = extract::Parsers::new()?;
    let mut primary_units = Vec::with_capacity(plan.files.len());
    let mut cpp_shared_views: std::collections::BTreeMap<usize, ExtractedFile> =
        std::collections::BTreeMap::new();

    for (idx, file) in plan.files.iter().enumerate() {
        let unit = extract::extract_file(&mut parsers, file.source, file.primary_lang)?;
        if unit.has_error {
            project.warn(&file.source.path, "parse error in syntax tree");
        }
        if file.primary_lang == FileLang::C && file.seen_by_cpp {
            let cpp_view = extract::extract_file(&mut parsers, file.source, FileLang::Cpp)?;
            cpp_shared_views.insert(idx, cpp_view);
        }
        primary_units.push(unit);
    }

    let resolved = resolve::resolve(&plan, &primary_units, &cpp_shared_views);

    let mut file_ids = Vec::with_capacity(plan.files.len());
    for file in &plan.files {
        let package = &plan.packages[file.package].name;
        let id = project.add_file(
            file.source,
            file.primary_lang.to_model(),
            package,
            &file.modules,
            file.test,
        );
        project.lookups(id, resolved.lookups[file_ids.len()]);
        file_ids.push(id);
    }

    let mut emitted_symbols: std::collections::BTreeMap<resolve::GlobalDeclKey, Symbol> =
        std::collections::BTreeMap::new();
    for decl in &resolved.emitted_decls {
        let sym = project.declare(file_ids[decl.file_idx], &decl.name, decl.line, decl.kind);
        emitted_symbols.insert(decl.key, sym);
    }

    for sig in &resolved.emitted_sigs {
        project.signature(
            file_ids[sig.file_idx],
            sig.line,
            &sig.name,
            sig.arity,
            sig.booleans,
        );
    }

    for r in &resolved.emitted_refs {
        if let Some(&target) = emitted_symbols.get(&r.target) {
            project.refer(file_ids[r.file_idx], r.line, target);
        }
    }

    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(super) enum FileLang {
    C,
    Cpp,
}

impl FileLang {
    fn to_model(self) -> Language {
        match self {
            FileLang::C => Language::C,
            FileLang::Cpp => Language::Cpp,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SourceKind {
    CSource,
    CppSource,
    CppHeader,
    PlainHeader,
    CMakeLists,
    Makefile,
    CompileCommands,
}

impl SourceKind {
    pub(super) fn from_path(path: &str) -> Option<SourceKind> {
        let file_name = path.rsplit('/').next().unwrap_or(path);
        match file_name {
            "CMakeLists.txt" => return Some(SourceKind::CMakeLists),
            "Makefile" | "makefile" | "GNUmakefile" => return Some(SourceKind::Makefile),
            "compile_commands.json" => return Some(SourceKind::CompileCommands),
            _ => {}
        }
        let (_, ext) = file_name.rsplit_once('.')?;
        match ext {
            "c" => Some(SourceKind::CSource),
            "cc" | "cpp" | "cxx" => Some(SourceKind::CppSource),
            "hh" | "hpp" | "hxx" => Some(SourceKind::CppHeader),
            "h" => Some(SourceKind::PlainHeader),
            _ => None,
        }
    }

    pub(super) fn selected(self, languages: &[Language]) -> bool {
        match self {
            Self::CSource => languages.contains(&Language::C),
            Self::CppSource | Self::CppHeader => languages.contains(&Language::Cpp),
            _ => true,
        }
    }
}

#[derive(Debug)]
pub(super) struct PackageInfo {
    pub(super) name: String,
    pub(super) root: String,
    pub(super) include_dirs: Vec<String>,
}

#[derive(Debug, Clone)]
pub(super) struct IncludeRef {
    pub(super) path: String,
    pub(super) quoted: bool,
    pub(super) in_extern_c: bool,
    pub(super) resolved: Option<usize>,
}

#[derive(Debug)]
pub(super) struct DiscoveredFile<'a> {
    pub(super) source: &'a Source,
    pub(super) package: usize,
    pub(super) modules: Vec<String>,
    pub(super) test: bool,
    pub(super) primary_lang: FileLang,
    pub(super) seen_by_cpp: bool,
    pub(super) per_file_includes: Vec<String>,
    pub(super) includes: Vec<IncludeRef>,
}

#[derive(Debug)]
pub(super) struct WorkspacePlan<'a> {
    pub(super) packages: Vec<PackageInfo>,
    pub(super) files: Vec<DiscoveredFile<'a>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(super) enum Linkage {
    /// `static`, anonymous namespace, or namespace-scope non-`extern` C++ `const`.
    Internal,
    /// Standard C++ external linkage.
    ExternalCpp,
    /// C linkage or explicit `extern "C"` linkage.
    ExternC,
}

impl Linkage {
    pub(super) fn is_external(self) -> bool {
        self != Linkage::Internal
    }

    pub(super) fn compatible(self, other: Linkage) -> bool {
        self.is_external() && self == other
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum RefKind {
    Call,
    Value,
    Type,
    Member,
    MemberCall,
    /// Constructor member initializer `: field(value)`.
    FieldInit,
}

#[derive(Debug, Clone)]
pub(super) struct TypeAlias {
    pub(super) name: String,
    pub(super) namespace: String,
    pub(super) target: String,
}

#[derive(Debug, Clone)]
pub(super) struct UsingDirective {
    pub(super) namespace: String,
    pub(super) enclosing_ns: String,
}

#[derive(Debug, Clone)]
pub(super) struct UsingAlias {
    pub(super) short_name: String,
    pub(super) target_qualified: String,
    pub(super) enclosing_ns: String,
}

#[derive(Debug, Clone)]
pub(super) struct ExtractedDecl {
    pub(super) name: String,
    pub(super) short_name: String,
    pub(super) namespace: String,
    pub(super) owner_class: Option<String>,
    pub(super) kind: ItemKind,
    pub(super) linkage: Linkage,
    pub(super) is_definition: bool,
    pub(super) is_member: bool,
    pub(super) is_unscoped_enum_item: bool,
    pub(super) is_data_member_fn_ptr: bool,
    pub(super) line: u32,
    pub(super) signature: Option<String>,
    pub(super) min_arity: usize,
    pub(super) max_arity: usize,
    pub(super) variadic: bool,
    /// True for a `typedef struct Foo Foo;` duplicate alias whose name equals tag.
    pub(super) suppress_emit: bool,
}

#[derive(Debug, Clone)]
pub(super) struct ExtractedRef {
    pub(super) line: u32,
    pub(super) kind: RefKind,
    pub(super) name: String,
    pub(super) namespace_ctx: String,
    pub(super) enclosing_class: Option<String>,
    pub(super) receiver_type: Option<String>,
    pub(super) call_arity: Option<usize>,
    pub(super) global_qualified: bool,
    pub(super) local_using_ns: Vec<String>,
    pub(super) local_using_aliases: Vec<(String, String)>,
}

#[derive(Debug, Clone)]
pub(super) struct ExtractedSig {
    pub(super) line: u32,
    pub(super) name: String,
    pub(super) arity: usize,
    pub(super) booleans: usize,
    pub(super) owner_decl: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct UncertainFn {
    pub(super) name: String,
    pub(super) linkage: Linkage,
    /// Canonical signature for C++ overload matching; `None` acts as a wildcard
    /// (used for C linkage and recovered parse-error nodes).
    pub(super) signature: Option<String>,
}

#[derive(Debug, Clone)]
pub(super) struct ExtractedFile {
    pub(super) has_error: bool,
    pub(super) uncertain_functions: BTreeSet<UncertainFn>,
    pub(super) decls: Vec<ExtractedDecl>,
    pub(super) refs: Vec<ExtractedRef>,
    pub(super) signatures: Vec<ExtractedSig>,
    pub(super) using_namespaces: Vec<UsingDirective>,
    pub(super) using_aliases: Vec<UsingAlias>,
    pub(super) type_aliases: Vec<TypeAlias>,
    pub(super) macro_names: BTreeSet<String>,
    pub(super) includes: Vec<IncludeRef>,
}
