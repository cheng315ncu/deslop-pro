//! Pure, per-file syntax extraction summary produced by Stage 2 (Tree-sitter).
//! Contains zero Tree-sitter lifetimes or cross-file pointers so Stage 2 runs
//! completely in parallel across files.

use std::collections::BTreeMap;

use crate::model::Language;
use crate::model::{ItemKind, NodeId};

/// File-local identifier for a declaration inside a `FileSummary`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct LocalDeclId(pub u32);

/// File-local identifier for an inline module declared inside a file (e.g. Rust `mod inner { ... }`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct LocalModId(pub u32);

/// Which module scope inside a file an import/declaration/reference lives in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ModuleScope {
    /// The file's own root module (`FileSummary::module_id`).
    FileRoot,
    /// An inline module declared within this file.
    Inline(LocalModId),
}

#[derive(Debug, Clone)]
pub struct InlineModuleDecl {
    pub local_id: LocalModId,
    /// The line its declaration starts on.
    pub line: u32,
    pub parent: ModuleScope,
    pub name: String,
    pub is_test: bool,
}

#[derive(Debug, Clone)]
pub struct FileSummary {
    /// Workspace-relative `/`-separated path.
    pub file_path: String,
    /// Owning module in `WorkspaceLayout::tree`.
    pub module_id: NodeId,
    pub language: Language,
    pub is_test: bool,
    pub lines: usize,
    pub inline_modules: Vec<InlineModuleDecl>,
    /// Unrestricted Rust module declarations and use items.
    pub rust_public_modules: Vec<(ModuleScope, String)>,
    pub rust_public_imports: Vec<usize>,
    pub imports: Vec<RawImport>,
    /// Local declarations exported under another name: `(local_name, exported_name)`.
    pub export_aliases: Vec<(String, String)>,
    pub decls: Vec<ItemDecl>,
    pub lookups: Option<crate::model::Lookups>,
    pub boolean_signatures: Vec<(ModuleScope, crate::model::BooleanSignature)>,
    pub parrot_comments: Vec<(ModuleScope, crate::model::ParrotComment)>,
    pub structural_bodies: Vec<(ModuleScope, crate::model::StructuralBody)>,
    pub refs: Vec<RawRef>,
    pub hollow_tests: HollowTests,
    pub swallowed_error_sites: Vec<(ModuleScope, crate::model::CodeSite)>,
    pub silent_fallback_sites: Vec<(ModuleScope, crate::model::CodeSite)>,
}

/// What the `hollow-test` scan of one file found.
#[derive(Debug, Clone, Default)]
pub struct HollowTests {
    /// Tests with no assertion, each with the functions defined elsewhere that
    /// it passed an observed value to: one of them may assert for it.
    pub sites: Vec<(ModuleScope, crate::model::CodeSite, Vec<String>)>,
    /// Functions that assert on their parameters, by name.
    pub assertion_helpers: Vec<String>,
}

impl HollowTests {
    pub fn extend(&mut self, other: Self) {
        self.sites.extend(other.sites);
        self.assertion_helpers.extend(other.assertion_helpers);
    }
}

impl FileSummary {
    pub fn push_decl(
        &mut self,
        line: Option<u32>,
        name: String,
        kind: ItemKind,
        parent: Option<LocalDeclId>,
    ) -> LocalDeclId {
        let id =
            LocalDeclId(u32::try_from(self.decls.len()).expect("fewer than 2^32 declarations"));
        self.decls.push(ItemDecl {
            line,
            local_id: id,
            scope: ModuleScope::FileRoot,
            name,
            kind,
            parent_decl: parent,
            impl_target: None,
            impl_trait: None,
            contract: None,
            contract_public: false,
            bases: Vec::new(),
            type_params: Vec::new(),
            abstract_method: false,
            is_exported: false,
            is_default_export: false,
            trait_impl: false,
            takes_self: false,
            self_is_shared_ref: false,
            holds_nothing: false,
            is_test: self.is_test,
            clock_paused: false,
            type_annotation: None,
            signature: None,
            making: None,
            body_summary: None,
        });
        id
    }
}

#[derive(Debug, Clone)]
pub struct RawImport {
    pub scope: ModuleScope,
    /// Language-specific module path segments (e.g. Rust `["crate", "kinds", "Kind"]`).
    pub path_segments: Vec<String>,
    /// The module specifier as written, for a language that resolves
    /// paths through a resolver rather than a module tree: `"./ring"`.
    pub raw_specifier: Option<String>,
    pub kind: ImportKind,
    /// True for `pub use ...` or `export ... from '...'`.
    pub is_reexport: bool,
}

#[derive(Debug, Clone)]
pub enum ImportKind {
    /// Named symbol import: `use a::b::Foo as Bar`,
    /// `import { Foo as Bar } from './b'`.
    Named { name: String, alias: Option<String> },
    /// Default import: `import Foo from './b'`.
    Default { alias: String },
    /// Namespace/module import: `use a::b as ns`, `use a::b` (module),
    /// `import * as ns from './b'`.
    Namespace { alias: String },
    /// Wildcard import: `use a::b::*`, `export * from './a'`.
    Glob,
    /// Side-effect only import: `import './setup'`.
    SideEffect,
}

/// Simplified type expression extracted from signatures/annotations for local type propagation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TypeExpr {
    /// Primary path segments of the outermost type (e.g. `["Queue"]`, `["crate", "q", "Queue"]`, `["Option"]`).
    pub path: Vec<String>,
    /// Generic type arguments (e.g. for `Option<Arc<Queue>>`, args contain `Arc<Queue>`).
    pub args: Vec<TypeExpr>,
    /// True if written as a shared reference (`&T`) rather than `&mut T` or owned `T`.
    pub is_shared_ref: bool,
    /// True if written as a mutable reference (`&mut T`).
    pub is_mut_ref: bool,
}

impl TypeExpr {
    pub fn simple(name: impl Into<String>) -> Self {
        Self {
            path: vec![name.into()],
            args: Vec::new(),
            is_shared_ref: false,
            is_mut_ref: false,
        }
    }

    /// The generic arguments as written, `<u8, Vec<T>>`, if there are any.
    pub fn written_args(&self) -> Option<String> {
        (!self.args.is_empty()).then(|| {
            let args: Vec<String> = self.args.iter().map(TypeExpr::written).collect();
            format!("<{}>", args.join(", "))
        })
    }

    /// The type as written, without its leading path: `&mut Vec<u8>`.
    pub fn written(&self) -> String {
        let reference = match (self.is_shared_ref, self.is_mut_ref) {
            (true, _) => "&",
            (_, true) => "&mut ",
            _ => "",
        };
        let name = self.path.last().map_or("_", String::as_str);
        let args = self.written_args().unwrap_or_default();
        format!("{reference}{name}{args}")
    }

    pub fn from_path(path: Vec<String>) -> Self {
        Self {
            path,
            args: Vec::new(),
            is_shared_ref: false,
            is_mut_ref: false,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ParamDecl {
    pub name: String,
    pub ty: Option<TypeExpr>,
    /// True when a caller may leave it out (`tag?: number`).
    pub optional: bool,
}

#[derive(Debug, Clone)]
pub struct FunctionSig {
    pub params: Vec<ParamDecl>,
    pub return_type: Option<TypeExpr>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContractKind {
    Nominal,
    Structural,
    Protocol,
}

#[derive(Debug, Clone)]
pub struct ItemDecl {
    pub line: Option<u32>,
    pub local_id: LocalDeclId,
    pub scope: ModuleScope,
    /// Bare name (e.g. `Queue`, `push`, `items`). For `ItemKind::Impl`, may be empty or target name.
    pub name: String,
    pub kind: ItemKind,
    /// Enclosing type/impl/variant declaration in the same file, if any.
    pub parent_decl: Option<LocalDeclId>,
    /// For `ItemKind::Impl`: the type being implemented (e.g. `["Queue"]` or `["crate", "q", "Queue"]`).
    pub impl_target: Option<TypeExpr>,
    /// For `ItemKind::Impl`: `Some(...)` if this is a trait implementation (`impl Trait for Type`).
    pub impl_trait: Option<TypeExpr>,
    pub contract: Option<ContractKind>,
    pub contract_public: bool,
    /// Declared supertypes: a class's bases, a Go struct's embedded types, or
    /// the contract a TypeScript value is annotated with when it implements it inline.
    pub bases: Vec<TypeExpr>,
    /// Names of the generic parameters a contract or `impl` declares.
    pub type_params: Vec<String>,
    pub abstract_method: bool,
    pub is_exported: bool,
    pub is_default_export: bool,
    pub trait_impl: bool,
    pub takes_self: bool,
    /// True when the method's receiver is immutable (`&self`).
    pub self_is_shared_ref: bool,
    pub holds_nothing: bool,
    pub is_test: bool,
    /// A test whose runtime starts with its clock paused:
    /// `#[tokio::test(start_paused = true)]`.
    pub clock_paused: bool,
    /// Declared type for `Field` or `Constant`.
    pub type_annotation: Option<TypeExpr>,
    /// Signature for `Function`.
    pub signature: Option<FunctionSig>,
    /// For a Go function without a receiver that returns a type written
    /// without a package: how it makes what it returns.
    pub making: Option<Making>,
    /// Body analysis summary for `Function`.
    pub body_summary: Option<FunctionBodySummary>,
}

/// The return paths of a Go function that might construct a package type.
#[derive(Debug, Clone, Default)]
pub struct Making {
    /// Each result's type, when it is written without a package as `T`, `*T`
    /// or `T[K]`.
    pub results: Vec<Option<String>>,
    /// What each `return` gives back, one for each result; nothing for a bare
    /// `return`. Those of function literals are theirs.
    pub returns: Vec<Vec<Made>>,
    /// Initializers keyed by declaration offset. A reassignment or an address taken
    /// prevents treating the initializer as the only possible value.
    pub locals: BTreeMap<usize, Made>,
}

/// What made a value a Go function returns or binds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Made {
    /// `T{..}`, `&T{..}` or `new(T)`, with `T` written without a package.
    New(String),
    /// Result `index` of a call of a function named without a package.
    Call {
        function: String,
        index: usize,
    },
    /// Byte offset of the local declaration in this file.
    Local(usize),
    Nil,
    Other,
}

/// Receiver of a member access or method call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReceiverExpr {
    /// `self`.
    SelfValue,
    /// Local variable or parameter name (`q`).
    Local(String),
    /// Path/static receiver (`Queue`, `crate::q::Queue`, `ns`).
    Path(Vec<String>),
    /// Chained field access (`self.ring`, `q.inner.buf`).
    FieldChain {
        base: Box<ReceiverExpr>,
        fields: Vec<String>,
    },
    /// Result of a call (`create_queue()`, `q.ring()`).
    CallResult { callee: Box<CalleeExpr> },
    /// Unanalyzable complex expression.
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CalleeExpr {
    Path(Vec<String>),
    Method {
        receiver: ReceiverExpr,
        method: String,
    },
}

#[derive(Debug, Clone)]
pub enum InitExpr {
    StructLiteral(Vec<String>),
    Call(CalleeExpr),
    FieldChain {
        base: ReceiverExpr,
        fields: Vec<String>,
    },
    /// Element `index` of a tuple returned by calling `callee` (`let (a, b) = f()`).
    TupleElement {
        callee: CalleeExpr,
        index: usize,
    },
    /// Payload `index` of a tuple enum variant (`match x { Enum::Var(v) => .. }`).
    VariantPayload {
        path: Vec<String>,
        index: usize,
    },
    Var(String),
}

#[derive(Debug, Clone)]
pub struct LocalBinding {
    pub name: String,
    pub declared_type: Option<TypeExpr>,
    pub init: Option<InitExpr>,
}

#[derive(Debug, Clone)]
pub struct ForwardingCandidate {
    pub callee: CalleeExpr,
    /// Field names traversed on `self`/`this` as receiver (e.g. `["inner"]` for `self.inner.push(x)`).
    pub self_fields: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct AccessorFieldOp {
    pub field_name: String,
    /// True if written/mutably-lent/method-called; false if only copied or shared-borrowed.
    pub is_lent_or_written: bool,
    /// True if the body took a shared borrow (`&self.field`, `self.field.as_slice()`);
    /// resolved against plain-data field types in `wrappers` so plain borrows count as copies.
    pub is_shared_borrow: bool,
    /// True if overwritten (`self.x = val`).
    pub is_write: bool,
}

#[derive(Debug, Clone)]
pub struct AccessorCandidate {
    pub ops: Vec<AccessorFieldOp>,
    /// True if the method takes `self` by value (giving or taking fields whole).
    pub takes_self_by_value: bool,
    /// True if the method takes `&self`, returns a type that points nowhere,
    /// and neither writes nor calls a parameter (e.g. `fn get(&self, i: usize) -> u32 { self.v[i] }`).
    pub returns_copies: bool,
    /// True if the body overwrites through interior mutability, calls a
    /// parameter, or returns a mutable borrow, guard, or raw pointer.
    pub lends_to_write: bool,
}

impl AccessorCandidate {
    /// The candidate of a language without borrow syntax, where only an
    /// overwrite lends or writes a field: one `(field, written, returned)` per access.
    pub fn from_overwrites(accesses: &[(&str, bool, bool)]) -> Option<Self> {
        if !accesses
            .iter()
            .any(|(_, write, returned)| *write || *returned)
        {
            return None;
        }
        let mut ops: Vec<AccessorFieldOp> = Vec::new();
        for &(field, write, _) in accesses {
            if let Some(existing) = ops.iter_mut().find(|entry| entry.field_name == field) {
                existing.is_lent_or_written |= write;
                existing.is_write |= write;
            } else {
                ops.push(AccessorFieldOp {
                    field_name: field.to_owned(),
                    is_lent_or_written: write,
                    is_shared_borrow: false,
                    is_write: write,
                });
            }
        }
        Some(Self {
            ops,
            takes_self_by_value: false,
            returns_copies: false,
            lends_to_write: false,
        })
    }
}

#[derive(Debug, Clone)]
pub struct ParameterForward {
    pub parameter: String,
    pub callee: CalleeExpr,
    pub slot: ArgumentSlot,
}

#[derive(Debug, Clone)]
pub enum ArgumentSlot {
    Position(usize),
    Keyword(String),
}

#[derive(Debug, Clone, Default)]
pub struct FunctionBodySummary {
    pub parameter_forwards: Vec<ParameterForward>,
    pub locals: Vec<LocalBinding>,
    /// True if the body performs computation (operators, control flow, macros, non-pass calls).
    pub computes: bool,
    /// Where the source file writes the string the body returns, if it formats
    /// one: the expression, and the value of each local that only it uses.
    pub formatted_return: Vec<std::ops::Range<usize>>,
    pub forwarding_candidate: Option<ForwardingCandidate>,
    pub accessor_candidate: Option<AccessorCandidate>,
}

/// Pure syntactic access context at a member/field reference site.
/// Frontends emit only syntax; `resolve` combines this with field types to compute `Reference::copies`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccessMode {
    /// Plain value read / copy (`let x = q.count`, `q.x + 1`).
    CopyOrRead,
    /// Shared read-only borrow (`&q.name`): `copies = true` for plain data types, `false` for structs/collections.
    SharedBorrow,
    /// Non-mutating method call on the field (`q.x.foo()`): `copies = true` only for primitive/plain values.
    MethodCall,
    /// Write, `&mut` borrow, indexing, mutating call, or reaching into the field (`copies = false`).
    Work,
    /// Naming a field to give it its value in a struct literal (`Point { x: 1 }`),
    /// which copies nothing out of it (`copies = true`).
    Initialize,
}

#[derive(Debug, Clone)]
pub enum RawRefKind {
    /// A workspace frontend already selected one unambiguous declaration.
    Bound { file: usize, decl: LocalDeclId },
    /// Path or identifier reference: `Queue`, `Queue::new`, `crate::a::foo`, `helper`.
    Path(Vec<String>),
    /// Member/field/method access: `q.items`, `q.push(...)`, `self.inner`.
    MemberAccess {
        receiver: ReceiverExpr,
        member: String,
        is_call: bool,
    },
}

#[derive(Debug, Clone)]
pub struct RawRef {
    /// Start of the reference in the source file, in bytes.
    pub byte: usize,
    pub line: u32,
    pub scope: ModuleScope,
    pub holder: Option<LocalDeclId>,
    /// Declaration of the local through which Go code accesses this field.
    pub receiver_binding: Option<usize>,
    pub kind: RawRefKind,
    pub access: AccessMode,
    pub is_test: bool,
    /// What it names is called, and the call's last argument is written as
    /// zero: `sleep(0)`, `setTimeout(done, 0)`, `Duration::ZERO`.
    pub last_argument_zero: bool,
}
