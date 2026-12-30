//! Intermediate syntax representation and low-level tree-sitter helpers for
//! Kotlin extraction.

use std::collections::HashSet;

use tree_sitter::Node;

use super::super::ItemKind;

pub(super) const TYPE_NODE_KINDS: [&str; 6] = [
    "user_type",
    "nullable_type",
    "not_nullable_type",
    "function_type",
    "parenthesized_type",
    "dynamic",
];

/// Parsed syntax summary for one `.kt` file.
#[derive(Debug, Default)]
pub(in super::super) struct ParsedFile {
    pub has_parse_error: bool,
    pub imports: Vec<RawImport>,
    pub decls: Vec<RawDecl>,
    pub signatures: Vec<RawSignature>,
    pub refs: Vec<RawRef>,
}

#[derive(Debug, Clone)]
pub(in super::super) struct RawImport {
    /// Full dotted segments (without trailing `*`).
    pub segments: Vec<String>,
    /// True for `import pkg.*`.
    pub wildcard: bool,
    /// Alias from `import a.b.C as D` (for non-wildcard imports).
    pub alias: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in super::super) enum Visibility {
    Public,
    Internal,
    Private,
    Protected,
}

#[derive(Debug, Clone)]
pub(in super::super) struct RawType {
    /// Unqualified or qualified path segments (`["List"]` or `["com", "foo", "Bar"]`).
    pub path: Vec<String>,
    pub nullable: bool,
}

#[derive(Debug, Clone)]
pub(in super::super) struct ParamType {
    pub ty: Option<RawType>,
    pub is_vararg: bool,
}

#[derive(Debug, Clone)]
pub(in super::super) struct RawSignature {
    pub decl_index: usize,
    pub name: String,
    pub line: u32,
    pub arity: usize,
    pub booleans: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in super::super) enum CallShape {
    Value,
    Call(usize),
}

#[derive(Debug, Clone)]
pub(in super::super) struct RawDecl {
    /// Index in `ParsedFile::decls` of enclosing owner type (`class`/`object`/`interface`),
    /// if any. Companion object members use the enclosing class as owner (with
    /// `companion_name = Some(...)`).
    pub owner: Option<usize>,
    /// Full owner chain segments within the file (e.g. `["Outer", "Inner"]`).
    pub owner_path: Vec<String>,
    /// Simple declaration name (`push`, `LIMIT`, `Inner`).
    pub bare_name: String,
    /// Name emitted to `Project::declare` (`Queue::push`, `LIMIT`, `Queue::Inner`).
    pub declared_name: String,
    pub line: u32,
    pub kind: ItemKind,
    pub visibility: Visibility,
    pub is_static: bool,
    pub is_expect: bool,
    pub is_actual: bool,
    pub is_object: bool,
    /// For members of a `companion object [Name]`, stores `Some("Companion")` or `Some("Name")`.
    pub companion_name: Option<String>,
    /// For extension functions/properties: receiver type (`fun Foo.bar()`).
    pub receiver_type: Option<RawType>,
    /// Declared or trivially inferred type (for fields/constants/typealiases) or return type (for functions).
    pub value_type: Option<RawType>,
    /// Initializer expression for properties whose type depends on call/member resolution.
    pub init: Option<InitValue>,
    /// Supertypes of a class/interface/object.
    pub supertypes: Vec<RawType>,
    /// Declared parameter types and `vararg` flags for functions.
    pub param_types: Vec<ParamType>,
    /// Call arity range for functions (excluding extension receiver).
    pub min_arity: usize,
    pub max_arity: usize,
    /// True if declaration is a function with a parameter list.
    pub is_callable: bool,
}

#[derive(Debug, Clone)]
pub(in super::super) struct LocalBinding {
    pub name: String,
    pub ty: Option<RawType>,
    pub init: Option<InitValue>,
}

#[derive(Debug, Clone)]
pub(in super::super) enum InitValue {
    /// A constructor call or simple/qualified call whose return type may resolve.
    Call {
        receiver: Option<Box<ExprRef>>,
        name: String,
        segments: Vec<String>,
        arg_count: usize,
    },
    /// Property/field read chain (`a.b` or `this.q`).
    Member {
        receiver: Box<ExprRef>,
        name: String,
    },
    /// Copy of another local/identifier (`val y = x`).
    Name(String),
    /// Known literal or builder type.
    KnownType(RawType),
}

#[derive(Debug, Clone)]
pub(in super::super) enum ExprRef {
    This {
        label: Option<String>,
    },
    Super,
    Name(String),
    Member {
        receiver: Box<ExprRef>,
        name: String,
    },
    Call {
        receiver: Option<Box<ExprRef>>,
        name: String,
        arg_count: usize,
    },
    /// Non-resolvable expression with an optionally known static type (e.g. literal).
    Typed(RawType),
    Unknown,
}

#[derive(Debug, Clone)]
pub(in super::super) struct EnclosingCtx {
    /// Snapshot of enclosing classes (innermost last) for implicit `this` / companion lookup.
    pub owners: Vec<OwnerSnapshot>,
    /// Enclosing extension receiver type, if inside an extension function/property.
    pub extension_receiver: Option<RawType>,
    /// True when the immediate site cannot access an instance `this` of the innermost owner.
    pub static_context: bool,
}

#[derive(Debug, Clone)]
pub(in super::super) enum RawRefKind {
    /// Simple or qualified type reference (`Queue`, `com.example.Queue`).
    TypePath {
        segments: Vec<String>,
        /// Type parameters currently in scope that shadow bare names.
        in_type_params: Vec<String>,
    },
    /// Bare value/callable identifier (`LIMIT`, `helper`, `foo()`).
    Bare {
        name: String,
        call: CallShape,
        enclosing: EnclosingCtx,
    },
    /// Qualified path / member / method access (`a.b.Foo`, `q.push(x)`, `this.items`, `a to b`).
    Member {
        expr: ExprRef,
        member: String,
        call: CallShape,
        enclosing: EnclosingCtx,
    },
    /// Callable reference (`::foo`, `Owner::member`).
    CallableRef {
        target: Option<ExprRef>,
        name: String,
        enclosing: EnclosingCtx,
    },
}

#[derive(Debug, Clone)]
pub(in super::super) struct OwnerSnapshot {
    pub decl_index: usize,
    pub path: Vec<String>,
    /// True only for `inner class` declarations, which capture an outer class instance.
    pub is_inner: bool,
}

#[derive(Debug, Clone)]
pub(in super::super) struct RawRef {
    pub line: u32,
    pub kind: RawRefKind,
    /// All enclosing owner declaration indices (outermost to innermost).
    pub enclosing_owner_ids: Vec<usize>,
    /// Local variables / parameters / local functions / local types in scope,
    /// including untyped shadowing entries.
    pub locals: Vec<LocalBinding>,
    /// Names shadowed by any local binding for O(1) bare-lookup checks.
    pub shadowed_names: HashSet<String>,
    /// Receiver types of enclosing lambdas with implicit `this` (innermost last).
    pub lambda_receivers: Vec<Option<RawType>>,
}

#[derive(Debug, Default)]
pub(super) struct Scope {
    pub locals: Vec<LocalBinding>,
    pub names: HashSet<String>,
}

pub(in super::super) fn flatten_expr_segments(expr: &ExprRef, out: &mut Vec<String>) -> bool {
    match expr {
        ExprRef::Name(n) => {
            out.push(n.clone());
            true
        }
        ExprRef::Member { receiver, name } => {
            if flatten_expr_segments(receiver, out) {
                out.push(name.clone());
                true
            } else {
                false
            }
        }
        _ => false,
    }
}

pub(super) fn simple_type(name: &str) -> RawType {
    RawType {
        path: vec![name.to_owned()],
        nullable: false,
    }
}

pub(super) fn node_text<'a>(source: &'a str, node: Node<'_>) -> &'a str {
    source.get(node.byte_range()).unwrap_or("")
}

pub(super) fn unquote(name: &str) -> String {
    name.trim().trim_matches('`').to_owned()
}

pub(super) fn line_of(node: Node<'_>) -> u32 {
    (node.start_position().row as u32).saturating_add(1)
}

pub(super) fn def_line(node: Node<'_>) -> u32 {
    let mut cursor = node.walk();
    let start = node
        .children(&mut cursor)
        .find(|c| c.kind() != "modifiers" && !is_comment(*c));
    start.map_or_else(|| line_of(node), line_of)
}

pub(super) fn has_keyword(source: &str, node: Node<'_>, keyword: &str) -> bool {
    let mut cursor = node.walk();
    node.children(&mut cursor)
        .any(|c| !c.is_named() && node_text(source, c) == keyword)
}

pub(super) fn named_children(node: Node<'_>) -> Vec<Node<'_>> {
    let mut cursor = node.walk();
    node.named_children(&mut cursor)
        .filter(|child| !is_comment(*child))
        .collect()
}

pub(super) fn is_comment(node: Node<'_>) -> bool {
    node.kind().contains("comment")
}

pub(super) fn is_binary_expr(kind: &str) -> bool {
    matches!(
        kind,
        "additive_expression"
            | "multiplicative_expression"
            | "comparison_expression"
            | "equality_expression"
            | "conjunction_expression"
            | "disjunction_expression"
            | "elvis_expression"
            | "range_expression"
    )
}
