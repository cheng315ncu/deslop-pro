use std::collections::{HashMap, HashSet};

use tree_sitter::{Node, Tree};

use super::Symbol;
use super::extract::{has_keyword, is_comment_or_error, line_of, node_text};
use super::resolve::{DeclaredSymbols, GroupedFiles, LibraryEnv, MemberBinding, is_private};
use crate::model::Lookups;

#[derive(Debug, Clone, Copy)]
struct LocalBinding {
    known_type: Option<Symbol>,
}

struct EnclosingMembers {
    own: HashSet<String>,
    inherited: HashSet<String>,
}

struct ScopeStack<'a> {
    lookups: std::cell::Cell<Lookups>,
    env: &'a LibraryEnv,
    declared: &'a DeclaredSymbols,
    frames: Vec<HashMap<String, LocalBinding>>,
    /// Names of own and inherited members of enclosing type containers.
    enclosing_members: Vec<EnclosingMembers>,
    static_member_depth: usize,
}

impl<'a> ScopeStack<'a> {
    fn new(env: &'a LibraryEnv, declared: &'a DeclaredSymbols) -> Self {
        Self {
            env,
            declared,
            lookups: Default::default(),
            frames: vec![HashMap::new()],
            enclosing_members: Vec::new(),
            static_member_depth: 0,
        }
    }

    fn push(&mut self) {
        self.frames.push(HashMap::new());
    }

    fn pop(&mut self) {
        self.frames.pop();
    }

    fn collect_inherited_members(&self, seeds: &[Symbol]) -> HashSet<String> {
        let mut inherited = HashSet::new();
        let mut visited: HashSet<Symbol> = HashSet::new();
        let mut stack: Vec<Symbol> = seeds.to_vec();
        while let Some(sym) = stack.pop() {
            if !visited.insert(sym) {
                continue;
            }
            let same_lib = self.env.local_types.contains(&sym);
            if let Some(members) = self.declared.type_members.get(&sym) {
                for (name, binding) in members {
                    if !binding.is_constructor
                        && !binding.is_static
                        && (same_lib || !is_private(name))
                    {
                        inherited.insert(name.clone());
                    }
                }
            }
            if let Some(supers) = self.declared.type_supertypes.get(&sym) {
                stack.extend(supers.iter().copied());
            }
        }
        inherited
    }

    fn push_enclosing_members(
        &mut self,
        owner_sym: Option<Symbol>,
        unnamed_own: Option<&HashSet<String>>,
        on_type: Option<Node<'_>>,
        source: &str,
        type_params: &HashSet<&str>,
    ) {
        let own = owner_sym
            .and_then(|sym| self.declared.type_member_names.get(&sym).cloned())
            .or_else(|| unnamed_own.cloned())
            .unwrap_or_default();
        let inherited = if let Some(sym) = owner_sym {
            self.declared
                .type_supertypes
                .get(&sym)
                .map(|supers| self.collect_inherited_members(supers))
                .unwrap_or_default()
        } else if let Some(super_sym) = on_type.and_then(|ty| {
            resolve_supertype_node(
                ty,
                source,
                self.env,
                &self.declared.type_symbols,
                type_params,
            )
        }) {
            self.collect_inherited_members(&[super_sym])
        } else {
            HashSet::new()
        };
        self.enclosing_members
            .push(EnclosingMembers { own, inherited });
    }

    fn pop_enclosing_members(&mut self) {
        self.enclosing_members.pop();
    }

    fn enter_static(&mut self) {
        self.static_member_depth += 1;
    }

    fn exit_static(&mut self) {
        self.static_member_depth = self.static_member_depth.saturating_sub(1);
    }

    fn lookups(&self) -> Lookups {
        self.lookups.get()
    }

    fn is_type_symbol(&self, sym: Symbol) -> bool {
        self.declared.type_symbols.contains(&sym)
    }

    fn bind(&mut self, name: &str, known_type: Option<Symbol>) {
        if name == "_" {
            return;
        }
        if let Some(frame) = self.frames.last_mut() {
            frame.insert(name.to_owned(), LocalBinding { known_type });
        }
    }

    fn clear_known_type(&mut self, name: &str) {
        for frame in self.frames.iter_mut().rev() {
            if let Some(entry) = frame.get_mut(name) {
                entry.known_type = None;
                return;
            }
        }
    }

    fn lookup_local(&self, name: &str) -> Option<LocalBinding> {
        for frame in self.frames.iter().rev() {
            if let Some(&entry) = frame.get(name) {
                return Some(entry);
            }
        }
        None
    }

    fn is_shadowed_by_member(&self, name: &str) -> bool {
        let include_inherited = self.static_member_depth == 0;
        self.enclosing_members
            .iter()
            .rev()
            .any(|m| m.own.contains(name) || (include_inherited && m.inherited.contains(name)))
    }

    // Count library and member lookups, excluding lexical-local uses. The
    // environment stays read-only even when inference consults it repeatedly.
    fn record(&self, result: Option<Symbol>) -> Option<Symbol> {
        let mut counts = self.lookups.get();
        counts.record(result);
        self.lookups.set(counts);
        result
    }

    fn resolve_unqualified(&self, name: &str) -> Option<Symbol> {
        if self.lookup_local(name).is_some() || self.is_shadowed_by_member(name) {
            return None;
        }
        if let Some(binding) = self.env.local_decls.get(name) {
            return self.record(binding.unique());
        }
        if is_private(name) {
            return None;
        }
        if self.env.is_import_tainted(name) {
            return self.record(None);
        }
        self.record(self.env.imports.get(name).and_then(|b| b.unique()))
    }

    fn resolve_prefix(&self, alias: &str, member: &str) -> Option<Symbol> {
        if self.lookup_local(alias).is_some()
            || self.is_shadowed_by_member(alias)
            || self.env.local_decls.contains_key(alias)
        {
            return None;
        }
        let prefix = self.env.prefixes.get(alias)?;
        if prefix.conditional || is_private(member) {
            return None;
        }
        if prefix.is_tainted(member) {
            return self.record(None);
        }
        self.record(prefix.symbols.get(member).and_then(|b| b.unique()))
    }

    fn lookup_type_member(&self, type_sym: Symbol, member: &str) -> Option<MemberBinding> {
        let members = self.declared.type_members.get(&type_sym)?;
        let binding = *members.get(member)?;
        if binding.is_ambiguous {
            return None;
        }
        if is_private(member) && !self.same_library_decl_contains(type_sym) {
            return None;
        }
        Some(binding)
    }

    fn resolve_type_member(
        &self,
        type_sym: Symbol,
        member: &str,
        static_only: bool,
    ) -> Option<Symbol> {
        self.record(
            self.lookup_type_member(type_sym, member)
                .filter(|binding| !static_only || binding.is_static)
                .map(|binding| binding.symbol),
        )
    }

    fn resolve_constructor(&self, type_sym: Symbol, member: &str) -> Option<Symbol> {
        self.record(
            self.lookup_type_member(type_sym, member)
                .filter(|binding| binding.is_constructor)
                .map(|binding| binding.symbol),
        )
    }

    fn same_library_decl_contains(&self, target: Symbol) -> bool {
        self.env
            .local_decls
            .values()
            .any(|b| b.unique() == Some(target))
    }
}

/// Collects direct supertype / mixin / interface / `on`-target symbols for every
/// declared type container across all analyzed Dart files.
pub(super) fn collect_type_supertypes(
    trees: &[Tree],
    sources: &[&str],
    grouped: &GroupedFiles,
    envs: &[LibraryEnv],
    type_symbols_by_pos: &[HashMap<(u32, String), Symbol>],
    declared: &mut DeclaredSymbols,
) {
    for (idx, tree) in trees.iter().enumerate() {
        let source = sources[idx];
        let env = &envs[grouped.file_to_lib[idx]];
        let root = tree.root_node();
        let mut cursor = root.walk();
        for child in root.named_children(&mut cursor) {
            if is_comment_or_error(child) {
                continue;
            }
            let is_extension = match child.kind() {
                "class_declaration"
                | "mixin_declaration"
                | "enum_declaration"
                | "extension_type_declaration" => false,
                "extension_declaration" => true,
                _ => continue,
            };
            let Some(owner_sym) =
                type_container_symbol(child, is_extension, source, &type_symbols_by_pos[idx])
            else {
                continue;
            };
            let type_params = collect_type_param_names(child, source);
            let mut type_nodes = Vec::new();
            collect_header_type_nodes(child, is_extension, &mut type_nodes);
            let mut supers = Vec::new();
            for ty in type_nodes {
                if let Some(sym) =
                    resolve_supertype_node(ty, source, env, &declared.type_symbols, &type_params)
                    && sym != owner_sym
                    && !supers.contains(&sym)
                {
                    supers.push(sym);
                }
            }
            if !supers.is_empty() {
                declared.type_supertypes.insert(owner_sym, supers);
            }
        }
    }
}

fn type_container_symbol(
    node: Node<'_>,
    is_extension: bool,
    source: &str,
    by_pos: &HashMap<(u32, String), Symbol>,
) -> Option<Symbol> {
    let n = node.child_by_field_name("name")?;
    let key_node = if !is_extension && n.kind() == "extension_type_name" {
        n.named_child(0)?
    } else {
        n
    };
    by_pos
        .get(&(line_of(key_node), node_text(key_node, source).to_owned()))
        .copied()
}

fn collect_type_param_names<'a>(node: Node<'a>, source: &'a str) -> HashSet<&'a str> {
    let mut names = HashSet::new();
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        if child.kind() == "type_parameters" {
            let mut tc = child.walk();
            for tp in child.named_children(&mut tc) {
                if tp.kind() == "type_parameter"
                    && let Some(name_node) = tp.child_by_field_name("name")
                {
                    names.insert(node_text(name_node, source));
                }
            }
        }
    }
    names
}

fn collect_header_type_nodes<'a>(node: Node<'a>, is_extension: bool, out: &mut Vec<Node<'a>>) {
    if is_extension {
        if let Some(target) = node.child_by_field_name("class") {
            out.push(target);
        }
        return;
    }
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        match child.kind() {
            "superclass" => {
                if let Some(ty) = child.child_by_field_name("type") {
                    out.push(ty);
                }
                let mut sc = child.walk();
                for sub in child.named_children(&mut sc) {
                    if sub.kind() == "mixins" {
                        push_child_types(sub, out);
                    }
                }
            }
            "mixins" | "interfaces" => push_child_types(child, out),
            "type" if node.kind() == "mixin_declaration" => out.push(child),
            _ => {}
        }
    }
}

fn push_child_types<'a>(node: Node<'a>, out: &mut Vec<Node<'a>>) {
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        if child.kind() == "type" {
            out.push(child);
        }
    }
}

fn resolve_supertype_node(
    ty: Node<'_>,
    source: &str,
    env: &LibraryEnv,
    type_symbols: &HashSet<Symbol>,
    type_params: &HashSet<&str>,
) -> Option<Symbol> {
    let mut cursor = ty.walk();
    let type_ids: Vec<Node<'_>> = ty
        .named_children(&mut cursor)
        .filter(|c| c.kind() == "type_identifier")
        .collect();
    let sym = match type_ids.as_slice() {
        [single] => {
            let name = node_text(*single, source);
            if type_params.contains(name) {
                return None;
            }
            if let Some(binding) = env.local_decls.get(name) {
                binding.unique()
            } else if is_private(name) || env.is_import_tainted(name) {
                None
            } else {
                env.imports.get(name).and_then(|b| b.unique())
            }
        }
        [prefix, name] => {
            let alias = node_text(*prefix, source);
            let member = node_text(*name, source);
            if type_params.contains(alias) || env.local_decls.contains_key(alias) {
                return None;
            }
            let penv = env.prefixes.get(alias)?;
            if penv.conditional || is_private(member) || penv.is_tainted(member) {
                None
            } else {
                penv.symbols.get(member).and_then(|b| b.unique())
            }
        }
        _ => None,
    }?;
    type_symbols.contains(&sym).then_some(sym)
}

/// Walks a parsed Dart file and returns deterministic `(line, Symbol)` references.
pub(super) fn collect_references(
    tree: &Tree,
    source: &str,
    env: &LibraryEnv,
    declared: &DeclaredSymbols,
    type_symbols_by_pos: &HashMap<(u32, String), Symbol>,
    unnamed_ext_members: &HashMap<usize, HashSet<String>>,
) -> (Vec<(u32, Symbol)>, Lookups) {
    let mut collector = RefCollector::new(
        source,
        env,
        declared,
        type_symbols_by_pos,
        unnamed_ext_members,
    );
    collector.run(tree.root_node());
    collector.finish()
}

enum VisitTask<'a> {
    Node(Node<'a>),
    Pattern(Node<'a>),
    Params(Node<'a>),
    Param(Node<'a>),
    Type(Node<'a>),
    Annotation(Node<'a>),
    Block(Node<'a>),
    InitVar {
        name: &'a str,
        has_explicit_type: bool,
        annotated_type: Option<Symbol>,
        value: Option<Node<'a>>,
    },
    RedirectTarget(Node<'a>),
    TryBlock {
        block: Node<'a>,
        exception: Option<String>,
        stack_trace: Option<String>,
    },
    BindLocal {
        name: &'a str,
        known_type: Option<Symbol>,
    },
    BindTypedLocal {
        name: &'a str,
        type_node: Option<Node<'a>>,
    },
    BindTypeParams(Node<'a>),
    PushScope,
    PopScope,
    PushMembers {
        owner_sym: Option<Symbol>,
        unnamed_start: Option<usize>,
        on_type: Option<Node<'a>>,
        type_params: HashSet<&'a str>,
    },
    PopMembers,
    EnterStatic,
    ExitStatic,
}

struct RefCollector<'a> {
    source: &'a str,
    scope: ScopeStack<'a>,
    type_symbols_by_pos: &'a HashMap<(u32, String), Symbol>,
    unnamed_ext_members: &'a HashMap<usize, HashSet<String>>,
    refs: Vec<(u32, Symbol)>,
    stack: Vec<VisitTask<'a>>,
}

impl<'a> RefCollector<'a> {
    fn new(
        source: &'a str,
        env: &'a LibraryEnv,
        declared: &'a DeclaredSymbols,
        type_symbols_by_pos: &'a HashMap<(u32, String), Symbol>,
        unnamed_ext_members: &'a HashMap<usize, HashSet<String>>,
    ) -> Self {
        Self {
            source,
            scope: ScopeStack::new(env, declared),
            type_symbols_by_pos,
            unnamed_ext_members,
            refs: Vec::new(),
            stack: Vec::new(),
        }
    }

    fn finish(mut self) -> (Vec<(u32, Symbol)>, Lookups) {
        self.refs.sort_unstable();
        self.refs.dedup();
        let counts = self.scope.lookups();
        (self.refs, counts)
    }

    fn text(&self, node: Node<'_>) -> &'a str {
        node_text(node, self.source)
    }

    /// Schedules `tasks` so index 0 runs first on the LIFO work stack.
    fn push_seq(&mut self, tasks: Vec<VisitTask<'a>>) {
        self.stack.extend(tasks.into_iter().rev());
    }

    fn run(&mut self, root: Node<'a>) {
        let mut cursor = root.walk();
        let top_level: Vec<VisitTask<'a>> = root
            .named_children(&mut cursor)
            .filter(|ch| {
                !is_comment_or_error(*ch)
                    && !matches!(
                        ch.kind(),
                        "library_name"
                            | "import_or_export"
                            | "part_directive"
                            | "part_of_directive"
                    )
            })
            .map(VisitTask::Node)
            .collect();
        self.push_seq(top_level);

        while let Some(task) = self.stack.pop() {
            match task {
                VisitTask::Node(node) => self.handle_node(node),
                VisitTask::Pattern(pat) => self.handle_pattern(pat),
                VisitTask::Params(params) => self.handle_params(params),
                VisitTask::Param(param) => self.handle_single_param(param),
                VisitTask::Type(ty) => self.handle_type(ty),
                VisitTask::Annotation(ann) => self.handle_annotation(ann),
                VisitTask::Block(block) => self.handle_block(block),
                VisitTask::InitVar {
                    name,
                    has_explicit_type,
                    annotated_type,
                    value,
                } => self.handle_init_var(name, has_explicit_type, annotated_type, value),
                VisitTask::RedirectTarget(sig) => self.handle_redirect_target(sig),
                VisitTask::TryBlock {
                    block,
                    exception,
                    stack_trace,
                } => self.handle_try_block(block, exception, stack_trace),
                VisitTask::BindLocal { name, known_type } => self.scope.bind(name, known_type),
                VisitTask::BindTypedLocal { name, type_node } => {
                    let known = type_node.and_then(|ty| self.resolve_type_symbol_only(ty));
                    self.scope.bind(name, known);
                }
                VisitTask::BindTypeParams(node) => self.bind_type_parameters(node),
                VisitTask::PushScope => self.scope.push(),
                VisitTask::PopScope => self.scope.pop(),
                VisitTask::PushMembers {
                    owner_sym,
                    unnamed_start,
                    on_type,
                    type_params,
                } => {
                    let unnamed_own =
                        unnamed_start.and_then(|pos| self.unnamed_ext_members.get(&pos));
                    self.scope.push_enclosing_members(
                        owner_sym,
                        unnamed_own,
                        on_type,
                        self.source,
                        &type_params,
                    );
                }
                VisitTask::PopMembers => self.scope.pop_enclosing_members(),
                VisitTask::EnterStatic => self.scope.enter_static(),
                VisitTask::ExitStatic => self.scope.exit_static(),
            }
        }
    }

    fn handle_node(&mut self, node: Node<'a>) {
        if is_comment_or_error(node) {
            return;
        }
        match node.kind() {
            "class_declaration"
            | "mixin_declaration"
            | "enum_declaration"
            | "extension_type_declaration" => self.handle_type_container(node, false),
            "extension_declaration" => self.handle_type_container(node, true),
            "type_alias" => {
                let mut tasks = vec![VisitTask::PushScope, VisitTask::BindTypeParams(node)];
                let mut cursor = node.walk();
                for child in node.named_children(&mut cursor) {
                    if child.kind() == "type" || child.kind() == "annotation" {
                        tasks.push(VisitTask::Node(child));
                    }
                }
                tasks.push(VisitTask::PopScope);
                self.push_seq(tasks);
            }
            "function_declaration"
            | "external_function_declaration"
            | "getter_declaration"
            | "external_getter_declaration"
            | "setter_declaration"
            | "external_setter_declaration"
            | "local_function_declaration" => self.handle_function_like(node),
            "method_declaration" => self.handle_method_declaration(node),
            "function_expression" => {
                let mut tasks = vec![VisitTask::PushScope, VisitTask::BindTypeParams(node)];
                if let Some(params) = node.child_by_field_name("parameters") {
                    tasks.push(VisitTask::Params(params));
                }
                if let Some(body) = node.child_by_field_name("body") {
                    tasks.push(VisitTask::Node(body));
                }
                tasks.push(VisitTask::PopScope);
                self.push_seq(tasks);
            }
            "block" => self.handle_block(node),
            "local_variable_declaration" => self.handle_local_variable_decl(node),
            "top_level_variable_declaration" => self.handle_top_or_field_decl(node),
            "declaration" => self.handle_member_decl(node),
            "for_statement" | "for_element" => self.handle_for(node),
            "try_statement" => self.handle_try(node),
            "if_statement" | "if_element" => self.handle_if(node),
            "switch_expression_case" | "switch_statement_case" => self.handle_switch_case(node),
            "annotation" => self.handle_annotation(node),
            "type" => self.handle_type(node),
            "new_expression" | "const_object_expression" => {
                let mut tasks = Vec::new();
                if let Some(ty) = node.child_by_field_name("type") {
                    let ctor = node
                        .child_by_field_name("constructor")
                        .map(|c| (self.text(c), line_of(c)));
                    if let Some(sym) = self.resolve_type_head(ty)
                        && let Some((ctor_name, ctor_line)) = ctor
                        && let Some(msym) = self.scope.resolve_type_member(sym, ctor_name, true)
                    {
                        self.refs.push((ctor_line, msym));
                    }
                    self.collect_type_args(ty, &mut tasks);
                }
                if let Some(args) = node.child_by_field_name("arguments") {
                    tasks.push(VisitTask::Node(args));
                }
                self.push_seq(tasks);
            }
            "constructor_invocation" | "constructor_tearoff" => {
                self.handle_constructor_invocation(node);
            }
            "object_pattern" => self.handle_object_pattern(node),
            "named_argument" => {
                // Skip `label`; only inspect the argument value expression.
                let mut cursor = node.walk();
                let tasks = node
                    .named_children(&mut cursor)
                    .filter(|child| child.kind() != "label")
                    .map(VisitTask::Node)
                    .collect();
                self.push_seq(tasks);
            }
            "assignment_expression" => {
                let mut tasks = Vec::new();
                if let Some(left) = node.child_by_field_name("left") {
                    if left.kind() == "assignable_expression"
                        && left.named_child_count() == 1
                        && let Some(id) = left.named_child(0)
                        && id.kind() == "identifier"
                    {
                        let name = self.text(id);
                        if self.scope.lookup_local(name).is_some() {
                            self.scope.clear_known_type(name);
                        } else if let Some(sym) = self.scope.resolve_unqualified(name) {
                            self.refs.push((line_of(id), sym));
                        }
                    } else {
                        tasks.push(VisitTask::Node(left));
                    }
                }
                if let Some(right) = node.child_by_field_name("right") {
                    tasks.push(VisitTask::Node(right));
                }
                self.push_seq(tasks);
            }
            "call_expression" => {
                let mut tasks = Vec::new();
                if let Some(func) = node.child_by_field_name("function") {
                    tasks.push(VisitTask::Node(func));
                }
                if let Some(args) = node.child_by_field_name("arguments") {
                    tasks.push(VisitTask::Node(args));
                }
                self.push_seq(tasks);
            }
            "member_expression" | "null_aware_member_expression" => {
                self.handle_member_chain(node);
            }
            "cascade_call_expression" => {
                let mut tasks = Vec::new();
                if let Some(args) = node.child_by_field_name("arguments") {
                    tasks.push(VisitTask::Node(args));
                }
                if let Some(ta) = node.child_by_field_name("type_arguments") {
                    tasks.push(VisitTask::Node(ta));
                }
                self.push_seq(tasks);
            }
            "cascade_member_expression" | "cascade_null_aware_member_expression" => {
                if let Some(obj) = node.child_by_field_name("object") {
                    self.stack.push(VisitTask::Node(obj));
                }
            }
            "identifier" | "identifier_dollar_escaped" => {
                let name = self.text(node);
                if let Some(sym) = self.scope.resolve_unqualified(name) {
                    self.refs.push((line_of(node), sym));
                }
            }
            "string_literal" => self.handle_string_interpolations(node),
            "label" | "variable_pattern" => {}
            _ => {
                let mut cursor = node.walk();
                let tasks = node
                    .named_children(&mut cursor)
                    .map(VisitTask::Node)
                    .collect();
                self.push_seq(tasks);
            }
        }
    }

    fn handle_type_container(&mut self, node: Node<'a>, is_extension: bool) {
        let mut tasks = Vec::new();
        let mut cursor = node.walk();
        for child in node.named_children(&mut cursor) {
            if child.kind() == "annotation" {
                tasks.push(VisitTask::Annotation(child));
            }
        }

        tasks.push(VisitTask::PushScope);
        tasks.push(VisitTask::BindTypeParams(node));

        if is_extension {
            if let Some(target) = node.child_by_field_name("class") {
                tasks.push(VisitTask::Type(target));
            }
        } else {
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                match child.kind() {
                    "superclass"
                    | "mixins"
                    | "interfaces"
                    | "type"
                    | "extension_type_representation" => tasks.push(VisitTask::Node(child)),
                    "primary_constructor" => {
                        if let Some(params) = child.child_by_field_name("parameters") {
                            tasks.push(VisitTask::Params(params));
                        }
                    }
                    _ => {}
                }
            }
        }

        let owner_sym =
            type_container_symbol(node, is_extension, self.source, self.type_symbols_by_pos);
        let is_unnamed_ext = is_extension && owner_sym.is_none();
        let unnamed_start = is_unnamed_ext.then_some(node.start_byte());
        let on_type = is_unnamed_ext
            .then(|| node.child_by_field_name("class"))
            .flatten();
        let type_params = if on_type.is_some() {
            collect_type_param_names(node, self.source)
        } else {
            HashSet::new()
        };
        tasks.push(VisitTask::PushMembers {
            owner_sym,
            unnamed_start,
            on_type,
            type_params,
        });

        if !is_extension
            && let Some(rep) = node.child_by_field_name("representation")
            && let Some(rep_name) = rep.child_by_field_name("name")
        {
            tasks.push(VisitTask::BindTypedLocal {
                name: self.text(rep_name),
                type_node: rep.child_by_field_name("type"),
            });
        }

        if let Some(body) = node.child_by_field_name("body") {
            let mut bc = body.walk();
            for child in body.named_children(&mut bc) {
                tasks.push(VisitTask::Node(child));
            }
        }

        tasks.push(VisitTask::PopMembers);
        tasks.push(VisitTask::PopScope);
        self.push_seq(tasks);
    }

    fn handle_function_like(&mut self, node: Node<'a>) {
        let mut tasks = Vec::new();
        let mut cursor = node.walk();
        for child in node.named_children(&mut cursor) {
            if child.kind() == "annotation" {
                tasks.push(VisitTask::Annotation(child));
            }
        }
        tasks.push(VisitTask::PushScope);

        let sig = node.child_by_field_name("signature").or_else(|| {
            let mut sc = node.walk();
            node.named_children(&mut sc).find(|c| {
                matches!(
                    c.kind(),
                    "function_signature" | "getter_signature" | "setter_signature"
                )
            })
        });
        if let Some(sig) = sig {
            tasks.push(VisitTask::BindTypeParams(sig));
            if let Some(ret) = sig.child_by_field_name("return_type") {
                tasks.push(VisitTask::Type(ret));
            }
            if let Some(params) = sig.child_by_field_name("parameters") {
                tasks.push(VisitTask::Params(params));
            }
        }
        let body = node.child_by_field_name("body").or_else(|| {
            let mut bc = node.walk();
            node.named_children(&mut bc)
                .find(|c| c.kind() == "function_body")
        });
        if let Some(body) = body {
            tasks.push(VisitTask::Node(body));
        }
        tasks.push(VisitTask::PopScope);
        self.push_seq(tasks);
    }

    fn handle_method_declaration(&mut self, node: Node<'a>) {
        let mut tasks = Vec::new();
        let mut cursor = node.walk();
        for child in node.named_children(&mut cursor) {
            if child.kind() == "annotation" {
                tasks.push(VisitTask::Annotation(child));
            }
        }
        let mut is_static = false;
        let mut sig_tasks = Vec::new();
        if let Some(msig) = node.child_by_field_name("signature") {
            is_static = has_keyword(msig, "static");
            let mut sc = msig.walk();
            for child in msig.named_children(&mut sc) {
                match child.kind() {
                    "factory_constructor_signature" => {
                        is_static = true;
                        sig_tasks.push(VisitTask::BindTypeParams(child));
                        if let Some(ret) = child.child_by_field_name("return_type") {
                            sig_tasks.push(VisitTask::Type(ret));
                        }
                        if let Some(params) = child.child_by_field_name("parameters") {
                            sig_tasks.push(VisitTask::Params(params));
                        }
                    }
                    "function_signature"
                    | "getter_signature"
                    | "setter_signature"
                    | "operator_signature"
                    | "constructor_signature" => {
                        sig_tasks.push(VisitTask::BindTypeParams(child));
                        if let Some(ret) = child.child_by_field_name("return_type") {
                            sig_tasks.push(VisitTask::Type(ret));
                        }
                        if let Some(params) = child.child_by_field_name("parameters") {
                            sig_tasks.push(VisitTask::Params(params));
                        }
                    }
                    "initializers" => push_initializer_tasks(child, &mut sig_tasks),
                    "primary_constructor_body_signature" => {
                        let mut pc = child.walk();
                        for sub in child.named_children(&mut pc) {
                            if sub.kind() == "initializers" {
                                push_initializer_tasks(sub, &mut sig_tasks);
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        if is_static {
            tasks.push(VisitTask::EnterStatic);
        }
        tasks.push(VisitTask::PushScope);
        tasks.extend(sig_tasks);
        if let Some(body) = node.child_by_field_name("body") {
            tasks.push(VisitTask::Node(body));
        }
        tasks.push(VisitTask::PopScope);
        if is_static {
            tasks.push(VisitTask::ExitStatic);
        }
        self.push_seq(tasks);
    }

    fn handle_member_decl(&mut self, node: Node<'a>) {
        let mut tasks = Vec::new();
        let node_is_static = has_keyword(node, "static");
        if node_is_static {
            tasks.push(VisitTask::EnterStatic);
        }
        let mut cursor = node.walk();
        let children: Vec<Node<'a>> = node.named_children(&mut cursor).collect();
        let mut member_scope_tasks = Vec::new();
        let mut has_member_scope = false;
        let mut member_is_static = false;
        for child in children {
            match child.kind() {
                "type" => tasks.push(VisitTask::Type(child)),
                "static_final_declaration_list" | "initialized_identifier_list" => {
                    let mut lc = child.walk();
                    for item in child.named_children(&mut lc) {
                        if let Some(val) = item.child_by_field_name("value") {
                            tasks.push(VisitTask::Node(val));
                        }
                    }
                }
                "redirecting_factory_constructor_signature" => {
                    has_member_scope = true;
                    member_is_static = true;
                    if let Some(params) = child.child_by_field_name("parameters") {
                        member_scope_tasks.push(VisitTask::Params(params));
                    }
                    member_scope_tasks.push(VisitTask::RedirectTarget(child));
                }
                "factory_constructor_signature" => {
                    has_member_scope = true;
                    member_is_static = true;
                    member_scope_tasks.push(VisitTask::BindTypeParams(child));
                    if let Some(ret) = child.child_by_field_name("return_type") {
                        member_scope_tasks.push(VisitTask::Type(ret));
                    }
                    if let Some(params) = child.child_by_field_name("parameters") {
                        member_scope_tasks.push(VisitTask::Params(params));
                    }
                }
                "constructor_signature"
                | "constant_constructor_signature"
                | "function_signature"
                | "getter_signature"
                | "setter_signature" => {
                    has_member_scope = true;
                    member_scope_tasks.push(VisitTask::BindTypeParams(child));
                    if let Some(ret) = child.child_by_field_name("return_type") {
                        member_scope_tasks.push(VisitTask::Type(ret));
                    }
                    if let Some(params) = child.child_by_field_name("parameters") {
                        member_scope_tasks.push(VisitTask::Params(params));
                    }
                }
                "initializers" => {
                    has_member_scope = true;
                    push_initializer_tasks(child, &mut member_scope_tasks);
                }
                "primary_constructor_body_signature" => {
                    has_member_scope = true;
                    let mut pc = child.walk();
                    for sub in child.named_children(&mut pc) {
                        if sub.kind() == "initializers" {
                            push_initializer_tasks(sub, &mut member_scope_tasks);
                        }
                    }
                }
                "redirection" => {
                    has_member_scope = true;
                    push_redirection_tasks(child, &mut member_scope_tasks);
                }
                _ => {}
            }
        }
        if has_member_scope {
            let enter_extra_static = member_is_static && !node_is_static;
            if enter_extra_static {
                tasks.push(VisitTask::EnterStatic);
            }
            tasks.push(VisitTask::PushScope);
            tasks.extend(member_scope_tasks);
            tasks.push(VisitTask::PopScope);
            if enter_extra_static {
                tasks.push(VisitTask::ExitStatic);
            }
        }
        if node_is_static {
            tasks.push(VisitTask::ExitStatic);
        }
        self.push_seq(tasks);
    }

    fn handle_redirect_target(&mut self, sig: Node<'a>) {
        let Some(target) = sig.child_by_field_name("target") else {
            return;
        };
        let target_ctor = sig
            .child_by_field_name("target_constructor")
            .map(|n| (self.text(n), line_of(n)));
        let mut tc = target.walk();
        let type_ids: Vec<Node<'_>> = target
            .named_children(&mut tc)
            .filter(|c| c.kind() == "type_identifier")
            .collect();
        let resolved = if target_ctor.is_none()
            && let [first, second] = type_ids.as_slice()
        {
            let first_name = self.text(*first);
            let second_name = self.text(*second);
            if let Some(sym) = self.scope.resolve_prefix(first_name, second_name) {
                self.refs.push((line_of(*second), sym));
                Some(sym)
            } else if let Some(sym) = self.scope.resolve_unqualified(first_name) {
                self.refs.push((line_of(*first), sym));
                if let Some(msym) = self.scope.resolve_type_member(sym, second_name, true) {
                    self.refs.push((line_of(*second), msym));
                }
                Some(sym)
            } else {
                None
            }
        } else {
            self.resolve_type_id_pair(&type_ids)
        };
        if let Some(sym) = resolved
            && let Some((ctor_name, ctor_line)) = target_ctor
            && let Some(msym) = self.scope.resolve_type_member(sym, ctor_name, true)
        {
            self.refs.push((ctor_line, msym));
        }
        let mut tasks = Vec::new();
        self.collect_type_args(target, &mut tasks);
        self.push_seq(tasks);
    }

    fn handle_top_or_field_decl(&mut self, node: Node<'a>) {
        let mut tasks = Vec::new();
        let mut cursor = node.walk();
        for child in node.named_children(&mut cursor) {
            match child.kind() {
                "annotation" => tasks.push(VisitTask::Annotation(child)),
                "type" => tasks.push(VisitTask::Type(child)),
                "static_final_declaration_list" | "initialized_identifier_list" => {
                    let mut lc = child.walk();
                    for item in child.named_children(&mut lc) {
                        if let Some(val) = item.child_by_field_name("value") {
                            tasks.push(VisitTask::Node(val));
                        }
                    }
                }
                _ => {}
            }
        }
        self.push_seq(tasks);
    }

    fn handle_block(&mut self, node: Node<'a>) {
        self.scope.push();
        let mut cursor = node.walk();
        let children: Vec<_> = node.named_children(&mut cursor).collect();
        // Pre-bind local function names so mutual/recursive local functions shadow imports cleanly.
        for &child in &children {
            if child.kind() == "local_function_declaration" {
                let mut sc = child.walk();
                if let Some(sig) = child
                    .named_children(&mut sc)
                    .find(|c| c.kind() == "function_signature")
                    && let Some(name_node) = sig.child_by_field_name("name")
                {
                    self.scope.bind(self.text(name_node), None);
                }
            }
        }
        let mut tasks: Vec<VisitTask<'a>> = children.into_iter().map(VisitTask::Node).collect();
        tasks.push(VisitTask::PopScope);
        self.push_seq(tasks);
    }

    fn handle_local_variable_decl(&mut self, node: Node<'a>) {
        let mut tasks = Vec::new();
        let mut cursor = node.walk();
        for child in node.named_children(&mut cursor) {
            match child.kind() {
                "annotation" => tasks.push(VisitTask::Annotation(child)),
                "initialized_variable_declaration" => {
                    let mut ic = child.walk();
                    let type_node = child.named_children(&mut ic).find(|n| n.kind() == "type");
                    let has_explicit_type = type_node.is_some();
                    let annotated_type = type_node.and_then(|ty| {
                        tasks.push(VisitTask::Type(ty));
                        self.resolve_type_symbol_only(ty)
                    });
                    if let Some(name_node) = child.child_by_field_name("name") {
                        tasks.push(VisitTask::InitVar {
                            name: self.text(name_node),
                            has_explicit_type,
                            annotated_type,
                            value: child.child_by_field_name("value"),
                        });
                    } else if let Some(val) = child.child_by_field_name("value") {
                        tasks.push(VisitTask::Node(val));
                    }
                    let mut ic2 = child.walk();
                    for extra in child.named_children(&mut ic2) {
                        if extra.kind() == "initialized_identifier" {
                            if let Some(name_node) = extra.child_by_field_name("name") {
                                tasks.push(VisitTask::InitVar {
                                    name: self.text(name_node),
                                    has_explicit_type,
                                    annotated_type,
                                    value: extra.child_by_field_name("value"),
                                });
                            } else if let Some(val) = extra.child_by_field_name("value") {
                                tasks.push(VisitTask::Node(val));
                            }
                        }
                    }
                }
                "pattern_variable_declaration" => {
                    let mut pc = child.walk();
                    let parts: Vec<_> = child
                        .named_children(&mut pc)
                        .filter(|c| !is_comment_or_error(*c))
                        .collect();
                    if let Some((&expr, pat_parts)) = parts.split_last() {
                        tasks.push(VisitTask::Node(expr));
                        for &pat in pat_parts {
                            tasks.push(VisitTask::Pattern(pat));
                        }
                    }
                }
                _ => {}
            }
        }
        self.push_seq(tasks);
    }

    fn handle_init_var(
        &mut self,
        name: &'a str,
        has_explicit_type: bool,
        annotated_type: Option<Symbol>,
        value: Option<Node<'a>>,
    ) {
        let inferred_type = if has_explicit_type {
            None
        } else {
            value.and_then(|val| self.infer_expr_type(val))
        };
        let known_type = if has_explicit_type {
            annotated_type
        } else {
            inferred_type
        };
        let mut tasks = Vec::new();
        if let Some(val) = value {
            tasks.push(VisitTask::Node(val));
        }
        tasks.push(VisitTask::BindLocal { name, known_type });
        self.push_seq(tasks);
    }

    fn handle_for(&mut self, node: Node<'a>) {
        let mut tasks = vec![VisitTask::PushScope];
        if let Some(init) = node.child_by_field_name("init") {
            tasks.push(VisitTask::Node(init));
        } else {
            if let Some(val) = node.child_by_field_name("value") {
                tasks.push(VisitTask::Node(val));
            }
            let mut cursor = node.walk();
            let mut loop_type = None;
            for child in node.named_children(&mut cursor) {
                if child.kind() == "type" {
                    tasks.push(VisitTask::Type(child));
                    loop_type = Some(child);
                } else if is_pattern_node(child) {
                    tasks.push(VisitTask::Pattern(child));
                }
            }
            if let Some(name_node) = node.child_by_field_name("name") {
                tasks.push(VisitTask::BindTypedLocal {
                    name: self.text(name_node),
                    type_node: loop_type,
                });
            }
        }
        if let Some(cond) = node.child_by_field_name("condition") {
            tasks.push(VisitTask::Node(cond));
        }
        if let Some(update) = node.child_by_field_name("update") {
            tasks.push(VisitTask::Node(update));
        }
        if let Some(body) = node.child_by_field_name("body") {
            tasks.push(VisitTask::Node(body));
        }
        tasks.push(VisitTask::PopScope);
        self.push_seq(tasks);
    }

    fn handle_try(&mut self, node: Node<'a>) {
        let mut tasks = Vec::new();
        let mut cursor = node.walk();
        let children: Vec<_> = node.named_children(&mut cursor).collect();
        let mut pending_catch: Option<(Option<String>, Option<String>)> = None;
        for child in children {
            match child.kind() {
                "type" => tasks.push(VisitTask::Type(child)),
                "catch_clause" => {
                    let exc = child
                        .child_by_field_name("exception")
                        .map(|n| self.text(n).to_owned());
                    let st = child
                        .child_by_field_name("stack_trace")
                        .map(|n| self.text(n).to_owned());
                    pending_catch = Some((exc, st));
                }
                "block" => {
                    if let Some((exception, stack_trace)) = pending_catch.take() {
                        tasks.push(VisitTask::TryBlock {
                            block: child,
                            exception,
                            stack_trace,
                        });
                    } else {
                        tasks.push(VisitTask::Block(child));
                    }
                }
                _ => tasks.push(VisitTask::Node(child)),
            }
        }
        self.push_seq(tasks);
    }

    fn handle_try_block(
        &mut self,
        block: Node<'a>,
        exception: Option<String>,
        stack_trace: Option<String>,
    ) {
        self.scope.push();
        if let Some(name) = exception {
            self.scope.bind(&name, None);
        }
        if let Some(name) = stack_trace {
            self.scope.bind(&name, None);
        }
        self.push_seq(vec![VisitTask::Block(block), VisitTask::PopScope]);
    }

    fn handle_if(&mut self, node: Node<'a>) {
        let mut tasks = Vec::new();
        if let Some(cond) = node.child_by_field_name("condition") {
            tasks.push(VisitTask::Node(cond));
        }
        tasks.push(VisitTask::PushScope);
        let mut cursor = node.walk();
        for (i, child) in node.children(&mut cursor).enumerate() {
            if child.is_named()
                && node.field_name_for_child(i as u32).is_none()
                && is_pattern_node(child)
            {
                tasks.push(VisitTask::Pattern(child));
            }
        }
        if let Some(guard) = node.child_by_field_name("guard") {
            tasks.push(VisitTask::Node(guard));
        }
        if let Some(conseq) = node.child_by_field_name("consequence") {
            tasks.push(VisitTask::Node(conseq));
        }
        tasks.push(VisitTask::PopScope);
        if let Some(alt) = node.child_by_field_name("alternative") {
            tasks.push(VisitTask::Node(alt));
        }
        self.push_seq(tasks);
    }

    fn handle_switch_case(&mut self, node: Node<'a>) {
        let mut tasks = vec![VisitTask::PushScope];
        let mut cursor = node.walk();
        for child in node.named_children(&mut cursor) {
            if is_pattern_node(child) {
                tasks.push(VisitTask::Pattern(child));
            } else {
                tasks.push(VisitTask::Node(child));
            }
        }
        tasks.push(VisitTask::PopScope);
        self.push_seq(tasks);
    }

    fn handle_pattern(&mut self, pat: Node<'a>) {
        if is_comment_or_error(pat) {
            return;
        }
        match pat.kind() {
            "variable_pattern" => {
                let mut tasks = Vec::new();
                let mut cursor = pat.walk();
                let type_node = pat.named_children(&mut cursor).find(|c| c.kind() == "type");
                if let Some(ty) = type_node {
                    tasks.push(VisitTask::Type(ty));
                }
                if let Some(name_node) = pat.child_by_field_name("name") {
                    tasks.push(VisitTask::BindTypedLocal {
                        name: self.text(name_node),
                        type_node,
                    });
                }
                self.push_seq(tasks);
            }
            "object_pattern" => self.handle_object_pattern(pat),
            "constant_pattern" => {
                let mut cursor = pat.walk();
                let tasks = pat
                    .named_children(&mut cursor)
                    .map(VisitTask::Node)
                    .collect();
                self.push_seq(tasks);
            }
            _ => {
                let mut cursor = pat.walk();
                let tasks = pat
                    .named_children(&mut cursor)
                    .filter(|child| child.kind() != "label")
                    .map(|child| {
                        if is_pattern_node(child) {
                            VisitTask::Pattern(child)
                        } else {
                            VisitTask::Node(child)
                        }
                    })
                    .collect();
                self.push_seq(tasks);
            }
        }
    }

    fn handle_object_pattern(&mut self, pat: Node<'a>) {
        let mut cursor = pat.walk();
        let type_ids: Vec<Node<'_>> = pat
            .named_children(&mut cursor)
            .filter(|c| c.kind() == "type_identifier")
            .collect();
        self.resolve_type_id_pair(&type_ids);

        let mut tasks = Vec::new();
        let mut cursor = pat.walk();
        for child in pat.named_children(&mut cursor) {
            match child.kind() {
                "type_identifier" | "label" => {}
                "type_arguments" => tasks.push(VisitTask::Node(child)),
                _ if is_pattern_node(child) => tasks.push(VisitTask::Pattern(child)),
                _ => tasks.push(VisitTask::Node(child)),
            }
        }
        self.push_seq(tasks);
    }

    fn bind_type_parameters(&mut self, node: Node<'_>) {
        let mut cursor = node.walk();
        for child in node.named_children(&mut cursor) {
            if child.kind() == "type_parameters" {
                let mut tc = child.walk();
                for tp in child.named_children(&mut tc) {
                    if tp.kind() == "type_parameter"
                        && let Some(name_node) = tp.child_by_field_name("name")
                    {
                        self.scope.bind(self.text(name_node), None);
                    }
                }
            }
        }
    }

    fn handle_params(&mut self, params: Node<'a>) {
        let mut tasks = Vec::new();
        let mut cursor = params.walk();
        for child in params.named_children(&mut cursor) {
            match child.kind() {
                "formal_parameter" => tasks.push(VisitTask::Param(child)),
                "optional_formal_parameters" => {
                    let mut oc = child.walk();
                    for sub in child.named_children(&mut oc) {
                        if sub.kind() == "formal_parameter" {
                            tasks.push(VisitTask::Param(sub));
                        } else if !is_comment_or_error(sub) {
                            tasks.push(VisitTask::Node(sub));
                        }
                    }
                }
                _ => {}
            }
        }
        self.push_seq(tasks);
    }

    fn handle_single_param(&mut self, param: Node<'a>) {
        let mut tasks = Vec::new();
        let mut type_node = None;
        let mut param_name = None;
        let mut cursor = param.walk();
        for child in param.named_children(&mut cursor) {
            match child.kind() {
                "annotation" => tasks.push(VisitTask::Annotation(child)),
                "type" => {
                    tasks.push(VisitTask::Type(child));
                    type_node = Some(child);
                }
                "identifier" if param_name.is_none() => {
                    param_name = Some(self.text(child));
                }
                "field_formal_parameter" | "super_formal_parameter" => {
                    let mut fc = child.walk();
                    for sub in child.named_children(&mut fc) {
                        if sub.kind() == "type" {
                            tasks.push(VisitTask::Type(sub));
                            type_node = Some(sub);
                        } else if sub.kind() == "formal_parameter_list" {
                            tasks.push(VisitTask::PushScope);
                            tasks.push(VisitTask::Params(sub));
                            tasks.push(VisitTask::PopScope);
                        }
                    }
                    if let Some(name_node) = child.child_by_field_name("name") {
                        param_name = Some(self.text(name_node));
                    }
                }
                "formal_parameter_list" => {
                    tasks.push(VisitTask::PushScope);
                    tasks.push(VisitTask::Params(child));
                    tasks.push(VisitTask::PopScope);
                }
                _ => {}
            }
        }
        if let Some(name) = param_name {
            tasks.push(VisitTask::BindTypedLocal { name, type_node });
        }
        self.push_seq(tasks);
    }

    fn handle_annotation(&mut self, node: Node<'a>) {
        if let Some(name_node) = node.child_by_field_name("name") {
            match name_node.kind() {
                "identifier" => {
                    if let Some(sym) = self.scope.resolve_unqualified(self.text(name_node)) {
                        self.refs.push((line_of(name_node), sym));
                    }
                }
                "qualified_name" => {
                    let mut cursor = name_node.walk();
                    let parts: Vec<Node<'_>> = name_node.named_children(&mut cursor).collect();
                    if parts.len() == 2 {
                        let first = self.text(parts[0]);
                        let second = self.text(parts[1]);
                        if let Some(sym) = self.scope.resolve_prefix(first, second) {
                            self.refs.push((line_of(parts[1]), sym));
                        } else if let Some(sym) = self.scope.resolve_unqualified(first) {
                            self.refs.push((line_of(parts[0]), sym));
                            if let Some(msym) = self.scope.resolve_type_member(sym, second, true) {
                                self.refs.push((line_of(parts[1]), msym));
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        let mut tasks = Vec::new();
        let mut cursor = node.walk();
        for child in node.named_children(&mut cursor) {
            match child.kind() {
                "type_arguments" => tasks.push(VisitTask::Node(child)),
                "annotation_arguments" => {
                    let mut ac = child.walk();
                    for arg in child.named_children(&mut ac) {
                        if arg.kind() != "annotation_open_paren" {
                            tasks.push(VisitTask::Node(arg));
                        }
                    }
                }
                _ => {}
            }
        }
        self.push_seq(tasks);
    }

    fn handle_type(&mut self, ty: Node<'a>) {
        let mut cursor = ty.walk();
        let type_ids: Vec<Node<'_>> = ty
            .named_children(&mut cursor)
            .filter(|c| c.kind() == "type_identifier")
            .collect();
        if !type_ids.is_empty() {
            self.resolve_type_id_pair(&type_ids);
        }
        let mut cursor = ty.walk();
        let tasks = ty
            .named_children(&mut cursor)
            .filter(|child| child.kind() != "type_identifier")
            .map(VisitTask::Node)
            .collect();
        self.push_seq(tasks);
    }

    fn collect_type_args(&self, ty: Node<'a>, tasks: &mut Vec<VisitTask<'a>>) {
        let mut cursor = ty.walk();
        for child in ty.named_children(&mut cursor) {
            if child.kind() == "type_arguments" {
                tasks.push(VisitTask::Node(child));
            }
        }
    }

    fn resolve_type_head(&mut self, ty: Node<'_>) -> Option<Symbol> {
        let mut cursor = ty.walk();
        let type_ids: Vec<Node<'_>> = ty
            .named_children(&mut cursor)
            .filter(|c| c.kind() == "type_identifier")
            .collect();
        self.resolve_type_id_pair(&type_ids)
    }

    fn resolve_type_symbol_only(&self, ty: Node<'_>) -> Option<Symbol> {
        let mut cursor = ty.walk();
        let type_ids: Vec<Node<'_>> = ty
            .named_children(&mut cursor)
            .filter(|c| c.kind() == "type_identifier")
            .collect();
        let sym = match type_ids.as_slice() {
            [single] => self.scope.resolve_unqualified(self.text(*single)),
            [prefix, name] => self
                .scope
                .resolve_prefix(self.text(*prefix), self.text(*name)),
            _ => None,
        }?;
        self.scope.is_type_symbol(sym).then_some(sym)
    }

    fn resolve_type_id_pair(&mut self, type_ids: &[Node<'_>]) -> Option<Symbol> {
        match type_ids {
            [single] => {
                let sym = self.scope.resolve_unqualified(self.text(*single))?;
                self.refs.push((line_of(*single), sym));
                Some(sym)
            }
            [prefix, name] => {
                let sym = self
                    .scope
                    .resolve_prefix(self.text(*prefix), self.text(*name))?;
                self.refs.push((line_of(*name), sym));
                Some(sym)
            }
            _ => None,
        }
    }

    fn handle_constructor_invocation(&mut self, node: Node<'a>) {
        let mut cursor = node.walk();
        let type_ids: Vec<Node<'_>> = node
            .named_children(&mut cursor)
            .filter(|c| c.kind() == "type_identifier")
            .collect();
        if let Some(sym) = self.resolve_type_id_pair(&type_ids) {
            let ctor_node = node.child_by_field_name("constructor");
            let ctor_name = ctor_node.map(|n| self.text(n)).unwrap_or("new");
            let ctor_line = ctor_node.map_or_else(|| line_of(node), line_of);
            if let Some(msym) = self.scope.resolve_type_member(sym, ctor_name, true) {
                self.refs.push((ctor_line, msym));
            }
        }
        let mut cursor = node.walk();
        let tasks = node
            .named_children(&mut cursor)
            .filter(|child| matches!(child.kind(), "type_arguments" | "arguments"))
            .map(VisitTask::Node)
            .collect();
        self.push_seq(tasks);
    }

    fn handle_member_chain(&mut self, node: Node<'a>) {
        // Unwind nested `member_expression` / `null_aware_member_expression` into root + properties.
        let mut props: Vec<Node<'_>> = Vec::new();
        let mut cur = node;
        while matches!(
            cur.kind(),
            "member_expression" | "null_aware_member_expression"
        ) {
            if let Some(prop) = cur.child_by_field_name("property") {
                props.push(prop);
            }
            let Some(obj) = cur.child_by_field_name("object") else {
                return;
            };
            cur = obj;
        }
        props.reverse();

        if cur.kind() == "identifier" {
            let head = self.text(cur);
            if let Some(local) = self.scope.lookup_local(head) {
                if let Some(ty_sym) = local.known_type
                    && let Some(&first_prop) = props.first()
                    && let Some(msym) =
                        self.scope
                            .resolve_type_member(ty_sym, self.text(first_prop), false)
                {
                    self.refs.push((line_of(first_prop), msym));
                }
                return;
            }
            if !self.scope.is_shadowed_by_member(head) {
                if let Some(sym) = self.scope.resolve_unqualified(head) {
                    self.refs.push((line_of(cur), sym));
                    if let Some(&first_prop) = props.first()
                        && self.scope.is_type_symbol(sym)
                        && let Some(msym) =
                            self.scope
                                .resolve_type_member(sym, self.text(first_prop), true)
                    {
                        self.refs.push((line_of(first_prop), msym));
                    }
                    return;
                }
                if let Some(&first_prop) = props.first()
                    && let Some(sym) = self.scope.resolve_prefix(head, self.text(first_prop))
                {
                    self.refs.push((line_of(first_prop), sym));
                    if let Some(&second_prop) = props.get(1)
                        && self.scope.is_type_symbol(sym)
                        && let Some(msym) =
                            self.scope
                                .resolve_type_member(sym, self.text(second_prop), true)
                    {
                        self.refs.push((line_of(second_prop), msym));
                    }
                    return;
                }
            }
            return;
        }

        // Receiver is a complex expression (e.g. `foo().bar` or `Foo().bar`): visit receiver only;
        // never resolve `.bar` against top-level scope.
        self.stack.push(VisitTask::Node(cur));
    }

    fn infer_expr_type(&self, expr: Node<'_>) -> Option<Symbol> {
        match expr.kind() {
            "new_expression" | "const_object_expression" => {
                let ty = expr.child_by_field_name("type")?;
                self.resolve_type_symbol_only(ty)
            }
            "constructor_invocation" => {
                let mut cursor = expr.walk();
                let type_ids: Vec<Node<'_>> = expr
                    .named_children(&mut cursor)
                    .filter(|c| c.kind() == "type_identifier")
                    .collect();
                let sym = match type_ids.as_slice() {
                    [single] => self.scope.resolve_unqualified(self.text(*single)),
                    [prefix, name] => self
                        .scope
                        .resolve_prefix(self.text(*prefix), self.text(*name)),
                    _ => None,
                }?;
                self.scope.is_type_symbol(sym).then_some(sym)
            }
            "call_expression" => {
                let func = expr.child_by_field_name("function")?;
                if func.kind() == "identifier" {
                    let sym = self.scope.resolve_unqualified(self.text(func))?;
                    return self.scope.is_type_symbol(sym).then_some(sym);
                }
                if matches!(
                    func.kind(),
                    "member_expression" | "null_aware_member_expression"
                ) {
                    let obj = func.child_by_field_name("object")?;
                    let prop = func.child_by_field_name("property")?;
                    if obj.kind() == "identifier" {
                        if let Some(sym) =
                            self.scope.resolve_prefix(self.text(obj), self.text(prop))
                        {
                            return self.scope.is_type_symbol(sym).then_some(sym);
                        }
                        if let Some(sym) = self.scope.resolve_unqualified(self.text(obj))
                            && self.scope.is_type_symbol(sym)
                            && self
                                .scope
                                .resolve_constructor(sym, self.text(prop))
                                .is_some()
                        {
                            return Some(sym);
                        }
                    }
                }
                None
            }
            _ => None,
        }
    }

    fn handle_string_interpolations(&mut self, lit: Node<'a>) {
        let mut subs = Vec::new();
        let mut walk_stack = vec![lit];
        while let Some(node) = walk_stack.pop() {
            if node.kind() == "template_substitution" {
                let mut cursor = node.walk();
                for child in node.named_children(&mut cursor) {
                    subs.push(VisitTask::Node(child));
                }
                continue;
            }
            let mut cursor = node.walk();
            let children: Vec<_> = node.named_children(&mut cursor).collect();
            for child in children.into_iter().rev() {
                walk_stack.push(child);
            }
        }
        self.push_seq(subs);
    }
}

fn push_initializer_tasks<'a>(initializers: Node<'a>, tasks: &mut Vec<VisitTask<'a>>) {
    let mut ic = initializers.walk();
    for entry in initializers.named_children(&mut ic) {
        let mut ec = entry.walk();
        for sub in entry.named_children(&mut ec) {
            match sub.kind() {
                "field_initializer" => {
                    if let Some(val) = sub.child_by_field_name("value") {
                        tasks.push(VisitTask::Node(val));
                    }
                }
                "assertion" => {
                    let mut ac = sub.walk();
                    for expr in sub.named_children(&mut ac) {
                        tasks.push(VisitTask::Node(expr));
                    }
                }
                "arguments" => tasks.push(VisitTask::Node(sub)),
                _ => {}
            }
        }
    }
}

fn push_redirection_tasks<'a>(redirection: Node<'a>, tasks: &mut Vec<VisitTask<'a>>) {
    let mut rc = redirection.walk();
    for sub in redirection.named_children(&mut rc) {
        if sub.kind() == "arguments" {
            tasks.push(VisitTask::Node(sub));
        }
    }
}

fn is_pattern_node(node: Node<'_>) -> bool {
    matches!(
        node.kind(),
        "variable_pattern"
            | "object_pattern"
            | "record_pattern"
            | "list_pattern"
            | "map_pattern"
            | "cast_pattern"
            | "null_assert_pattern"
            | "null_check_pattern"
            | "constant_pattern"
    )
}
