//! Expression, statement, and type-reference extraction for function bodies,
//! initializers, and declaration headers while shadowing local bindings and macros.

use tree_sitter::Node;

use super::super::{ExtractedFile, ExtractedRef, RefKind};
use super::syntax::{
    bound_names, children, collect_template_param_name, compact_ws, declarator_name,
    declarator_receiver_type, has_token, is_function_pointer_declarator, line, simple_type_name,
    text,
};

#[derive(Clone)]
pub(super) struct LocalVar {
    pub(super) name: String,
    pub(super) ty: Option<String>,
}

pub(super) struct BodyEnv<'a, 's> {
    pub(super) source: &'s str,
    pub(super) namespace_ctx: &'a str,
    pub(super) enclosing_class: Option<&'a str>,
    pub(super) template_params: &'a [String],
    pub(super) using_ns: &'a [String],
    pub(super) using_aliases: &'a [(String, String)],
}

pub(super) struct BodyReader<'a, 's, 'o> {
    out: &'o mut ExtractedFile,
    source: &'s str,
    namespace_ctx: &'a str,
    enclosing_class: Option<String>,
    template_params: Vec<String>,
    locals: Vec<LocalVar>,
    local_using_ns: Vec<String>,
    local_using_aliases: Vec<(String, String)>,
}

impl<'a, 's, 'o> BodyReader<'a, 's, 'o> {
    pub(super) fn new(
        out: &'o mut ExtractedFile,
        env: BodyEnv<'a, 's>,
        params: &[LocalVar],
    ) -> Self {
        Self {
            out,
            source: env.source,
            namespace_ctx: env.namespace_ctx,
            enclosing_class: env.enclosing_class.map(str::to_owned),
            template_params: env.template_params.to_vec(),
            locals: params.to_vec(),
            local_using_ns: env.using_ns.to_vec(),
            local_using_aliases: env.using_aliases.to_vec(),
        }
    }

    pub(super) fn emit_type_refs(&mut self, node: Node<'_>) {
        match node.kind() {
            "type_identifier" | "qualified_identifier" | "scoped_type_identifier" => {
                let raw = compact_ws(text(node, self.source));
                let global = raw.starts_with("::");
                let clean = raw.trim_start_matches("::");
                if clean.is_empty() || (!global && self.template_params.iter().any(|t| t == clean))
                {
                    return;
                }
                self.push_ref(
                    line(node),
                    RefKind::Type,
                    clean.to_owned(),
                    None,
                    None,
                    global,
                );
            }
            "template_type" => {
                if let Some(name) = node.child_by_field_name("name") {
                    self.emit_type_refs(name);
                }
                if let Some(args) = node.child_by_field_name("arguments") {
                    for arg in children(args) {
                        self.emit_type_refs(arg);
                    }
                }
            }
            "type_descriptor" => {
                if let Some(ty) = node.child_by_field_name("type") {
                    self.emit_type_refs(ty);
                }
            }
            "struct_specifier" | "class_specifier" | "union_specifier" | "enum_specifier" => {
                // Only references when there is NO body (an elaborated type use, not a forward decl).
                if node.child_by_field_name("body").is_none()
                    && let Some(name) = node.child_by_field_name("name")
                {
                    self.emit_type_refs(name);
                }
            }
            "primitive_type"
            | "sized_type_specifier"
            | "placeholder_type_specifier"
            | "comment" => {}
            _ => {
                for child in children(node) {
                    self.emit_type_refs(child);
                }
            }
        }
    }

    pub(super) fn push_field_init(&mut self, node: Node<'_>) {
        let name = text(node, self.source).to_owned();
        self.push_ref(
            line(node),
            RefKind::FieldInit,
            name,
            self.enclosing_class.clone(),
            None,
            false,
        );
    }

    fn lookup_local(&self, name: &str) -> Option<&LocalVar> {
        self.locals.iter().rev().find(|v| v.name == name)
    }

    fn is_macro(&self, name: &str) -> bool {
        self.out.macro_names.contains(name)
    }

    fn push_ref(
        &mut self,
        line: u32,
        kind: RefKind,
        name: String,
        receiver_type: Option<String>,
        call_arity: Option<usize>,
        global_qualified: bool,
    ) {
        self.out.refs.push(ExtractedRef {
            line,
            kind,
            name,
            namespace_ctx: self.namespace_ctx.to_owned(),
            enclosing_class: self.enclosing_class.clone(),
            receiver_type,
            call_arity,
            global_qualified,
            local_using_ns: self.local_using_ns.clone(),
            local_using_aliases: self.local_using_aliases.clone(),
        });
    }

    fn receiver_type_of(&self, node: Node<'_>) -> Option<String> {
        match node.kind() {
            "this" => self.enclosing_class.clone(),
            "parenthesized_expression" => children(node)
                .into_iter()
                .next()
                .and_then(|c| self.receiver_type_of(c)),
            "pointer_expression" => {
                let op = node.child_by_field_name("operator")?;
                if text(op, self.source) == "*" {
                    self.receiver_type_of(node.child_by_field_name("argument")?)
                } else {
                    None
                }
            }
            "identifier" => {
                let name = text(node, self.source);
                self.lookup_local(name).and_then(|v| v.ty.clone())
            }
            _ => None,
        }
    }

    pub(super) fn expr(&mut self, node: Node<'_>, init_type: Option<&str>) {
        match node.kind() {
            "comment"
            | "string_literal"
            | "raw_string_literal"
            | "char_literal"
            | "number_literal"
            | "true"
            | "false"
            | "null"
            | "nullptr"
            | "this"
            | "statement_identifier"
            | "ERROR" => {}
            k if k.starts_with("preproc_") => {}
            "goto_statement" | "labeled_statement" => {
                if node.kind() == "labeled_statement" {
                    for c in children(node) {
                        if c.kind() != "statement_identifier" {
                            self.expr(c, None);
                        }
                    }
                }
            }
            "using_declaration" => self.handle_local_using(node),
            "identifier" => {
                let name = text(node, self.source);
                if self.lookup_local(name).is_some() || self.is_macro(name) {
                    return;
                }
                let owned = name.to_owned();
                self.push_ref(line(node), RefKind::Value, owned, None, None, false);
            }
            "qualified_identifier" => {
                let raw = compact_ws(text(node, self.source));
                let global = raw.starts_with("::");
                let clean = raw.trim_start_matches("::");
                if !clean.is_empty() {
                    self.push_ref(
                        line(node),
                        RefKind::Value,
                        clean.to_owned(),
                        None,
                        None,
                        global,
                    );
                }
            }
            "template_function" => {
                if let Some(name) = node.child_by_field_name("name") {
                    self.expr(name, None);
                }
                if let Some(args) = node.child_by_field_name("arguments") {
                    for arg in children(args) {
                        self.emit_type_refs(arg);
                    }
                }
            }
            "call_expression" => self.call_expr(node),
            "field_expression" => self.field_expr(node, None, RefKind::Member),
            "initializer_pair" => {
                if let Some(ty) = init_type {
                    let mut cursor = node.walk();
                    for des in node.children_by_field_name("designator", &mut cursor) {
                        if des.kind() == "field_designator" {
                            for child in children(des) {
                                if child.kind() == "field_identifier" {
                                    let field_name = text(child, self.source).to_owned();
                                    self.push_ref(
                                        line(child),
                                        RefKind::Member,
                                        field_name,
                                        Some(ty.to_owned()),
                                        None,
                                        false,
                                    );
                                }
                            }
                        }
                    }
                }
                if let Some(val) = node.child_by_field_name("value") {
                    self.expr(val, None);
                }
            }
            "initializer_list" => {
                for c in children(node) {
                    self.expr(c, init_type);
                }
            }
            "compound_literal_expression" => {
                let ty = node.child_by_field_name("type").and_then(|t| {
                    self.emit_type_refs(t);
                    simple_type_name(t, self.source).map(|(n, _)| n)
                });
                if let Some(val) = node.child_by_field_name("value") {
                    self.expr(val, ty.as_deref());
                }
            }
            "sizeof_expression" => {
                if let Some(ty) = node.child_by_field_name("type") {
                    self.emit_type_refs(ty);
                }
                if let Some(val) = node.child_by_field_name("value") {
                    self.expr(val, None);
                }
            }
            "cast_expression" | "new_expression" => {
                if let Some(ty) = node.child_by_field_name("type") {
                    self.emit_type_refs(ty);
                }
                for c in children(node) {
                    if Some(c) != node.child_by_field_name("type") {
                        self.expr(c, None);
                    }
                }
            }
            "compound_statement" | "if_statement" | "switch_statement" | "for_statement"
            | "while_statement" | "do_statement" => {
                let start_l = self.locals.len();
                let start_u = self.local_using_ns.len();
                let start_a = self.local_using_aliases.len();
                for c in children(node) {
                    self.expr(c, None);
                }
                self.locals.truncate(start_l);
                self.local_using_ns.truncate(start_u);
                self.local_using_aliases.truncate(start_a);
            }
            "for_range_loop" => self.for_range_loop(node),
            "catch_clause" => self.catch_clause(node),
            "lambda_expression" => self.lambda_expr(node),
            "declaration" => self.local_declaration(node),
            _ => {
                for c in children(node) {
                    self.expr(c, None);
                }
            }
        }
    }

    fn handle_local_using(&mut self, node: Node<'_>) {
        let is_directive = has_token(node, self.source, "namespace", "namespace");
        let Some(target) = children(node).into_iter().find(|n| {
            matches!(
                n.kind(),
                "identifier" | "namespace_identifier" | "qualified_identifier" | "type_identifier"
            )
        }) else {
            return;
        };
        let raw = compact_ws(text(target, self.source));
        let clean = raw.trim_start_matches("::");
        if is_directive {
            self.local_using_ns.push(clean.to_owned());
        } else {
            let short = clean.rsplit("::").next().unwrap_or(clean);
            self.local_using_aliases
                .push((short.to_owned(), clean.to_owned()));
        }
    }

    fn call_expr(&mut self, node: Node<'_>) {
        let Some(callee) = node.child_by_field_name("function") else {
            return;
        };
        let args = node.child_by_field_name("arguments");
        let arity = args.map(|a| children(a).len());
        match callee.kind() {
            "identifier" => {
                let name = text(callee, self.source);
                if self.lookup_local(name).is_none() && !self.is_macro(name) {
                    let owned = name.to_owned();
                    self.push_ref(line(callee), RefKind::Call, owned, None, arity, false);
                }
            }
            "qualified_identifier" => {
                let raw = compact_ws(text(callee, self.source));
                let global = raw.starts_with("::");
                let clean = raw.trim_start_matches("::");
                if !clean.is_empty() {
                    self.push_ref(
                        line(callee),
                        RefKind::Call,
                        clean.to_owned(),
                        None,
                        arity,
                        global,
                    );
                }
            }
            "field_expression" => self.field_expr(callee, arity, RefKind::MemberCall),
            "template_function" => {
                if let Some(name) = callee.child_by_field_name("name") {
                    let raw = compact_ws(text(name, self.source));
                    let global = raw.starts_with("::");
                    let clean = raw.trim_start_matches("::");
                    if !clean.is_empty() && (global || self.lookup_local(clean).is_none()) {
                        self.push_ref(
                            line(callee),
                            RefKind::Call,
                            clean.to_owned(),
                            None,
                            arity,
                            global,
                        );
                    }
                }
                if let Some(targs) = callee.child_by_field_name("arguments") {
                    for arg in children(targs) {
                        self.emit_type_refs(arg);
                    }
                }
            }
            "parenthesized_expression" | "pointer_expression" => {
                // Function pointer invocation like `(*fp)(x)` — walk expression only, never infer target.
                self.expr(callee, None);
            }
            _ => self.expr(callee, None),
        }
        if let Some(args_node) = args {
            for arg in children(args_node) {
                self.expr(arg, None);
            }
        }
    }

    fn bind_param_node(&mut self, param: Node<'_>, skip_fn_ptr: bool) {
        if let Some(ty) = param.child_by_field_name("type") {
            self.emit_type_refs(ty);
        }
        if let Some(d) = param.child_by_field_name("declarator") {
            let ty = if skip_fn_ptr && is_function_pointer_declarator(d) {
                None
            } else {
                declarator_receiver_type(param, Some(d), self.source)
            };
            for name in bound_names(d, self.source) {
                self.locals.push(LocalVar {
                    name,
                    ty: ty.clone(),
                });
            }
        }
    }

    fn for_range_loop(&mut self, node: Node<'_>) {
        let start_l = self.locals.len();
        if let Some(init) = node.child_by_field_name("initializer") {
            self.expr(init, None);
        }
        if let Some(right) = node.child_by_field_name("right") {
            self.expr(right, None);
        }
        self.bind_param_node(node, false);
        if let Some(body) = node.child_by_field_name("body") {
            self.expr(body, None);
        }
        self.locals.truncate(start_l);
    }

    fn catch_clause(&mut self, node: Node<'_>) {
        let start_l = self.locals.len();
        if let Some(params) = node.child_by_field_name("parameters") {
            for p in children(params) {
                self.bind_param_node(p, false);
            }
        }
        if let Some(body) = node.child_by_field_name("body") {
            self.expr(body, None);
        }
        self.locals.truncate(start_l);
    }

    fn lambda_expr(&mut self, node: Node<'_>) {
        let start_l = self.locals.len();
        let start_t = self.template_params.len();
        if let Some(caps) = node.child_by_field_name("captures") {
            for cap in children(caps) {
                match cap.kind() {
                    "identifier" => self.expr(cap, None),
                    "lambda_capture_initializer" => {
                        if let Some(right) = cap.child_by_field_name("right") {
                            self.expr(right, None);
                        }
                        if let Some(left) = cap.child_by_field_name("left") {
                            let rty = cap
                                .child_by_field_name("right")
                                .and_then(|r| self.receiver_type_of(r));
                            let name = text(left, self.source).to_owned();
                            self.locals.push(LocalVar { name, ty: rty });
                        }
                    }
                    _ => {}
                }
            }
        }
        if let Some(tparams) = node.child_by_field_name("template_parameters").or_else(|| {
            children(node)
                .into_iter()
                .find(|c| c.kind() == "template_parameter_list")
        }) {
            for p in children(tparams) {
                if let Some(name) = collect_template_param_name(p, self.source) {
                    if matches!(
                        p.kind(),
                        "parameter_declaration" | "optional_parameter_declaration"
                    ) {
                        self.locals.push(LocalVar { name, ty: None });
                    } else {
                        self.template_params.push(name);
                    }
                }
            }
        }
        if let Some(params) = node
            .child_by_field_name("declarator")
            .and_then(|d| d.child_by_field_name("parameters"))
        {
            for p in children(params) {
                self.bind_param_node(p, true);
            }
        }
        if let Some(body) = node.child_by_field_name("body") {
            self.expr(body, None);
        }
        self.locals.truncate(start_l);
        self.template_params.truncate(start_t);
    }

    fn local_declaration(&mut self, node: Node<'_>) {
        if let Some(ty) = node.child_by_field_name("type") {
            self.emit_type_refs(ty);
        }
        let mut cursor = node.walk();
        let decls: Vec<Node<'_>> = node
            .children_by_field_name("declarator", &mut cursor)
            .collect();
        for d in decls {
            let local_ty = if is_function_pointer_declarator(d) {
                None
            } else {
                declarator_receiver_type(node, Some(d), self.source)
            };
            if let Some(val) = (d.kind() == "init_declarator")
                .then(|| d.child_by_field_name("value"))
                .flatten()
            {
                self.expr(val, local_ty.as_deref());
            }
            let names = bound_names(d, self.source);
            let single = names.len() == 1 && declarator_name(d).is_some();
            for name in names {
                self.locals.push(LocalVar {
                    name,
                    ty: if single { local_ty.clone() } else { None },
                });
            }
        }
    }

    fn field_expr(&mut self, node: Node<'_>, call_arity: Option<usize>, kind: RefKind) {
        let (Some(base), Some(field)) = (
            node.child_by_field_name("argument"),
            node.child_by_field_name("field"),
        ) else {
            return;
        };
        let recv_type = self.receiver_type_of(base);
        self.expr(base, None);
        if field.kind() == "field_identifier"
            && let Some(rt) = recv_type
        {
            let name = text(field, self.source).to_owned();
            self.push_ref(line(field), kind, name, Some(rt), call_arity, false);
        } else if field.kind() == "template_method"
            && let Some(rt) = recv_type
        {
            if let Some(name) = field.child_by_field_name("name") {
                let text_name = text(name, self.source).to_owned();
                self.push_ref(line(name), kind, text_name, Some(rt), call_arity, false);
            }
            if let Some(targs) = field.child_by_field_name("arguments") {
                for arg in children(targs) {
                    self.emit_type_refs(arg);
                }
            }
        }
    }
}
