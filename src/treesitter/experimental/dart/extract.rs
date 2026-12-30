use std::collections::{HashMap, HashSet};

use tree_sitter::{Node, Tree};

use crate::model::ItemKind;

#[derive(Debug, Clone)]
pub(super) enum Combinator {
    Show(HashSet<String>),
    Hide(HashSet<String>),
}

impl Combinator {
    pub(super) fn allows(&self, name: &str) -> bool {
        match self {
            Combinator::Show(names) => names.contains(name),
            Combinator::Hide(names) => !names.contains(name),
        }
    }
}

#[derive(Debug, Clone)]
pub(super) struct Directive {
    pub uri: String,
    pub conditional: bool,
    pub conditional_uris: Vec<String>,
    pub alias: Option<String>,
    pub combinators: Vec<Combinator>,
    pub line: u32,
}

#[derive(Debug, Clone)]
pub(super) enum PartOf {
    Uri { uri: String, line: u32 },
    Name { name: String, line: u32 },
}

#[derive(Debug, Clone)]
pub(super) struct Decl {
    pub name: String,
    pub line: u32,
    pub kind: ItemKind,
    /// True for getters/setters so a matching pair in one library isn't marked ambiguous.
    pub is_accessor: bool,
    /// True when the declaration is a type container whose static/enum members may be qualified.
    pub is_type: bool,
    /// Known member declarations keyed by bare member name (for `Class::member`).
    pub members: Vec<MemberDecl>,
}

#[derive(Debug, Clone)]
pub(super) struct MemberDecl {
    pub name: String,
    pub qualified_name: String,
    pub line: u32,
    pub kind: ItemKind,
    pub is_accessor: bool,
    pub is_static: bool,
    pub is_constructor: bool,
}

#[derive(Debug, Clone)]
pub(super) struct SignatureDecl {
    pub name: String,
    pub line: u32,
    pub arity: usize,
    pub booleans: usize,
}

#[derive(Debug, Default)]
pub(super) struct FileExtraction {
    pub library_name: Option<String>,
    pub is_augment_library: bool,
    pub part_of: Option<PartOf>,
    pub parts: Vec<(String, u32)>,
    pub imports: Vec<Directive>,
    pub exports: Vec<Directive>,
    pub decls: Vec<Decl>,
    /// Non-constructor member names of unnamed `extension on ...` blocks, keyed by `start_byte()`.
    pub unnamed_ext_members: HashMap<usize, HashSet<String>>,
    pub signatures: Vec<SignatureDecl>,
    pub parse_error_line: Option<u32>,
}

pub(super) fn line_of(node: Node<'_>) -> u32 {
    node.start_position().row as u32 + 1
}

pub(super) fn node_text<'a>(node: Node<'_>, source: &'a str) -> &'a str {
    node.utf8_text(source.as_bytes()).unwrap_or_default()
}

pub(super) fn is_comment_or_error(node: Node<'_>) -> bool {
    node.is_error() || node.is_missing() || is_comment(node)
}

fn is_comment(node: Node<'_>) -> bool {
    matches!(node.kind(), "comment" | "documentation_comment")
}

pub(super) fn extract_file(tree: &Tree, source: &str) -> FileExtraction {
    let mut extractor = Extractor::new(source);
    extractor.extract_root(tree.root_node());
    extractor.finish()
}

struct Extractor<'a> {
    source: &'a str,
    out: FileExtraction,
}

impl<'a> Extractor<'a> {
    fn new(source: &'a str) -> Self {
        Self {
            source,
            out: FileExtraction::default(),
        }
    }

    fn finish(self) -> FileExtraction {
        self.out
    }

    fn text(&self, node: Node<'_>) -> &'a str {
        node_text(node, self.source)
    }

    fn extract_root(&mut self, root: Node<'_>) {
        if root.has_error() {
            self.out.parse_error_line = find_first_error_line(root);
        }

        let mut cursor = root.walk();
        for child in root.named_children(&mut cursor) {
            if is_comment_or_error(child) {
                continue;
            }
            match child.kind() {
                "library_name" => self.extract_library_name(child),
                "import_or_export" => {
                    let mut inner = child.walk();
                    for sub in child.named_children(&mut inner) {
                        match sub.kind() {
                            "library_import" => {
                                if let Some(dir) = self.extract_import(sub) {
                                    self.out.imports.push(dir);
                                }
                            }
                            "library_export" => {
                                if let Some(dir) = self.extract_export(sub) {
                                    self.out.exports.push(dir);
                                }
                            }
                            _ => {}
                        }
                    }
                }
                "part_directive" => {
                    if let Some(uri_node) = child.child_by_field_name("uri")
                        && let Some(uri) = self.extract_uri(uri_node)
                    {
                        self.out.parts.push((uri, line_of(child)));
                    }
                }
                "part_of_directive" => self.extract_part_of(child),
                "class_declaration"
                | "mixin_declaration"
                | "enum_declaration"
                | "extension_type_declaration" => self.extract_type_container(child),
                "extension_declaration" => self.extract_extension(child),
                "type_alias" => self.extract_type_alias(child),
                "function_declaration" | "external_function_declaration" => {
                    self.extract_top_function(child, false);
                }
                "getter_declaration"
                | "external_getter_declaration"
                | "setter_declaration"
                | "external_setter_declaration" => {
                    self.extract_top_function(child, true);
                }
                "top_level_variable_declaration" => self.extract_top_variables(child),
                "external_variable_declaration" => self.extract_external_variables(child),
                _ => {}
            }
        }
    }

    fn extract_library_name(&mut self, node: Node<'_>) {
        if has_keyword(node, "augment") {
            self.out.is_augment_library = true;
            return;
        }
        let mut cursor = node.walk();
        for child in node.named_children(&mut cursor) {
            if child.kind() == "dotted_identifier_list" {
                self.out.library_name = Some(self.dotted_name(child));
                return;
            }
        }
    }

    fn extract_part_of(&mut self, node: Node<'_>) {
        let mut cursor = node.walk();
        for child in node.named_children(&mut cursor) {
            match child.kind() {
                "uri" => {
                    if let Some(uri) = self.extract_uri(child) {
                        self.out.part_of = Some(PartOf::Uri {
                            uri,
                            line: line_of(node),
                        });
                        return;
                    }
                }
                "dotted_identifier_list" => {
                    self.out.part_of = Some(PartOf::Name {
                        name: self.dotted_name(child),
                        line: line_of(node),
                    });
                    return;
                }
                _ => {}
            }
        }
    }

    fn dotted_name(&self, node: Node<'_>) -> String {
        let mut cursor = node.walk();
        let parts: Vec<&str> = node
            .named_children(&mut cursor)
            .filter(|ch| ch.kind() == "identifier")
            .map(|ch| self.text(ch))
            .collect();
        parts.join(".")
    }

    fn extract_import(&self, node: Node<'_>) -> Option<Directive> {
        let mut cursor = node.walk();
        let spec = node
            .named_children(&mut cursor)
            .find(|ch| ch.kind() == "import_specification")?;
        let uri_node = spec.child_by_field_name("uri")?;
        let (uri, conditional, conditional_uris) = self.extract_configurable_uri(uri_node)?;
        let alias = spec
            .child_by_field_name("alias")
            .map(|a| self.text(a).to_owned());
        let combinators = self.extract_combinators(spec);
        Some(Directive {
            uri,
            conditional,
            conditional_uris,
            alias,
            combinators,
            line: line_of(node),
        })
    }

    fn extract_export(&self, node: Node<'_>) -> Option<Directive> {
        let uri_node = node.child_by_field_name("uri")?;
        let (uri, conditional, conditional_uris) = self.extract_configurable_uri(uri_node)?;
        let combinators = self.extract_combinators(node);
        Some(Directive {
            uri,
            conditional,
            conditional_uris,
            alias: None,
            combinators,
            line: line_of(node),
        })
    }

    fn extract_configurable_uri(&self, node: Node<'_>) -> Option<(String, bool, Vec<String>)> {
        if node.kind() == "uri" {
            return self.extract_uri(node).map(|uri| (uri, false, Vec::new()));
        }
        if node.kind() != "configurable_uri" {
            return None;
        }
        let mut cursor = node.walk();
        let mut default_uri = None;
        let mut conditional = false;
        let mut conditional_uris = Vec::new();
        for child in node.named_children(&mut cursor) {
            match child.kind() {
                "uri" if default_uri.is_none() => {
                    default_uri = Some(self.extract_uri(child).unwrap_or_default());
                }
                "configuration_uri" => {
                    conditional = true;
                    let mut cc = child.walk();
                    let branch_uri = child
                        .named_children(&mut cc)
                        .find(|sub| sub.kind() == "uri")
                        .and_then(|uri_node| self.extract_uri(uri_node))
                        .unwrap_or_default();
                    conditional_uris.push(branch_uri);
                }
                _ => {}
            }
        }
        if conditional {
            Some((default_uri.unwrap_or_default(), true, conditional_uris))
        } else {
            default_uri
                .filter(|uri| !uri.is_empty())
                .map(|uri| (uri, false, Vec::new()))
        }
    }

    fn extract_uri(&self, uri_node: Node<'_>) -> Option<String> {
        if uri_node.has_error() || uri_node.is_missing() {
            return None;
        }
        let mut cursor = uri_node.walk();
        let lit = uri_node
            .named_children(&mut cursor)
            .find(|ch| ch.kind() == "string_literal")?;
        self.decode_static_string_literal(lit)
    }

    fn decode_static_string_literal(&self, lit: Node<'_>) -> Option<String> {
        if lit.has_error() || lit.is_missing() {
            return None;
        }
        let mut cursor = lit.walk();
        let parts: Vec<Node<'_>> = lit
            .named_children(&mut cursor)
            .filter(|ch| !is_comment(*ch))
            .collect();
        let [inner] = parts.as_slice() else {
            return None;
        };
        if inner.has_error() || inner.is_missing() {
            return None;
        }
        let kind = inner.kind();
        let is_raw = kind.starts_with("raw_string_literal_");
        if !is_raw && !kind.starts_with("string_literal_") {
            return None;
        }
        let quote_len = if kind.ends_with("_multiple") { 3 } else { 1 };
        if !is_raw {
            let mut inner_cursor = inner.walk();
            if inner
                .named_children(&mut inner_cursor)
                .any(|ch| ch.kind() == "template_substitution")
            {
                return None;
            }
        }
        let raw = self.text(*inner);
        let bytes = raw.as_bytes();
        let prefix_len = usize::from(is_raw);
        if is_raw && bytes.first() != Some(&b'r') {
            return None;
        }
        if bytes.len() < prefix_len + quote_len * 2 {
            return None;
        }
        let quote = bytes[prefix_len];
        if quote != b'\'' && quote != b'"' {
            return None;
        }
        if !bytes[prefix_len..prefix_len + quote_len]
            .iter()
            .all(|&b| b == quote)
            || !bytes[bytes.len() - quote_len..].iter().all(|&b| b == quote)
        {
            return None;
        }
        let body = &raw[prefix_len + quote_len..raw.len() - quote_len];
        if is_raw {
            return Some(body.to_owned());
        }
        unescape_dart_string(body)
    }

    fn extract_combinators(&self, node: Node<'_>) -> Vec<Combinator> {
        let mut out = Vec::new();
        let mut cursor = node.walk();
        for child in node.named_children(&mut cursor) {
            if child.kind() != "combinator" {
                continue;
            }
            let keyword = child.child(0).map(|tok| self.text(tok)).unwrap_or_default();
            let mut names = HashSet::new();
            let mut ic = child.walk();
            for id in child.named_children(&mut ic) {
                if id.kind() == "identifier" {
                    names.insert(self.text(id).to_owned());
                }
            }
            match keyword {
                "show" => out.push(Combinator::Show(names)),
                "hide" => out.push(Combinator::Hide(names)),
                _ => {}
            }
        }
        out
    }

    fn container_name(&self, node: Node<'_>) -> Option<(String, u32)> {
        let name_node = node.child_by_field_name("name")?;
        if name_node.kind() == "extension_type_name" {
            let mut cursor = name_node.walk();
            let id = name_node
                .named_children(&mut cursor)
                .find(|ch| ch.kind() == "identifier")?;
            return Some((self.text(id).to_owned(), line_of(id)));
        }
        Some((self.text(name_node).to_owned(), line_of(name_node)))
    }

    fn extract_type_container(&mut self, node: Node<'_>) {
        let Some((name, line)) = self.container_name(node) else {
            return;
        };
        let mut member_ext =
            MemberExtractor::new(self.source, Some(&name), &mut self.out.signatures);

        if let Some(rep) = node.child_by_field_name("representation") {
            member_ext.record_representation(rep);
        }
        if let Some(body) = node.child_by_field_name("body") {
            member_ext.collect_bool_fields(body);
            member_ext.extract_body(body);
        }

        // Primary constructor on class/enum header (Dart 3.13).
        let mut cursor = node.walk();
        for child in node.named_children(&mut cursor) {
            if child.kind() == "primary_constructor" {
                member_ext.record_primary_constructor(child);
            }
        }

        let members = member_ext.into_members();
        self.out.decls.push(Decl {
            name,
            line,
            kind: ItemKind::Type,
            is_accessor: false,
            is_type: true,
            members,
        });
    }

    fn extract_extension(&mut self, node: Node<'_>) {
        let ext_name = self.container_name(node);
        let owner = ext_name.as_ref().map(|(n, _)| n.as_str());
        let mut member_ext = MemberExtractor::new(self.source, owner, &mut self.out.signatures);
        if let Some(body) = node.child_by_field_name("body") {
            member_ext.extract_body(body);
        }
        let members = member_ext.into_members();
        if let Some((name, line)) = ext_name {
            self.out.decls.push(Decl {
                name,
                line,
                kind: ItemKind::Type,
                is_accessor: false,
                is_type: true,
                members,
            });
        } else {
            let names: HashSet<String> = members
                .into_iter()
                .filter(|m| !m.is_constructor)
                .map(|m| m.name)
                .collect();
            self.out
                .unnamed_ext_members
                .insert(node.start_byte(), names);
        }
    }

    fn extract_type_alias(&mut self, node: Node<'_>) {
        let mut cursor = node.walk();
        if let Some(id) = node
            .named_children(&mut cursor)
            .find(|ch| ch.kind() == "type_identifier")
        {
            self.out.decls.push(Decl {
                name: self.text(id).to_owned(),
                line: line_of(id),
                kind: ItemKind::Type,
                is_accessor: false,
                is_type: true,
                members: Vec::new(),
            });
        }
    }

    fn extract_top_function(&mut self, node: Node<'_>, is_accessor: bool) {
        let Some(sig) = node.child_by_field_name("signature") else {
            return;
        };
        let Some(name_node) = sig.child_by_field_name("name") else {
            return;
        };
        let name = self.text(name_node).to_owned();
        let line = line_of(name_node);
        if !is_accessor && let Some(params) = sig.child_by_field_name("parameters") {
            let empty = HashSet::new();
            let (arity, booleans) = ParamCounter::new(self.source, &empty).count(params);
            self.out.signatures.push(SignatureDecl {
                name: name.clone(),
                line,
                arity,
                booleans,
            });
        }
        self.out.decls.push(Decl {
            name: name.clone(),
            line,
            kind: ItemKind::Function,
            is_accessor,
            is_type: false,
            members: Vec::new(),
        });
        if let Some(body) = node.child_by_field_name("body") {
            extract_local_signatures(body, Some(&name), self.source, &mut self.out.signatures);
        }
    }

    fn extract_top_variables(&mut self, node: Node<'_>) {
        let kind = if has_keyword(node, "const") {
            ItemKind::Constant
        } else {
            ItemKind::Field
        };
        for (name, line) in declaration_field_names(node, self.source) {
            self.out.decls.push(Decl {
                name,
                line,
                kind,
                is_accessor: false,
                is_type: false,
                members: Vec::new(),
            });
        }
    }

    fn extract_external_variables(&mut self, node: Node<'_>) {
        for (name, line) in declaration_field_names(node, self.source) {
            self.out.decls.push(Decl {
                name,
                line,
                kind: ItemKind::Field,
                is_accessor: false,
                is_type: false,
                members: Vec::new(),
            });
        }
    }
}

struct MemberExtractor<'src, 'ctx> {
    source: &'src str,
    owner: Option<&'src str>,
    bool_fields: HashSet<String>,
    members: Vec<MemberDecl>,
    signatures: &'ctx mut Vec<SignatureDecl>,
}

impl<'src, 'ctx> MemberExtractor<'src, 'ctx> {
    fn new(
        source: &'src str,
        owner: Option<&'src str>,
        signatures: &'ctx mut Vec<SignatureDecl>,
    ) -> Self {
        Self {
            source,
            owner,
            bool_fields: HashSet::new(),
            members: Vec::new(),
            signatures,
        }
    }

    fn into_members(self) -> Vec<MemberDecl> {
        self.members
    }

    fn text(&self, node: Node<'_>) -> &'src str {
        node_text(node, self.source)
    }

    fn record_representation(&mut self, rep: Node<'_>) {
        let rep_ty = rep.child_by_field_name("type");
        if let Some(rep_name_node) = rep.child_by_field_name("name") {
            let rep_name = self.text(rep_name_node).to_owned();
            if rep_ty.is_some_and(|t| is_bool_type(t, self.source)) {
                self.bool_fields.insert(rep_name.clone());
            }
            self.members.push(MemberDecl {
                qualified_name: qualify(self.owner, &rep_name),
                name: rep_name,
                line: line_of(rep_name_node),
                kind: ItemKind::Field,
                is_accessor: false,
                is_static: false,
                is_constructor: false,
            });
        }
    }

    fn collect_bool_fields(&mut self, body: Node<'_>) {
        let mut cursor = body.walk();
        for member in body.named_children(&mut cursor) {
            if member.kind() != "member_declaration" {
                continue;
            }
            let mut mc = member.walk();
            for sub in member.named_children(&mut mc) {
                if sub.kind() != "declaration" {
                    continue;
                }
                let Some(ty) = declaration_type(sub) else {
                    continue;
                };
                if !is_bool_type(ty, self.source) {
                    continue;
                }
                for (name, _) in declaration_field_names(sub, self.source) {
                    self.bool_fields.insert(name);
                }
            }
        }
    }

    fn extract_body(&mut self, body: Node<'_>) {
        let mut cursor = body.walk();
        for child in body.named_children(&mut cursor) {
            if is_comment_or_error(child) {
                continue;
            }
            match child.kind() {
                "enum_entry" => {
                    if let Some(name_node) = child.child_by_field_name("name") {
                        let name = self.text(name_node).to_owned();
                        self.members.push(MemberDecl {
                            qualified_name: qualify(self.owner, &name),
                            name,
                            line: line_of(name_node),
                            kind: ItemKind::Constant,
                            is_accessor: false,
                            is_static: true,
                            is_constructor: false,
                        });
                    }
                }
                "member_declaration" => {
                    let mut mc = child.walk();
                    for sub in child.named_children(&mut mc) {
                        match sub.kind() {
                            "method_declaration" => self.extract_method_declaration(sub),
                            "declaration" => self.extract_member_declaration(sub),
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
        }
    }

    fn extract_method_declaration(&mut self, node: Node<'_>) {
        let Some(msig) = node.child_by_field_name("signature") else {
            return;
        };
        let is_static = has_keyword(msig, "static");
        let body = node.child_by_field_name("body");
        let mut cursor = msig.walk();
        for child in msig.named_children(&mut cursor) {
            match child.kind() {
                "function_signature" => self.record_function_sig(child, is_static, body),
                "getter_signature" | "setter_signature" => {
                    self.record_accessor_sig(child, is_static);
                }
                "constructor_signature" | "factory_constructor_signature" => {
                    self.record_constructor_sig(child);
                }
                _ => {}
            }
        }
    }

    fn extract_member_declaration(&mut self, node: Node<'_>) {
        let is_static = has_keyword(node, "static");
        let is_const = has_keyword(node, "const");
        let mut cursor = node.walk();
        for child in node.named_children(&mut cursor) {
            match child.kind() {
                "function_signature" => self.record_function_sig(child, is_static, None),
                "getter_signature" | "setter_signature" => {
                    self.record_accessor_sig(child, is_static);
                }
                "constructor_signature"
                | "constant_constructor_signature"
                | "factory_constructor_signature"
                | "redirecting_factory_constructor_signature" => {
                    self.record_constructor_sig(child);
                }
                "static_final_declaration_list"
                | "initialized_identifier_list"
                | "identifier_list" => {
                    let kind = if is_static && is_const {
                        ItemKind::Constant
                    } else {
                        ItemKind::Field
                    };
                    for (name, line) in declaration_list_names(child, self.source) {
                        self.members.push(MemberDecl {
                            qualified_name: qualify(self.owner, &name),
                            name,
                            line,
                            kind,
                            is_accessor: false,
                            is_static,
                            is_constructor: false,
                        });
                    }
                }
                _ => {}
            }
        }
    }

    fn record_function_sig(&mut self, sig: Node<'_>, is_static: bool, body: Option<Node<'_>>) {
        if let Some(name_node) = sig.child_by_field_name("name") {
            let name = self.text(name_node).to_owned();
            let qualified = qualify(self.owner, &name);
            let line = line_of(name_node);
            if let Some(params) = sig.child_by_field_name("parameters") {
                let (arity, booleans) =
                    ParamCounter::new(self.source, &self.bool_fields).count(params);
                self.signatures.push(SignatureDecl {
                    name: qualified.clone(),
                    line,
                    arity,
                    booleans,
                });
            }
            self.members.push(MemberDecl {
                name,
                qualified_name: qualified.clone(),
                line,
                kind: ItemKind::Function,
                is_accessor: false,
                is_static,
                is_constructor: false,
            });
            if let Some(body) = body {
                extract_local_signatures(body, Some(&qualified), self.source, self.signatures);
            }
        }
    }

    fn record_accessor_sig(&mut self, sig: Node<'_>, is_static: bool) {
        if let Some(name_node) = sig.child_by_field_name("name") {
            let name = self.text(name_node).to_owned();
            self.members.push(MemberDecl {
                qualified_name: qualify(self.owner, &name),
                name,
                line: line_of(name_node),
                kind: ItemKind::Function,
                is_accessor: true,
                is_static,
                is_constructor: false,
            });
        }
    }

    fn record_constructor_sig(&mut self, sig: Node<'_>) {
        if let Some(ctor_name) = constructor_name(sig, self.source) {
            self.push_constructor(sig, ctor_name);
        }
    }

    fn record_primary_constructor(&mut self, ctor: Node<'_>) {
        if ctor.child_by_field_name("parameters").is_some() {
            let ctor_name = ctor
                .child_by_field_name("name")
                .map(|n| self.text(n))
                .unwrap_or("new")
                .to_owned();
            self.push_constructor(ctor, ctor_name);
        }
    }

    fn push_constructor(&mut self, node: Node<'_>, ctor_name: String) {
        let qualified = qualify(self.owner, &ctor_name);
        let line = line_of(node);
        if let Some(params) = node.child_by_field_name("parameters") {
            let (arity, booleans) = ParamCounter::new(self.source, &self.bool_fields).count(params);
            self.signatures.push(SignatureDecl {
                name: qualified.clone(),
                line,
                arity,
                booleans,
            });
        }
        self.members.push(MemberDecl {
            name: ctor_name,
            qualified_name: qualified,
            line,
            kind: ItemKind::Function,
            is_accessor: false,
            is_static: true,
            is_constructor: true,
        });
    }
}

/// Counts `(arity, positional_booleans)` in a Dart `formal_parameter_list`.
/// Named parameters inside `{ ... }` count toward `arity` and never toward `booleans`.
struct ParamCounter<'a> {
    source: &'a str,
    bool_fields: &'a HashSet<String>,
}

impl<'a> ParamCounter<'a> {
    fn new(source: &'a str, bool_fields: &'a HashSet<String>) -> Self {
        Self {
            source,
            bool_fields,
        }
    }

    fn count(&self, params: Node<'_>) -> (usize, usize) {
        let mut arity = 0usize;
        let mut booleans = 0usize;
        let mut cursor = params.walk();
        for child in params.named_children(&mut cursor) {
            if is_comment_or_error(child) {
                continue;
            }
            match child.kind() {
                "formal_parameter" => {
                    arity += 1;
                    if self.param_is_bool(child, None) {
                        booleans += 1;
                    }
                }
                "optional_formal_parameters" => {
                    let is_named = child.child(0).is_some_and(|tok| tok.kind() == "{");
                    let mut oc = child.walk();
                    let children: Vec<Node<'_>> = child.children(&mut oc).collect();
                    for (i, &item) in children.iter().enumerate() {
                        if item.kind() == "formal_parameter" {
                            let default_node = children
                                .iter()
                                .enumerate()
                                .skip(i + 1)
                                .find(|(_, n)| n.is_named() && !is_comment_or_error(**n))
                                .and_then(|(j, n)| {
                                    (child.field_name_for_child(j as u32) == Some("default_value"))
                                        .then_some(*n)
                                });
                            arity += 1;
                            if !is_named && self.param_is_bool(item, default_node) {
                                booleans += 1;
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        (arity, booleans)
    }

    fn param_is_bool(&self, param: Node<'_>, default_node: Option<Node<'_>>) -> bool {
        let mut cursor = param.walk();
        for child in param.named_children(&mut cursor) {
            match child.kind() {
                "type" => return is_bool_type(child, self.source),
                "field_formal_parameter" => {
                    let mut fc = child.walk();
                    if let Some(ty) = child.named_children(&mut fc).find(|n| n.kind() == "type") {
                        return is_bool_type(ty, self.source);
                    }
                    if let Some(name_node) = child.child_by_field_name("name")
                        && self.bool_fields.contains(node_text(name_node, self.source))
                    {
                        return true;
                    }
                    return is_bool_literal(default_node);
                }
                "super_formal_parameter" => {
                    let mut sc = child.walk();
                    if let Some(ty) = child.named_children(&mut sc).find(|n| n.kind() == "type") {
                        return is_bool_type(ty, self.source);
                    }
                    return is_bool_literal(default_node);
                }
                _ => {}
            }
        }
        is_bool_literal(default_node)
    }
}

fn find_first_error_line(root: Node<'_>) -> Option<u32> {
    let mut stack = vec![root];
    while let Some(node) = stack.pop() {
        if node.is_error() || node.is_missing() {
            return Some(line_of(node));
        }
        let mut cursor = node.walk();
        let children: Vec<_> = node.children(&mut cursor).collect();
        for child in children.into_iter().rev() {
            if child.has_error() || child.is_missing() {
                stack.push(child);
            }
        }
    }
    Some(1)
}

fn unescape_dart_string(body: &str) -> Option<String> {
    let mut out = String::with_capacity(body.len());
    let mut chars = body.chars();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            out.push(ch);
            continue;
        }
        let next = chars.next()?;
        match next {
            'n' => out.push('\n'),
            'r' => out.push('\r'),
            't' => out.push('\t'),
            'b' => out.push('\u{08}'),
            'f' => out.push('\u{0C}'),
            'v' => out.push('\u{0B}'),
            '\\' | '\'' | '"' | '$' => out.push(next),
            'x' => {
                let hex: String = chars.by_ref().take(2).collect();
                out.push(parse_hex_scalar(&hex, 2, 2)?);
            }
            'u' => {
                let peek = chars.clone().next()?;
                let (hex, min_len, max_len) = if peek == '{' {
                    chars.next();
                    let mut buf = String::new();
                    let mut closed = false;
                    for c in chars.by_ref() {
                        if c == '}' {
                            closed = true;
                            break;
                        }
                        buf.push(c);
                    }
                    if !closed {
                        return None;
                    }
                    (buf, 1, 6)
                } else {
                    (chars.by_ref().take(4).collect(), 4, 4)
                };
                out.push(parse_hex_scalar(&hex, min_len, max_len)?);
            }
            other => out.push(other),
        }
    }
    Some(out)
}

fn parse_hex_scalar(hex: &str, min_len: usize, max_len: usize) -> Option<char> {
    if !(min_len..=max_len).contains(&hex.len()) || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let code = u32::from_str_radix(hex, 16).ok()?;
    char::from_u32(code)
}

pub(super) fn has_keyword(node: Node<'_>, kw: &str) -> bool {
    let mut cursor = node.walk();
    node.children(&mut cursor)
        .any(|ch| !ch.is_named() && ch.kind() == kw)
}

fn constructor_name(node: Node<'_>, source: &str) -> Option<String> {
    let mut cursor = node.walk();
    let mut names = Vec::new();
    for (idx, child) in node.children(&mut cursor).enumerate() {
        if node.field_name_for_child(idx as u32) == Some("name") {
            let text = node_text(child, source);
            if text != "." {
                names.push(text);
            }
        }
    }
    if names.len() >= 2 {
        Some(names[1..].join("."))
    } else if names.len() == 1 {
        Some("new".to_owned())
    } else {
        None
    }
}

fn declaration_type(node: Node<'_>) -> Option<Node<'_>> {
    let mut cursor = node.walk();
    node.named_children(&mut cursor)
        .find(|ch| ch.kind() == "type")
}

fn declaration_field_names(node: Node<'_>, source: &str) -> Vec<(String, u32)> {
    let mut out = Vec::new();
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        if matches!(
            child.kind(),
            "static_final_declaration_list" | "initialized_identifier_list" | "identifier_list"
        ) {
            out.extend(declaration_list_names(child, source));
        }
    }
    out
}

fn declaration_list_names(list: Node<'_>, source: &str) -> Vec<(String, u32)> {
    let mut out = Vec::new();
    let mut cursor = list.walk();
    for item in list.named_children(&mut cursor) {
        match item.kind() {
            "static_final_declaration" | "initialized_identifier" => {
                if let Some(name_node) = item.child_by_field_name("name") {
                    out.push((node_text(name_node, source).to_owned(), line_of(name_node)));
                }
            }
            "identifier" => {
                out.push((node_text(item, source).to_owned(), line_of(item)));
            }
            _ => {}
        }
    }
    out
}

fn extract_local_signatures(
    root: Node<'_>,
    owner: Option<&str>,
    source: &str,
    signatures: &mut Vec<SignatureDecl>,
) {
    let empty = HashSet::new();
    let counter = ParamCounter::new(source, &empty);
    let mut stack = vec![(root, owner.map(str::to_owned))];
    while let Some((node, current_owner)) = stack.pop() {
        if is_comment_or_error(node) {
            continue;
        }
        let next_owner = if node.kind() == "local_function_declaration" {
            let mut cursor = node.walk();
            let sig = node
                .named_children(&mut cursor)
                .find(|ch| ch.kind() == "function_signature");
            if let Some(sig) = sig
                && let Some(name_node) = sig.child_by_field_name("name")
            {
                let name = node_text(name_node, source);
                let qualified = qualify(current_owner.as_deref(), name);
                if let Some(params) = sig.child_by_field_name("parameters") {
                    let (arity, booleans) = counter.count(params);
                    signatures.push(SignatureDecl {
                        name: qualified.clone(),
                        line: line_of(name_node),
                        arity,
                        booleans,
                    });
                }
                Some(qualified)
            } else {
                current_owner
            }
        } else {
            current_owner
        };
        let mut cursor = node.walk();
        let children: Vec<_> = node.named_children(&mut cursor).collect();
        for child in children.into_iter().rev() {
            stack.push((child, next_owner.clone()));
        }
    }
}

fn qualify(owner: Option<&str>, name: &str) -> String {
    match owner {
        Some(owner) => format!("{owner}::{name}"),
        None => name.to_owned(),
    }
}

fn is_bool_literal(node: Option<Node<'_>>) -> bool {
    node.is_some_and(|d| matches!(d.kind(), "true" | "false"))
}

pub(super) fn is_bool_type(ty: Node<'_>, source: &str) -> bool {
    let mut cursor = ty.walk();
    let named: Vec<Node<'_>> = ty
        .named_children(&mut cursor)
        .filter(|n| !is_comment_or_error(*n))
        .collect();
    named.len() == 1
        && named[0].kind() == "type_identifier"
        && node_text(named[0], source) == "bool"
}

#[cfg(test)]
mod tests {
    use tree_sitter::Parser;

    use super::*;

    fn parse(src: &str) -> Tree {
        let mut parser = Parser::new();
        parser
            .set_language(&tree_sitter_dart::LANGUAGE.into())
            .expect("dart language");
        parser.parse(src, None).expect("parse")
    }

    #[test]
    fn counts_positional_booleans_and_ignores_named_booleans() {
        let src = r#"
void positional(bool a, [bool? b = false, int c = 0, d = true]) {}
void named(bool a, {required bool b, bool c = false, bool? d}) {}
void non_bool(List<bool> a, bool Function() b, dynamic c) {}
class W {
  final bool flag;
  final bool? opt;
  final int count;
  const W(this.flag, this.opt, this.count, {bool hidden = true});
}
"#;
        let tree = parse(src);
        let ext = extract_file(&tree, src);
        let sig = |name: &str| {
            ext.signatures
                .iter()
                .find(|s| s.name == name)
                .map(|s| (s.arity, s.booleans))
        };
        assert_eq!(sig("positional"), Some((4, 3)));
        assert_eq!(sig("named"), Some((4, 1)));
        assert_eq!(sig("non_bool"), Some((3, 0)));
        assert_eq!(sig("W::new"), Some((4, 2)));
    }

    #[test]
    fn decodes_static_uris_and_rejects_interpolated_uris() {
        let src = r#"
import 'a.dart';
import r'b\c.dart';
import "d\/e.dart";
import 'foo_$bar.dart';
import 'foo_${bar}.dart';
import 'foo_\$bar.dart';
import r'raw_$bar.dart';
import '\x61\u0062\u{63}.dart';
import '''triple.dart''';
import r"""raw_triple.dart""";
import 'cond.dart' if (dart.library.io) 'cond_io.dart' as c show A hide B;
export 'exported.dart';
export 'exp_$bad.dart';
part 'part_a.dart';
part 'part_$bad.dart';
"#;
        let tree = parse(src);
        let ext = extract_file(&tree, src);
        let uris: Vec<&str> = ext.imports.iter().map(|i| i.uri.as_str()).collect();
        assert_eq!(
            uris,
            vec![
                "a.dart",
                r"b\c.dart",
                "d/e.dart",
                "foo_$bar.dart",
                r"raw_$bar.dart",
                "abc.dart",
                "triple.dart",
                "raw_triple.dart",
                "cond.dart",
            ]
        );
        assert!(!ext.imports[0].conditional);
        let cond = &ext.imports[8];
        assert!(cond.conditional);
        assert_eq!(cond.alias.as_deref(), Some("c"));
        assert_eq!(cond.combinators.len(), 2);
        assert_eq!(
            ext.exports
                .iter()
                .map(|e| e.uri.as_str())
                .collect::<Vec<_>>(),
            vec!["exported.dart"]
        );
        assert_eq!(
            ext.parts
                .iter()
                .map(|(u, _)| u.as_str())
                .collect::<Vec<_>>(),
            vec!["part_a.dart"]
        );
    }

    #[test]
    fn rejects_malformed_escape_sequences_in_uris() {
        assert_eq!(unescape_dart_string(r"\x4"), None);
        assert_eq!(unescape_dart_string(r"\u123"), None);
        assert_eq!(unescape_dart_string(r"\u{41"), None);
        assert_eq!(unescape_dart_string(r"\u{}"), None);
        assert_eq!(unescape_dart_string(r"\u{+1}"), None);
        assert_eq!(unescape_dart_string(r"\x-1"), None);
        assert_eq!(unescape_dart_string(r"\u{110000}"), None);
        assert_eq!(unescape_dart_string(r"\u{D800}"), None);
        assert_eq!(unescape_dart_string(r"ok\"), None);
        assert_eq!(
            unescape_dart_string(r"\u{41}\x42\u0043"),
            Some("ABC".to_owned())
        );
    }

    #[test]
    fn distinguishes_const_and_field_declarations() {
        let src = r#"
const int kMax = 5;
final name = 'hi';
class Config {
  static const flag = true;
  final int value = 1;
}
"#;
        let tree = parse(src);
        let ext = extract_file(&tree, src);
        assert_eq!(ext.decls[0].name, "kMax");
        assert_eq!(ext.decls[0].kind, ItemKind::Constant);
        assert_eq!(ext.decls[1].name, "name");
        assert_eq!(ext.decls[1].kind, ItemKind::Field);
        let cfg = &ext.decls[2];
        assert_eq!(cfg.members[0].qualified_name, "Config::flag");
        assert_eq!(cfg.members[0].kind, ItemKind::Constant);
        assert_eq!(cfg.members[1].qualified_name, "Config::value");
        assert_eq!(cfg.members[1].kind, ItemKind::Field);
    }
}
