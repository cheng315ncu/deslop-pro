//! AST extraction for C (`tree-sitter-c`) and C++ (`tree-sitter-cpp`).
//!
//! Uses separate pinned grammars, preserves exact byte offsets and line numbers
//! when handling balanced `#ifdef __cplusplus extern "C" { #endif` guards,
//! tracks linkage/namespaces/templates/locals, and never infers macro values
//! or function-pointer targets.

mod body;
mod guards;
mod syntax;

use std::collections::BTreeSet;

use tree_sitter::{Node, Parser, Tree};

use self::body::{BodyEnv, BodyReader, LocalVar};
use self::guards::{mask_cplusplus_extern_c, parse_include, top_level};
use self::syntax::{
    children, collect_template_param_name, compact_ws, declarator_name, declarator_receiver_type,
    function_declarator, has_token, is_const_or_constexpr, is_function_pointer_declarator, line,
    linkage_spec_kind, param_stats, qualified, simple_type_name, text,
};
use super::{
    ExtractedDecl, ExtractedFile, ExtractedSig, FileLang, IncludeRef, Linkage, Source, TypeAlias,
    UncertainFn, UsingAlias, UsingDirective,
};
use crate::model::ItemKind;

const ANON_NS: &str = "(anonymous namespace)";

pub(super) struct Parsers {
    c: Parser,
    cpp: Parser,
}

impl Parsers {
    pub(super) fn new() -> Result<Self, crate::Error> {
        let mut c = Parser::new();
        c.set_language(&tree_sitter_c::LANGUAGE.into())
            .map_err(|e| crate::Error::new(format!("failed to load C grammar: {e}")))?;
        let mut cpp = Parser::new();
        cpp.set_language(&tree_sitter_cpp::LANGUAGE.into())
            .map_err(|e| crate::Error::new(format!("failed to load C++ grammar: {e}")))?;
        Ok(Self { c, cpp })
    }

    fn parse(
        &mut self,
        file: &Source,
        lang: FileLang,
    ) -> Result<(Tree, Option<String>), crate::Error> {
        let source = file.text.as_str();
        let masked = mask_cplusplus_extern_c(source, lang == FileLang::Cpp);
        let text = masked.as_deref().unwrap_or(source);
        let parser = match lang {
            FileLang::C => &mut self.c,
            FileLang::Cpp => &mut self.cpp,
        };
        super::super::parse_checked(parser, &file.path, text).map(|tree| (tree, masked))
    }
}

pub(super) fn scan_includes(
    parsers: &mut Parsers,
    source: &Source,
    lang: FileLang,
) -> Result<Vec<IncludeRef>, crate::Error> {
    let (tree, masked) = parsers.parse(source, lang)?;
    let text = masked.as_deref().unwrap_or(&source.text);
    let mut out = Vec::new();
    collect_includes(top_level(tree.root_node(), text), text, false, &mut out);
    Ok(out)
}

fn collect_includes(
    nodes: Vec<Node<'_>>,
    source: &str,
    in_extern_c: bool,
    out: &mut Vec<IncludeRef>,
) {
    for node in nodes {
        match node.kind() {
            "preproc_include" => {
                if let Some((path, quoted)) = parse_include(node, source) {
                    out.push(IncludeRef {
                        path,
                        quoted,
                        in_extern_c,
                        resolved: None,
                    });
                }
            }
            "linkage_specification" => {
                let is_c = linkage_spec_kind(node, source) == Some(Linkage::ExternC);
                if let Some(body) = node.child_by_field_name("body") {
                    if body.kind() == "declaration_list" {
                        collect_includes(children(body), source, is_c, out);
                    } else {
                        collect_includes(vec![body], source, is_c, out);
                    }
                }
            }
            _ => {}
        }
    }
}

pub(super) fn extract_file(
    parsers: &mut Parsers,
    source: &Source,
    lang: FileLang,
) -> Result<ExtractedFile, crate::Error> {
    let mut out = ExtractedFile {
        has_error: false,
        uncertain_functions: BTreeSet::new(),
        decls: Vec::new(),
        refs: Vec::new(),
        signatures: Vec::new(),
        using_namespaces: Vec::new(),
        using_aliases: Vec::new(),
        type_aliases: Vec::new(),
        macro_names: BTreeSet::new(),
        includes: Vec::new(),
    };
    let (tree, masked) = parsers.parse(source, lang)?;
    let text = masked.as_deref().unwrap_or(&source.text);
    let root = tree.root_node();
    out.has_error = root.has_error();
    let base_linkage = match lang {
        FileLang::C => Linkage::ExternC,
        FileLang::Cpp => Linkage::ExternalCpp,
    };
    let mut reader = Reader {
        source: text,
        lang,
        out: &mut out,
        ns_stack: Vec::new(),
        anon_ns_depth: 0,
        linkage_stack: vec![base_linkage],
        template_params: Vec::new(),
        file_using_ns: Vec::new(),
        file_using_aliases: Vec::new(),
        static_funcs: BTreeSet::new(),
        static_vars: BTreeSet::new(),
    };
    let ctx = DeclContext {
        owner_class: None,
        in_class_body: false,
    };
    for node in top_level(root, text) {
        reader.declaration(node, ctx);
    }
    let static_funcs = reader.static_funcs;
    if out.has_error || text.contains('#') {
        out.uncertain_functions =
            unaccounted_definitions(root, text, lang, &out.decls, &static_funcs);
    }
    Ok(out)
}

/// Preprocessor branches, and sometimes parser recovery, hide a definition
/// from the top-level reader. Its body isn't evidence for an edge, but its
/// qualified name and linkage rule out selecting another platform's definition
/// as unique.
fn unaccounted_definitions(
    root: Node<'_>,
    source: &str,
    lang: FileLang,
    decls: &[ExtractedDecl],
    static_funcs: &BTreeSet<(String, Option<String>)>,
) -> BTreeSet<UncertainFn> {
    let known: BTreeSet<(u32, &str)> = decls
        .iter()
        .filter(|d| d.kind == ItemKind::Function && d.is_definition)
        .map(|d| (d.line, d.name.as_str()))
        .collect();
    let base_linkage = match lang {
        FileLang::C => Linkage::ExternC,
        FileLang::Cpp => Linkage::ExternalCpp,
    };
    let mut walker = UncertainWalker {
        source,
        lang,
        known,
        static_funcs,
        ns_stack: Vec::new(),
        anon_ns_depth: 0,
        linkage_stack: vec![base_linkage],
        uncertain: BTreeSet::new(),
    };
    walker.walk(root, None);
    walker.uncertain
}

struct UncertainWalker<'s, 'a> {
    source: &'s str,
    lang: FileLang,
    known: BTreeSet<(u32, &'a str)>,
    static_funcs: &'a BTreeSet<(String, Option<String>)>,
    ns_stack: Vec<String>,
    anon_ns_depth: usize,
    linkage_stack: Vec<Linkage>,
    uncertain: BTreeSet<UncertainFn>,
}

impl UncertainWalker<'_, '_> {
    fn current_ns(&self) -> String {
        self.ns_stack.join("::")
    }

    fn walk(&mut self, node: Node<'_>, owner_class: Option<&str>) {
        match node.kind() {
            "function_definition" => self.record_if_unaccounted(node, owner_class),
            "namespace_definition" => {
                let name_node = node.child_by_field_name("name");
                let prev_len = self.ns_stack.len();
                let is_anon = name_node.is_none();
                if let Some(n) = name_node {
                    let raw = compact_ws(text(n, self.source));
                    for seg in raw.split("::").filter(|s| !s.is_empty()) {
                        self.ns_stack.push(seg.to_owned());
                    }
                } else {
                    self.ns_stack.push(ANON_NS.to_owned());
                    self.anon_ns_depth += 1;
                }
                if let Some(body) = node.child_by_field_name("body") {
                    self.walk(body, None);
                }
                if is_anon {
                    self.anon_ns_depth -= 1;
                }
                self.ns_stack.truncate(prev_len);
            }
            "linkage_specification" => {
                let pushed = linkage_spec_kind(node, self.source);
                if let Some(link) = pushed {
                    self.linkage_stack.push(link);
                }
                if let Some(body) = node.child_by_field_name("body") {
                    self.walk(body, owner_class);
                }
                if pushed.is_some() {
                    self.linkage_stack.pop();
                }
            }
            "class_specifier" | "struct_specifier" | "union_specifier" => {
                let Some(body) = node.child_by_field_name("body") else {
                    return;
                };
                if let Some(name_node) = node.child_by_field_name("name") {
                    let raw = compact_ws(text(name_node, self.source));
                    let ns = self.current_ns();
                    let full =
                        owner_class.map_or_else(|| qualified(&ns, &raw), |c| qualified(c, &raw));
                    self.walk(body, Some(&full));
                } else if owner_class.is_some() {
                    self.walk(body, owner_class);
                }
            }
            "declaration" => {
                if let Some(ty) = node.child_by_field_name("type")
                    && matches!(
                        ty.kind(),
                        "class_specifier" | "struct_specifier" | "union_specifier"
                    )
                    && ty.child_by_field_name("body").is_some()
                {
                    self.walk(ty, owner_class);
                }
            }
            "template_declaration" => {
                for child in children(node) {
                    if child.kind() != "template_parameter_list"
                        && child.kind() != "requires_clause"
                    {
                        self.walk(child, owner_class);
                    }
                }
            }
            "preproc_if" | "preproc_ifdef" | "preproc_elif" | "preproc_elifdef"
            | "preproc_else" => {
                let cond = node.child_by_field_name("condition");
                let name = node.child_by_field_name("name");
                for child in children(node) {
                    if Some(child) != cond && Some(child) != name {
                        self.walk(child, owner_class);
                    }
                }
            }
            "translation_unit" | "declaration_list" | "field_declaration_list" | "ERROR" => {
                for child in children(node) {
                    self.walk(child, owner_class);
                }
            }
            _ => {}
        }
    }

    fn record_if_unaccounted(&mut self, node: Node<'_>, owner_class: Option<&str>) {
        if self.anon_ns_depth > 0
            || children(node)
                .into_iter()
                .any(|c| c.kind() == "delete_method_clause")
        {
            return;
        }
        let Some(decl) = node.child_by_field_name("declarator") else {
            return;
        };
        let Some(fn_decl) = function_declarator(decl) else {
            return;
        };
        let Some(name_node) = declarator_name(fn_decl) else {
            return;
        };
        let bare = compact_ws(text(name_node, self.source));
        let bare_clean = bare.trim_start_matches("::");
        let ns = self.current_ns();
        let (full, is_member) = if let Some(c) = owner_class {
            (qualified(c, bare_clean), true)
        } else if bare_clean.contains("::") {
            (qualified(&ns, bare_clean), true)
        } else {
            (qualified(&ns, bare_clean), false)
        };
        if self.known.contains(&(line(node), full.as_str())) {
            return;
        }
        let is_static = has_token(node, self.source, "storage_class_specifier", "static");
        if !is_member && is_static {
            return;
        }
        let signature = if self.lang == FileLang::Cpp && !fn_decl.has_error() && !node.has_error() {
            Some(param_stats(fn_decl, self.source).signature)
        } else {
            None
        };
        if !is_member {
            let static_key = (
                full.clone(),
                (self.lang == FileLang::Cpp)
                    .then(|| signature.clone())
                    .flatten(),
            );
            if self.static_funcs.contains(&static_key) {
                return;
            }
            if self.lang == FileLang::Cpp
                && signature.is_none()
                && self.static_funcs.iter().any(|(n, _)| n == &full)
            {
                return;
            }
        }
        let linkage = if is_member {
            Linkage::ExternalCpp
        } else {
            *self.linkage_stack.last().unwrap_or(&Linkage::ExternalCpp)
        };
        self.uncertain.insert(UncertainFn {
            name: full,
            linkage,
            signature,
        });
    }
}

#[derive(Clone, Copy)]
struct DeclContext<'a> {
    owner_class: Option<&'a str>,
    in_class_body: bool,
}

#[derive(Clone, Copy)]
struct DeclSpecifiers {
    is_static: bool,
    is_extern: bool,
    is_inline: bool,
    is_const: bool,
}

struct Reader<'s, 'o> {
    source: &'s str,
    lang: FileLang,
    out: &'o mut ExtractedFile,
    ns_stack: Vec<String>,
    anon_ns_depth: usize,
    linkage_stack: Vec<Linkage>,
    template_params: Vec<String>,
    file_using_ns: Vec<String>,
    file_using_aliases: Vec<(String, String)>,
    static_funcs: BTreeSet<(String, Option<String>)>,
    static_vars: BTreeSet<String>,
}

impl Reader<'_, '_> {
    fn current_ns(&self) -> String {
        self.ns_stack.join("::")
    }

    fn current_linkage(&self, is_static: bool, is_const_var: bool) -> Linkage {
        if is_static || self.anon_ns_depth > 0 {
            return Linkage::Internal;
        }
        if self.lang == FileLang::Cpp
            && is_const_var
            && *self.linkage_stack.last().unwrap_or(&Linkage::ExternalCpp) != Linkage::ExternC
        {
            return Linkage::Internal;
        }
        *self.linkage_stack.last().unwrap_or(&Linkage::ExternalCpp)
    }

    fn emit_type_refs(&mut self, node: Node<'_>, owner_class: Option<&str>) {
        let ns = self.current_ns();
        let env = BodyEnv {
            source: self.source,
            namespace_ctx: &ns,
            enclosing_class: owner_class,
            template_params: &self.template_params,
            using_ns: &self.file_using_ns,
            using_aliases: &self.file_using_aliases,
        };
        let mut br = BodyReader::new(self.out, env, &[]);
        br.emit_type_refs(node);
    }

    fn walk_body(
        &mut self,
        owner_class: Option<&str>,
        params: &[LocalVar],
        walk: impl FnOnce(&mut BodyReader<'_, '_, '_>),
    ) {
        let ns = self.current_ns();
        let env = BodyEnv {
            source: self.source,
            namespace_ctx: &ns,
            enclosing_class: owner_class,
            template_params: &self.template_params,
            using_ns: &self.file_using_ns,
            using_aliases: &self.file_using_aliases,
        };
        let mut br = BodyReader::new(self.out, env, params);
        walk(&mut br);
    }

    fn declaration(&mut self, node: Node<'_>, ctx: DeclContext<'_>) {
        match node.kind() {
            "preproc_include" => {
                let in_extern_c =
                    *self.linkage_stack.last().unwrap_or(&Linkage::ExternalCpp) == Linkage::ExternC;
                if let Some((path, quoted)) = parse_include(node, self.source) {
                    self.out.includes.push(IncludeRef {
                        path,
                        quoted,
                        in_extern_c,
                        resolved: None,
                    });
                }
            }
            "preproc_def" | "preproc_function_def" => {
                if let Some(name) = node.child_by_field_name("name") {
                    self.out
                        .macro_names
                        .insert(text(name, self.source).to_owned());
                }
            }
            "linkage_specification" => {
                let pushed = linkage_spec_kind(node, self.source);
                if let Some(link) = pushed {
                    self.linkage_stack.push(link);
                }
                if let Some(body) = node.child_by_field_name("body") {
                    if body.kind() == "declaration_list" {
                        for child in children(body) {
                            self.declaration(child, ctx);
                        }
                    } else {
                        self.declaration(body, ctx);
                    }
                }
                if pushed.is_some() {
                    self.linkage_stack.pop();
                }
            }
            "namespace_definition" => self.namespace_definition(node),
            "using_declaration" => self.handle_using(node),
            "template_declaration" => {
                let prev_t = self.template_params.len();
                if let Some(params) = node.child_by_field_name("parameters") {
                    for p in children(params) {
                        if let Some(name) = collect_template_param_name(p, self.source) {
                            self.template_params.push(name);
                        }
                    }
                }
                for child in children(node) {
                    if child.kind() != "template_parameter_list"
                        && child.kind() != "requires_clause"
                    {
                        self.declaration(child, ctx);
                    }
                }
                self.template_params.truncate(prev_t);
            }
            "class_specifier" | "struct_specifier" | "union_specifier" => {
                self.type_specifier(node, ctx, None);
            }
            "enum_specifier" => {
                self.enum_specifier(node, ctx.owner_class, None);
            }
            "type_definition" => self.type_definition(node, ctx.owner_class),
            "alias_declaration" => self.alias_declaration(node, ctx.owner_class),
            "friend_declaration"
            | "static_assert_declaration"
            | "access_specifier"
            | "template_instantiation"
            | "namespace_alias_definition" => {}
            "declaration" | "field_declaration" | "function_definition" => {
                self.decl_or_fn(node, ctx);
            }
            _ => {}
        }
    }

    fn namespace_definition(&mut self, node: Node<'_>) {
        let name_node = node.child_by_field_name("name");
        let prev_len = self.ns_stack.len();
        let prev_u = self.file_using_ns.len();
        let prev_a = self.file_using_aliases.len();
        let is_anon = name_node.is_none();
        if let Some(n) = name_node {
            let raw = compact_ws(text(n, self.source));
            for seg in raw.split("::").filter(|s| !s.is_empty()) {
                self.ns_stack.push(seg.to_owned());
            }
        } else {
            self.ns_stack.push(ANON_NS.to_owned());
            self.anon_ns_depth += 1;
        }
        let body_ctx = DeclContext {
            owner_class: None,
            in_class_body: false,
        };
        if let Some(body) = node.child_by_field_name("body") {
            for child in children(body) {
                self.declaration(child, body_ctx);
            }
        }
        if is_anon {
            self.anon_ns_depth -= 1;
        }
        let anon_ns_name = is_anon.then(|| self.current_ns());
        self.ns_stack.truncate(prev_len);
        self.file_using_ns.truncate(prev_u);
        self.file_using_aliases.truncate(prev_a);
        // C++ unnamed namespaces implicitly expose their members in the
        // enclosing namespace within the same translation unit only.
        if let Some(anon) = anon_ns_name {
            self.file_using_ns.push(anon);
        }
    }

    fn handle_using(&mut self, node: Node<'_>) {
        let is_directive = has_token(node, self.source, "namespace", "namespace");
        let target = children(node).into_iter().find(|n| {
            matches!(
                n.kind(),
                "identifier" | "namespace_identifier" | "qualified_identifier" | "type_identifier"
            )
        });
        let Some(target) = target else {
            return;
        };
        let raw = compact_ws(text(target, self.source));
        let clean = raw.trim_start_matches("::");
        if is_directive {
            self.file_using_ns.push(clean.to_owned());
            self.out.using_namespaces.push(UsingDirective {
                namespace: clean.to_owned(),
                enclosing_ns: self.current_ns(),
            });
        } else {
            let short = clean.rsplit("::").next().unwrap_or(clean);
            self.file_using_aliases
                .push((short.to_owned(), clean.to_owned()));
            self.out.using_aliases.push(UsingAlias {
                short_name: short.to_owned(),
                target_qualified: clean.to_owned(),
                enclosing_ns: self.current_ns(),
            });
        }
    }

    fn type_specifier(
        &mut self,
        node: Node<'_>,
        ctx: DeclContext<'_>,
        typedef_alias: Option<&str>,
    ) -> Option<String> {
        let name_node = node.child_by_field_name("name");
        let body = node.child_by_field_name("body");
        let Some(name_node) = name_node else {
            // Anonymous struct/union inside a typedef or class body.
            if let Some(body) = body {
                if let Some(alias) = typedef_alias {
                    let ns = self.current_ns();
                    let full = ctx
                        .owner_class
                        .map_or_else(|| qualified(&ns, alias), |c| qualified(c, alias));
                    let body_ctx = DeclContext {
                        owner_class: Some(&full),
                        in_class_body: true,
                    };
                    for child in children(body) {
                        self.declaration(child, body_ctx);
                    }
                    return Some(full);
                } else if ctx.owner_class.is_some() {
                    let body_ctx = DeclContext {
                        in_class_body: true,
                        ..ctx
                    };
                    for child in children(body) {
                        self.declaration(child, body_ctx);
                    }
                }
            }
            return None;
        };
        let raw_name = compact_ws(text(name_node, self.source));
        let short_name = raw_name.rsplit("::").next().unwrap_or(&raw_name).to_owned();
        let ns = self.current_ns();
        let full = ctx
            .owner_class
            .map_or_else(|| qualified(&ns, &raw_name), |c| qualified(c, &raw_name));
        let linkage = if ctx.owner_class.is_some() {
            Linkage::ExternalCpp
        } else {
            self.current_linkage(false, false)
        };
        self.out.decls.push(ExtractedDecl {
            name: full.clone(),
            short_name,
            namespace: ns,
            owner_class: ctx.owner_class.map(str::to_owned),
            kind: ItemKind::Type,
            linkage: if self.lang == FileLang::C {
                Linkage::ExternC
            } else {
                linkage
            },
            is_definition: body.is_some(),
            is_member: ctx.owner_class.is_some(),
            is_unscoped_enum_item: false,
            is_data_member_fn_ptr: false,
            line: line(node),
            signature: None,
            min_arity: 0,
            max_arity: 0,
            variadic: false,
            suppress_emit: false,
        });

        // Base classes are genuine type references.
        for child in children(node) {
            if child.kind() == "base_class_clause" {
                for base in children(child) {
                    if !matches!(
                        base.kind(),
                        "access_specifier" | "attribute_declaration" | "attribute_specifier"
                    ) {
                        self.emit_type_refs(base, ctx.owner_class);
                    }
                }
            }
        }

        if let Some(body) = body {
            let body_ctx = DeclContext {
                owner_class: Some(&full),
                in_class_body: true,
            };
            for child in children(body) {
                self.declaration(child, body_ctx);
            }
        }
        Some(full)
    }

    fn enum_specifier(
        &mut self,
        node: Node<'_>,
        owner_class: Option<&str>,
        typedef_alias: Option<&str>,
    ) -> Option<String> {
        let is_scoped = has_token(node, self.source, "class", "class")
            || has_token(node, self.source, "struct", "struct");
        let name_node = node.child_by_field_name("name");
        let body = node.child_by_field_name("body");
        let ns = self.current_ns();
        let enum_full = if let Some(n) = name_node {
            let raw_name = compact_ws(text(n, self.source));
            let short_name = raw_name.rsplit("::").next().unwrap_or(&raw_name).to_owned();
            let full =
                owner_class.map_or_else(|| qualified(&ns, &raw_name), |c| qualified(c, &raw_name));
            let linkage = if self.lang == FileLang::C {
                Linkage::ExternC
            } else {
                self.current_linkage(false, false)
            };
            self.out.decls.push(ExtractedDecl {
                name: full.clone(),
                short_name,
                namespace: ns.clone(),
                owner_class: owner_class.map(str::to_owned),
                kind: ItemKind::Type,
                linkage,
                is_definition: body.is_some(),
                is_member: owner_class.is_some(),
                is_unscoped_enum_item: false,
                is_data_member_fn_ptr: false,
                line: line(node),
                signature: None,
                min_arity: 0,
                max_arity: 0,
                variadic: false,
                suppress_emit: false,
            });
            Some(full)
        } else {
            typedef_alias.map(|alias| {
                owner_class.map_or_else(|| qualified(&ns, alias), |c| qualified(c, alias))
            })
        };

        if let Some(body) = body {
            for item in children(body) {
                if item.kind() != "enumerator" {
                    continue;
                }
                let Some(en_name_node) = item.child_by_field_name("name") else {
                    continue;
                };
                let en_short = text(en_name_node, self.source).to_owned();
                let en_full = if is_scoped {
                    if let Some(ref ef) = enum_full {
                        qualified(ef, &en_short)
                    } else {
                        qualified(&ns, &en_short)
                    }
                } else if let Some(c) = owner_class {
                    qualified(c, &en_short)
                } else {
                    qualified(&ns, &en_short)
                };
                let linkage = if self.lang == FileLang::C {
                    Linkage::ExternC
                } else {
                    self.current_linkage(false, false)
                };
                self.out.decls.push(ExtractedDecl {
                    name: en_full,
                    short_name: en_short,
                    namespace: ns.clone(),
                    owner_class: enum_full.clone(),
                    kind: ItemKind::Constant,
                    linkage,
                    is_definition: true,
                    is_member: is_scoped || owner_class.is_some(),
                    is_unscoped_enum_item: !is_scoped,
                    is_data_member_fn_ptr: false,
                    line: line(item),
                    signature: None,
                    min_arity: 0,
                    max_arity: 0,
                    variadic: false,
                    suppress_emit: false,
                });
                if let Some(val) = item.child_by_field_name("value") {
                    self.walk_body(owner_class, &[], |br| br.expr(val, None));
                }
            }
        }
        enum_full
    }

    fn type_definition(&mut self, node: Node<'_>, owner_class: Option<&str>) {
        let Some(ty_node) = node.child_by_field_name("type") else {
            return;
        };
        let mut cursor = node.walk();
        let declarators: Vec<Node<'_>> = node
            .children_by_field_name("declarator", &mut cursor)
            .collect();
        let first_alias = declarators
            .first()
            .and_then(|d| declarator_name(*d))
            .map(|n| text(n, self.source));
        let inline_name = match ty_node.kind() {
            "struct_specifier" | "class_specifier" | "union_specifier" => {
                if ty_node.child_by_field_name("body").is_some() {
                    let ctx = DeclContext {
                        owner_class,
                        in_class_body: false,
                    };
                    self.type_specifier(ty_node, ctx, first_alias)
                } else {
                    self.emit_type_refs(ty_node, owner_class);
                    simple_type_name(ty_node, self.source).map(|(n, _)| n)
                }
            }
            "enum_specifier" => {
                if ty_node.child_by_field_name("body").is_some() {
                    self.enum_specifier(ty_node, owner_class, first_alias)
                } else {
                    self.emit_type_refs(ty_node, owner_class);
                    simple_type_name(ty_node, self.source).map(|(n, _)| n)
                }
            }
            _ => {
                self.emit_type_refs(ty_node, owner_class);
                simple_type_name(ty_node, self.source).map(|(n, _)| n)
            }
        };

        let ns = self.current_ns();
        for d in declarators {
            let Some(name_node) = declarator_name(d) else {
                continue;
            };
            let short = text(name_node, self.source).to_owned();
            let full = owner_class.map_or_else(|| qualified(&ns, &short), |c| qualified(c, &short));
            let same_as_tag = inline_name.as_deref() == Some(full.as_str())
                || inline_name.as_deref() == Some(short.as_str());
            if !same_as_tag
                && let Some(ref target) = inline_name
                && !is_function_pointer_declarator(d)
            {
                self.out.type_aliases.push(TypeAlias {
                    name: full.clone(),
                    namespace: ns.clone(),
                    target: target.clone(),
                });
            }
            self.out.decls.push(ExtractedDecl {
                name: full,
                short_name: short,
                namespace: ns.clone(),
                owner_class: owner_class.map(str::to_owned),
                kind: ItemKind::Type,
                linkage: if self.lang == FileLang::C {
                    Linkage::ExternC
                } else {
                    self.current_linkage(false, false)
                },
                is_definition: true,
                is_member: owner_class.is_some(),
                is_unscoped_enum_item: false,
                is_data_member_fn_ptr: false,
                line: line(node),
                signature: None,
                min_arity: 0,
                max_arity: 0,
                variadic: false,
                suppress_emit: same_as_tag,
            });
        }
    }

    fn alias_declaration(&mut self, node: Node<'_>, owner_class: Option<&str>) {
        let Some(name_node) = node.child_by_field_name("name") else {
            return;
        };
        let short = text(name_node, self.source).to_owned();
        let ns = self.current_ns();
        let full = owner_class.map_or_else(|| qualified(&ns, &short), |c| qualified(c, &short));
        if let Some(ty) = node.child_by_field_name("type") {
            self.emit_type_refs(ty, owner_class);
            if let Some((target, _)) = simple_type_name(ty, self.source) {
                self.out.type_aliases.push(TypeAlias {
                    name: full.clone(),
                    namespace: ns.clone(),
                    target,
                });
            }
        }
        self.out.decls.push(ExtractedDecl {
            name: full,
            short_name: short,
            namespace: ns,
            owner_class: owner_class.map(str::to_owned),
            kind: ItemKind::Type,
            linkage: self.current_linkage(false, false),
            is_definition: true,
            is_member: owner_class.is_some(),
            is_unscoped_enum_item: false,
            is_data_member_fn_ptr: false,
            line: line(node),
            signature: None,
            min_arity: 0,
            max_arity: 0,
            variadic: false,
            suppress_emit: false,
        });
    }

    fn decl_or_fn(&mut self, node: Node<'_>, ctx: DeclContext<'_>) {
        let specs = DeclSpecifiers {
            is_static: has_token(node, self.source, "storage_class_specifier", "static"),
            is_extern: has_token(node, self.source, "storage_class_specifier", "extern"),
            is_inline: has_token(node, self.source, "storage_class_specifier", "inline"),
            is_const: is_const_or_constexpr(node, self.source),
        };
        if has_token(node, self.source, "storage_class_specifier", "typedef") {
            return;
        }

        let mut cursor = node.walk();
        let declarators: Vec<Node<'_>> = node
            .children_by_field_name("declarator", &mut cursor)
            .collect();

        // Handle inline struct/class/union/enum definition in `type` field (`struct Foo { ... } x;`).
        if let Some(ty) = node.child_by_field_name("type") {
            match ty.kind() {
                "class_specifier" | "struct_specifier" | "union_specifier"
                    if ty.child_by_field_name("body").is_some() =>
                {
                    self.type_specifier(ty, ctx, None);
                }
                "enum_specifier" if ty.child_by_field_name("body").is_some() => {
                    self.enum_specifier(ty, ctx.owner_class, None);
                }
                _ => {
                    // Emit type reference unless this is a standalone forward declaration `struct Foo;`.
                    if !declarators.is_empty() {
                        self.emit_type_refs(ty, ctx.owner_class);
                    }
                }
            }
        }

        for d in declarators {
            if let Some(fn_decl) = function_declarator(d) {
                self.function_item(node, fn_decl, ctx, specs);
            } else {
                self.value_or_field_item(node, d, ctx, specs);
            }
        }
    }

    fn resolve_decl_name(
        &self,
        name_node: Node<'_>,
        owner_class: Option<&str>,
    ) -> (String, String, String, Option<String>, bool) {
        let bare = compact_ws(text(name_node, self.source));
        let bare_clean = bare.trim_start_matches("::");
        let ns = self.current_ns();
        if let Some(c) = owner_class {
            let short = bare_clean.rsplit("::").next().unwrap_or(bare_clean);
            (
                qualified(c, bare_clean),
                short.to_owned(),
                ns,
                Some(c.to_owned()),
                true,
            )
        } else if let Some((_, short)) = bare_clean.rsplit_once("::") {
            let full = qualified(&ns, bare_clean);
            let owner = full.rsplit_once("::").map(|(p, _)| p.to_owned());
            (full, short.to_owned(), ns, owner, true)
        } else {
            (
                qualified(&ns, bare_clean),
                bare_clean.to_owned(),
                ns,
                None,
                false,
            )
        }
    }

    fn function_item(
        &mut self,
        node: Node<'_>,
        fn_decl: Node<'_>,
        ctx: DeclContext<'_>,
        specs: DeclSpecifiers,
    ) {
        let Some(name_node) = declarator_name(fn_decl) else {
            return;
        };
        let (full, short_name, body_ns, effective_owner, is_member) =
            self.resolve_decl_name(name_node, ctx.owner_class);

        let body = node.child_by_field_name("body");
        let is_deleted = children(node)
            .into_iter()
            .any(|c| c.kind() == "delete_method_clause");
        let is_definition = body.is_some() && !is_deleted;
        let stats = param_stats(fn_decl, self.source);
        let static_key = (
            full.clone(),
            (self.lang == FileLang::Cpp).then(|| stats.signature.clone()),
        );
        if !is_member && specs.is_static {
            self.static_funcs.insert(static_key.clone());
        }
        let linkage = if is_member {
            // Class members inherit linkage from their class (C++).
            if self.anon_ns_depth > 0 {
                Linkage::Internal
            } else {
                Linkage::ExternalCpp
            }
        } else {
            let prior_static = self.static_funcs.contains(&static_key);
            self.current_linkage(specs.is_static || prior_static, false)
        };
        let decl_idx = self.out.decls.len();
        self.out.decls.push(ExtractedDecl {
            name: full.clone(),
            short_name,
            namespace: body_ns,
            owner_class: effective_owner.clone(),
            kind: ItemKind::Function,
            linkage,
            is_definition,
            is_member,
            is_unscoped_enum_item: false,
            is_data_member_fn_ptr: false,
            line: line(node),
            signature: Some(stats.signature),
            min_arity: stats.min_arity,
            max_arity: stats.max_arity,
            variadic: stats.variadic,
            suppress_emit: false,
        });

        // Emit parameter type references and gather typed locals for body analysis.
        let mut params = Vec::new();
        if let Some(list) = fn_decl.child_by_field_name("parameters") {
            for param in children(list) {
                if !matches!(
                    param.kind(),
                    "parameter_declaration"
                        | "optional_parameter_declaration"
                        | "variadic_parameter_declaration"
                ) {
                    continue;
                }
                if let Some(ty) = param.child_by_field_name("type") {
                    self.emit_type_refs(ty, effective_owner.as_deref());
                }
                let pdecl = param.child_by_field_name("declarator");
                let pname = pdecl
                    .and_then(declarator_name)
                    .map(|n| text(n, self.source));
                let ptype = declarator_receiver_type(param, pdecl, self.source);
                let is_fn_ptr = pdecl.is_some_and(is_function_pointer_declarator);
                if let Some(name) = pname {
                    params.push(LocalVar {
                        name: name.to_owned(),
                        ty: if is_fn_ptr { None } else { ptype },
                    });
                }
            }
        }
        // Emit signature for non-deleted declarations (unlinked declarations are filtered in resolve.rs).
        if !is_deleted {
            self.out.signatures.push(ExtractedSig {
                line: line(node),
                name: full,
                arity: stats.max_arity,
                booleans: stats.booleans,
                owner_decl: Some(decl_idx),
            });
        }

        if let Some(body_node) = body {
            self.walk_body(effective_owner.as_deref(), &params, |br| {
                if let Some(init_list) = children(node)
                    .into_iter()
                    .find(|c| c.kind() == "field_initializer_list")
                {
                    for init in children(init_list) {
                        if init.kind() != "field_initializer" {
                            continue;
                        }
                        for ic in children(init) {
                            if ic.kind() == "field_identifier" {
                                br.push_field_init(ic);
                            } else if matches!(ic.kind(), "argument_list" | "initializer_list") {
                                for arg in children(ic) {
                                    br.expr(arg, None);
                                }
                            }
                        }
                    }
                }
                br.expr(body_node, None);
            });
        }
    }

    fn value_or_field_item(
        &mut self,
        node: Node<'_>,
        d: Node<'_>,
        ctx: DeclContext<'_>,
        specs: DeclSpecifiers,
    ) {
        let Some(name_node) = declarator_name(d) else {
            return;
        };
        let (full, short_name, ns, effective_owner, is_member) =
            self.resolve_decl_name(name_node, ctx.owner_class);

        let init_value = if d.kind() == "init_declarator" {
            d.child_by_field_name("value")
        } else {
            node.child_by_field_name("default_value")
        };
        let is_fn_ptr = is_function_pointer_declarator(d);
        let value_type = if is_fn_ptr {
            None
        } else {
            declarator_receiver_type(node, Some(d), self.source)
        };
        let kind = if (ctx.in_class_body && !(specs.is_static && specs.is_const))
            || (is_member && !specs.is_const)
        {
            ItemKind::Field
        } else {
            ItemKind::Constant
        };
        let is_definition = if ctx.in_class_body {
            // Static non-inline data member declared in class body needs out-of-line def unless initialized.
            !specs.is_static || specs.is_inline || init_value.is_some()
        } else {
            !specs.is_extern || init_value.is_some()
        };
        let prior_static = !is_member && self.static_vars.contains(&full);
        if !is_member && specs.is_static {
            self.static_vars.insert(full.clone());
        }
        let linkage = if self.anon_ns_depth > 0 || prior_static {
            Linkage::Internal
        } else if is_member {
            Linkage::ExternalCpp
        } else if specs.is_extern {
            *self.linkage_stack.last().unwrap_or(&Linkage::ExternalCpp)
        } else {
            self.current_linkage(specs.is_static, specs.is_const)
        };

        self.out.decls.push(ExtractedDecl {
            name: full,
            short_name,
            namespace: ns,
            owner_class: effective_owner.clone(),
            kind,
            linkage,
            is_definition,
            is_member,
            is_unscoped_enum_item: false,
            is_data_member_fn_ptr: is_fn_ptr,
            line: line(node),
            signature: None,
            min_arity: 0,
            max_arity: 0,
            variadic: false,
            suppress_emit: false,
        });

        if let Some(val) = init_value {
            self.walk_body(effective_owner.as_deref(), &[], |br| {
                br.expr(val, value_type.as_deref());
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boolean_param_and_function_pointer_detection_are_strict() {
        let mut p = Parsers::new().unwrap();
        let src = Source {
            path: "a.cpp".into(),
            text: "void f(bool a, const bool& b, bool* c, bool& d, void (*cb)(bool), int x = 0);\nint (*global_fp)(bool);\n".into(),
        };
        let unit = extract_file(&mut p, &src, FileLang::Cpp).unwrap();
        assert!(!unit.has_error);
        assert_eq!(unit.signatures.len(), 1);
        assert_eq!(unit.signatures[0].arity, 6);
        assert_eq!(unit.signatures[0].booleans, 2);
        let fp = unit.decls.iter().find(|d| d.name == "global_fp").unwrap();
        assert_eq!(fp.kind, ItemKind::Constant);
        assert!(fp.is_data_member_fn_ptr);
    }

    #[test]
    fn extern_c_and_anonymous_namespace_extern_keep_conservative_linkage() {
        let mut p = Parsers::new().unwrap();
        let src = Source {
            path: "mix.cpp".into(),
            text: concat!(
                "extern \"C\" { int c_api(int x); extern const int c_const; }\n",
                "const int cpp_const = 1;\n",
                "namespace { extern int hidden_var; int hidden_fn() { return hidden_var; } }\n",
                "struct S { void deleted(bool a, bool b, bool c) = delete; };\n",
            )
            .into(),
        };
        let unit = extract_file(&mut p, &src, FileLang::Cpp).unwrap();
        assert!(!unit.has_error);
        let by_name = |name: &str| unit.decls.iter().find(|d| d.name == name).unwrap();
        assert_eq!(by_name("c_api").linkage, Linkage::ExternC);
        assert_eq!(by_name("c_const").linkage, Linkage::ExternC);
        assert_eq!(by_name("cpp_const").linkage, Linkage::Internal);
        assert_eq!(
            by_name("(anonymous namespace)::hidden_var").linkage,
            Linkage::Internal
        );
        assert_eq!(
            by_name("(anonymous namespace)::hidden_fn").linkage,
            Linkage::Internal
        );
        assert!(!by_name("S::deleted").is_definition);
        assert!(unit.signatures.iter().all(|s| s.name != "S::deleted"));
    }

    #[test]
    fn static_prototype_keeps_internal_linkage_on_later_decl_and_def() {
        let mut p = Parsers::new().unwrap();
        let c_src = Source {
            path: "a.c".into(),
            text: concat!(
                "static int helper(void);\n",
                "int helper(void) { return 1; }\n",
                "static int shared;\n",
                "int shared = 2;\n",
                "static int ext_var;\n",
                "extern int ext_var;\n",
            )
            .into(),
        };
        let c_unit = extract_file(&mut p, &c_src, FileLang::C).unwrap();
        assert!(!c_unit.has_error);
        for d in &c_unit.decls {
            assert_eq!(
                d.linkage,
                Linkage::Internal,
                "expected internal for {}",
                d.name
            );
        }

        let cpp_src = Source {
            path: "a.cpp".into(),
            text: concat!(
                "static void overload(int x);\n",
                "void overload(int x) { (void)x; }\n",
                "void overload(double x) { (void)x; }\n",
                "static int svar;\n",
                "extern int svar;\n",
            )
            .into(),
        };
        let cpp_unit = extract_file(&mut p, &cpp_src, FileLang::Cpp).unwrap();
        assert!(!cpp_unit.has_error);
        let ov_int = cpp_unit
            .decls
            .iter()
            .find(|d| {
                d.name == "overload" && d.signature.as_deref() == Some("(int)") && d.is_definition
            })
            .unwrap();
        let ov_double = cpp_unit
            .decls
            .iter()
            .find(|d| d.name == "overload" && d.signature.as_deref() == Some("(double)"))
            .unwrap();
        let svar_ext = cpp_unit
            .decls
            .iter()
            .rev()
            .find(|d| d.name == "svar")
            .unwrap();
        assert_eq!(ov_int.linkage, Linkage::Internal);
        assert_eq!(ov_double.linkage, Linkage::ExternalCpp);
        assert_eq!(svar_ext.linkage, Linkage::Internal);
    }

    #[test]
    fn unaccounted_definitions_track_scope_linkage_and_skip_static() {
        let mut p = Parsers::new().unwrap();
        let cpp_src = Source {
            path: "plat.cpp".into(),
            text: concat!(
                "#if PLATFORM\n",
                "int stop() { return 0; }\n",
                "static int hidden() { return 0; }\n",
                "namespace ns { int scoped() { return 0; } }\n",
                "namespace { int anon() { return 0; } }\n",
                "extern \"C\" int c_stop() { return 0; }\n",
                "#endif\n",
            )
            .into(),
        };
        let cpp_unit = extract_file(&mut p, &cpp_src, FileLang::Cpp).unwrap();
        assert!(cpp_unit.uncertain_functions.contains(&UncertainFn {
            name: "stop".into(),
            linkage: Linkage::ExternalCpp,
            signature: Some("()".into()),
        }));
        assert!(cpp_unit.uncertain_functions.contains(&UncertainFn {
            name: "ns::scoped".into(),
            linkage: Linkage::ExternalCpp,
            signature: Some("()".into()),
        }));
        assert!(cpp_unit.uncertain_functions.contains(&UncertainFn {
            name: "c_stop".into(),
            linkage: Linkage::ExternC,
            signature: Some("()".into()),
        }));
        assert!(
            cpp_unit
                .uncertain_functions
                .iter()
                .all(|u| !u.name.ends_with("hidden") && !u.name.ends_with("anon")),
            "unexpected internal uncertain entries: {:?}",
            cpp_unit.uncertain_functions
        );

        let c_src = Source {
            path: "plat.c".into(),
            text: concat!(
                "static int prior_static(void);\n",
                "#if PLATFORM\n",
                "int prior_static(void) { return 0; }\n",
                "static int branch_static(void) { return 0; }\n",
                "int real_alt(void) { return 0; }\n",
                "#endif\n",
            )
            .into(),
        };
        let c_unit = extract_file(&mut p, &c_src, FileLang::C).unwrap();
        assert_eq!(
            c_unit.uncertain_functions,
            BTreeSet::from([UncertainFn {
                name: "real_alt".into(),
                linkage: Linkage::ExternC,
                signature: None,
            }])
        );
    }

    #[test]
    fn cpp20_generic_lambda_shadows_template_type_and_value_params() {
        let mut p = Parsers::new().unwrap();
        let src = Source {
            path: "lam.cpp".into(),
            text: concat!(
                "void f() {\n",
                "  auto a = []<typename T, int N>(T x) { T y = x; ::T g; return N; };\n",
                "  auto b = []<typename... Ts>(Ts... xs) { (void)sizeof...(xs); };\n",
                "  T after;\n",
                "  (void)a; (void)b; (void)after;\n",
                "}\n",
            )
            .into(),
        };
        let unit = extract_file(&mut p, &src, FileLang::Cpp).unwrap();
        assert!(!unit.has_error);
        assert!(
            unit.refs.iter().all(|r| r.name != "N" && r.name != "Ts"),
            "template params leaked as refs: {:?}",
            unit.refs
        );
        let t_refs: Vec<_> = unit.refs.iter().filter(|r| r.name == "T").collect();
        assert_eq!(
            t_refs.len(),
            2,
            "expected only ::T and post-lambda T: {t_refs:?}"
        );
        assert!(t_refs[0].global_qualified);
        assert!(!t_refs[1].global_qualified);
    }
}
