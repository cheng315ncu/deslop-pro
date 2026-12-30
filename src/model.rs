//! The plain model the graph is built from: the hierarchy of packages and
//! modules ([`Tree`]), the workspace's files, the items they define and what
//! each is written for, every reference from code to an item outside import
//! declarations, the functions that only wrap others, and the calls by which
//! tests use the real clock.

use std::collections::HashMap;

/// The source language a file is written in: the frontend that reads it and
/// the model it fills.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Language {
    Rust,
    TypeScript,
    Go,
    Python,
    Kotlin,
    Dart,
    C,
    Cpp,
}

impl Language {
    pub const ALL: &[Language] = &[
        Language::Rust,
        Language::TypeScript,
        Language::Go,
        Language::Python,
        Language::Kotlin,
        Language::Dart,
        Language::C,
        Language::Cpp,
    ];

    pub fn experimental(self) -> bool {
        matches!(self, Self::Kotlin | Self::Dart | Self::C | Self::Cpp)
    }

    /// The language `name` writes: its name, or the alias a flag or a file
    /// extension uses.
    pub fn parse(name: &str) -> Option<Language> {
        Language::ALL.iter().copied().find(|language| {
            name.eq_ignore_ascii_case(language.name())
                || language
                    .aliases()
                    .iter()
                    .any(|alias| name.eq_ignore_ascii_case(alias))
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            Language::Rust => "rust",
            Language::TypeScript => "typescript",
            Language::Go => "go",
            Language::Python => "python",
            Language::Kotlin => "kotlin",
            Language::Dart => "dart",
            Language::C => "c",
            Language::Cpp => "cpp",
        }
    }

    /// Alternative names accepted by flags and file extensions.
    pub fn aliases(self) -> &'static [&'static str] {
        match self {
            Language::Rust => &["rs"],
            Language::TypeScript => &["ts", "javascript", "js"],
            Language::Go => &["golang"],
            Language::Python => &["py"],
            Language::Kotlin => &["kt"],
            Language::Cpp => &["c++"],
            Language::Dart | Language::C => &[],
        }
    }

    /// What a module's path puts between its levels: `my_crate::kinds`,
    /// `app/src/queue`, `app.queue`.
    pub fn separator(self) -> &'static str {
        match self {
            Language::Rust => "::",
            Language::TypeScript | Language::Go | Language::C | Language::Cpp | Language::Dart => {
                "/"
            }
            Language::Python | Language::Kotlin => ".",
        }
    }

    /// Whether values of the language are references to objects, so that
    /// passing one on hands out the object itself. Rust and Go pass structs
    /// by value (Go reference types — pointers, slices, maps, channels — are
    /// handled explicitly).
    pub fn objects_passed_by_ref(self) -> bool {
        match self {
            Language::Rust | Language::Go | Language::C | Language::Cpp => false,
            Language::TypeScript | Language::Python | Language::Kotlin | Language::Dart => true,
        }
    }
}

/// The hierarchy: the workspace, its packages, each inside the package whose
/// directory holds it, and their modules. A package's node is its crate's root
/// module. A directory that is not a package is not a level.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NodeId(u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NodeKind {
    Workspace,
    Package,
    Module,
}

#[derive(Debug, Clone)]
pub struct Node {
    pub name: String,
    pub kind: NodeKind,
    pub parent: Option<NodeId>,
    pub depth: u32,
    /// Test code, and so is everything inside it (`Tree::is_test`).
    pub test: bool,
    /// The language it and its modules are written in. The workspace has
    /// none of its own.
    pub language: Option<Language>,
    /// For a module written inside a file's text (`mod inner { .. }`): that
    /// file's path and the line its declaration starts on.
    pub written_at: Option<(String, u32)>,
}

#[derive(Debug, Clone)]
pub struct Tree {
    nodes: Vec<Node>,
    children: HashMap<(NodeId, NodeKind, String), NodeId>,
}

impl Default for Tree {
    fn default() -> Self {
        Tree::new()
    }
}

impl Tree {
    /// A tree with only the workspace.
    pub fn new() -> Tree {
        let root = Node {
            name: String::new(),
            kind: NodeKind::Workspace,
            parent: None,
            depth: 0,
            test: false,
            language: None,
            written_at: None,
        };
        Tree {
            nodes: vec![root],
            children: HashMap::new(),
        }
    }

    pub fn root(&self) -> NodeId {
        NodeId(0)
    }

    /// The child of `parent` with this kind and name, made if it is new, in
    /// `parent`'s language.
    pub fn child(&mut self, parent: NodeId, kind: NodeKind, name: &str) -> NodeId {
        let language = self.nodes[parent.index()].language;
        self.child_with_lang(parent, kind, name, language)
    }

    /// The same, in a language of its own: a package a frontend reads, and
    /// every module inside it.
    pub fn child_with_lang(
        &mut self,
        parent: NodeId,
        kind: NodeKind,
        name: &str,
        language: Option<Language>,
    ) -> NodeId {
        let key = (parent, kind, name.to_owned());
        if let Some(&id) = self.children.get(&key) {
            return id;
        }
        let id = NodeId(u32::try_from(self.nodes.len()).expect("fewer than 2^32 modules"));
        let parent_node = &self.nodes[parent.index()];
        self.nodes.push(Node {
            name: name.to_owned(),
            kind,
            parent: Some(parent),
            depth: parent_node.depth + 1,
            test: false,
            language: language.or(parent_node.language),
            written_at: None,
        });
        self.children.insert(key, id);
        id
    }

    pub fn node(&self, id: NodeId) -> &Node {
        &self.nodes[id.index()]
    }

    pub fn node_mut(&mut self, id: NodeId) -> &mut Node {
        &mut self.nodes[id.index()]
    }

    /// Every node, each after its parent.
    pub fn ids(&self) -> impl Iterator<Item = NodeId> + use<> {
        (0..self.nodes.len()).map(|index| NodeId(index as u32))
    }

    pub fn parent(&self, id: NodeId) -> Option<NodeId> {
        self.node(id).parent
    }

    /// `id`, then its parent, up to the root.
    pub fn ancestors(&self, id: NodeId) -> impl Iterator<Item = NodeId> + '_ {
        std::iter::successors(Some(id), |&id| self.parent(id))
    }

    pub fn common_ancestor(&self, mut a: NodeId, mut b: NodeId) -> NodeId {
        while self.node(a).depth > self.node(b).depth {
            a = self.parent(a).expect("a deeper node has a parent");
        }
        while self.node(b).depth > self.node(a).depth {
            b = self.parent(b).expect("a deeper node has a parent");
        }
        while a != b {
            a = self.parent(a).expect("nodes of one tree meet at its root");
            b = self.parent(b).expect("nodes of one tree meet at its root");
        }
        a
    }

    /// The module that holds both `a` and `b`, and its children that hold each,
    /// unless one of the two holds the other or they are in different crates.
    pub fn siblings(&self, a: NodeId, b: NodeId) -> Option<(NodeId, NodeId, NodeId)> {
        let parent = self.common_ancestor(a, b);
        if parent == a || parent == b || self.node(parent).kind == NodeKind::Workspace {
            return None;
        }
        let child = |of: NodeId| {
            self.ancestors(of)
                .find(|&node| self.parent(node) == Some(parent))
        };
        Some((parent, child(a)?, child(b)?))
    }

    pub fn is_within(&self, id: NodeId, ancestor: NodeId) -> bool {
        self.ancestors(id).any(|a| a == ancestor)
    }

    /// The package `id` is in: itself, or its closest package ancestor.
    pub fn package_of(&self, id: NodeId) -> Option<NodeId> {
        self.ancestors(id)
            .find(|&a| self.node(a).kind == NodeKind::Package)
    }

    pub fn is_test(&self, id: NodeId) -> bool {
        self.ancestors(id).any(|a| self.node(a).test)
    }

    /// The direct child of `parent` with this name, whatever its kind.
    pub fn find_child_by_name(&self, parent: NodeId, name: &str) -> Option<NodeId> {
        [NodeKind::Module, NodeKind::Package]
            .into_iter()
            .find_map(|kind| self.children.get(&(parent, kind, name.to_owned())).copied())
    }

    /// `my_crate::kinds::epoll` for a Rust module, `app/src/queue` for a
    /// TypeScript one, `.` for the workspace.
    pub fn display(&self, mut id: NodeId) -> String {
        let mut suffix = Vec::new();
        let mut path = loop {
            let node = self.node(id);
            match node.kind {
                NodeKind::Package => break node.name.clone(),
                NodeKind::Workspace => break ".".to_owned(),
                NodeKind::Module => {
                    let separator = node.language.map_or("::", Language::separator);
                    suffix.push((separator, node.name.as_str()));
                    id = node.parent.expect("a module has a parent");
                }
            }
        };
        for (separator, name) in suffix.into_iter().rev() {
            path.push_str(separator);
            path.push_str(name);
        }
        path
    }
}

impl NodeId {
    fn index(self) -> usize {
        self.0 as usize
    }
}

pub type Parameter = (ItemId, String);

#[derive(Debug, Default)]
pub struct Model {
    /// The functions and argument names a parameter is passed to unchanged,
    /// for a parameter its function uses for nothing else; sorted.
    pub parameter_forwards: HashMap<Parameter, Vec<Parameter>>,
    pub tree: Tree,
    /// By [`FileId`].
    pub files: Vec<File>,
    /// By [`ItemId`].
    pub items: Vec<Item>,
    pub references: Vec<Reference>,
    /// What each wrapper hands on. No chain of forwarders loops.
    pub wrappers: HashMap<ItemId, Wrapper>,
    /// Every call in test code that waits on the real clock or reads it.
    pub clock_uses: Vec<ClockUse>,
    pub contract_implementations: HashMap<ItemId, usize>,
    pub hollow_test_sites: Vec<(FileId, NodeId, CodeSite)>,
    pub silent_fallback_sites: Vec<(FileId, NodeId, CodeSite)>,

    pub swallowed_error_sites: Vec<(FileId, NodeId, CodeSite)>,
}

#[derive(Debug, Clone)]
pub struct CodeSite {
    pub key: String,
    pub line: u32,
    pub reason: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FileId(u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ItemId(u32);

/// Resolution work before de-duplicating references to the same target on one line.
/// A miss can be an external name, an ambiguity or an unsupported construct.
#[derive(Debug, Clone, Copy, Default)]
pub struct Lookups {
    pub attempted: usize,
    pub resolved: usize,
}

impl Lookups {
    pub fn record<T>(&mut self, result: Option<T>) -> Option<T> {
        self.attempted += 1;
        self.resolved += usize::from(result.is_some());
        result
    }
}

#[derive(Debug)]
pub struct File {
    pub lookups: Option<Lookups>,
    pub language: Language,
    /// Relative to the workspace's root, `/`-separated.
    pub path: String,
    pub module: NodeId,
    pub test: bool,
    /// Every line of its text, blank and comment lines too.
    pub lines: usize,
    pub boolean_signatures: Vec<(NodeId, BooleanSignature)>,
    pub parrot_comments: Vec<(NodeId, ParrotComment)>,
    pub structural_bodies: Vec<(NodeId, StructuralBody)>,
}

/// Facts about a function's callable signature.
#[derive(Debug, Clone)]
pub struct BooleanSignature {
    pub name: String,
    pub line: u32,
    pub arity: usize,
    pub booleans: usize,
}

/// A comment whose wording repeats the next statement.
#[derive(Debug, Clone)]
pub struct ParrotComment {
    pub owner: String,
    pub text: String,
    pub line: u32,
}

/// A long function body with local names and literal values normalized.
#[derive(Debug, Clone)]
pub struct StructuralBody {
    pub name: String,
    pub line: u32,
    pub language: Language,
    pub normalized: String,
}

#[derive(Debug)]
pub struct Item {
    pub works: bool,
    pub envy_works: bool,
    pub line: Option<u32>,
    pub test: bool,
    pub exported: bool,
    /// How its module writes it: `Ready`, `Ready::new`, `<u64 as Display>::fmt`.
    pub name: String,
    /// The module it is written in.
    pub owner: NodeId,
    /// The module it is, for a module.
    pub module: Option<NodeId>,
    pub file: Option<FileId>,
    pub kind: ItemKind,
    /// What it is written for: a type, for its fields, variants, associated
    /// items and methods, wherever their `impl` block is; a variant, for its
    /// fields. `None` for a free item, and for what an `impl` block of a type
    /// the crate does not define holds.
    pub parent: Option<ItemId>,
    /// A function of a trait's `impl` block.
    pub trait_impl: bool,
    /// A function with a `self` parameter.
    pub takes_self: bool,
    /// A field of a marker type, `PhantomData` or `PhantomPinned`, which
    /// holds nothing.
    pub holds_nothing: bool,
    /// Set on fields that syntax-only analysis cannot prove are kept inside
    /// their type (exported/public fields in Rust/Go, or fields whose name or
    /// wrapper appears in an unresolved outsider member access in scope). Such
    /// fields can still be reported as leaks, but do not count toward `kept`
    /// in `field-leak`.
    pub may_escape: bool,
    /// For a trait's `impl` block: the trait, when the crate defines it.
    pub implements: Option<ItemId>,
    /// A method whose name a class its type extends, or an interface it
    /// implements, also declares: its shape is the contract's, not its own.
    pub overrides: bool,
    /// A function without `self` that returns its own type, as a factory does.
    pub constructs: bool,
    /// A method that only passes its parameters on to a method of one of its
    /// type's fields, where the workspace does not define the field's type.
    pub forwards_out: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemKind {
    Module,
    /// A struct, enum, union, trait, or type alias.
    Type,
    /// An `impl` block, which code names as `Self`.
    Impl,
    Function,
    Field,
    Variant,
    /// A constant or static.
    Constant,
}

#[derive(Debug)]
pub struct Reference {
    pub file: FileId,
    pub line: u32,
    /// The holder directly returns a formatting expression containing this reference.
    pub in_formatted_return: bool,
    /// The module it is written in.
    pub from: NodeId,
    /// The innermost item whose definition holds it: a function, type, field,
    /// variant or constant. `None` in an `impl` block's header.
    pub holder: Option<ItemId>,
    pub item: ItemId,
    /// For a field: the code only reads its value. It takes a copy, or it
    /// borrows plain data to read, or calls a method on a number; it neither
    /// writes the field nor reaches into it. For a call of an accessor,
    /// directly or through forwarders: the code reads so what it lends.
    pub copies: bool,
    /// For a field: the code reaches it through a local its Go function made
    /// a new value of the field's type for and returns, as a constructor does.
    pub fresh: bool,
    /// For a field: the code names it to give it its value in a struct
    /// literal, so it builds the value rather than uses it.
    pub initializes: bool,
    pub test: bool,
}

/// A call in test code that waits for real time to pass or reads the real
/// clock: one of the language's own, outside the workspace, with no fake
/// clock put in its place.
#[derive(Debug)]
pub struct ClockUse {
    pub file: FileId,
    pub line: u32,
    /// The innermost item whose definition holds it; `None` outside any.
    pub holder: Option<ItemId>,
    /// What it calls, as its language names it: `std::thread::sleep`,
    /// `time.Sleep`, `Date.now`.
    pub call: &'static str,
}

/// A function that adds nothing of its own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Wrapper {
    /// Calls `target` and nothing else, passing its parameters on.
    /// `fields`: the fields of `self` it calls that function on.
    Forwarder { target: ItemId, fields: Vec<ItemId> },
    /// Hands out or overwrites fields of `self`, computing nothing: `lent`
    /// are those it lends or overwrites, `copied` those whose values it only
    /// hands out. `to_read`: it takes `&self` and overwrites nothing, so
    /// what it lends can only be read, and code that calls it does with the
    /// fields what it does with the call.
    Accessor {
        lent: Vec<ItemId>,
        copied: Vec<ItemId>,
        to_read: bool,
    },
}

impl FileId {
    pub fn new(index: usize) -> FileId {
        FileId(u32::try_from(index).expect("fewer than 2^32 files"))
    }

    pub fn index(self) -> usize {
        self.0 as usize
    }
}

impl ItemId {
    pub fn new(index: usize) -> ItemId {
        ItemId(u32::try_from(index).expect("fewer than 2^32 items"))
    }

    pub fn index(self) -> usize {
        self.0 as usize
    }
}

#[cfg(test)]
pub mod tests {
    //! Small models for the graph's and the lints' tests.

    use super::*;

    /// A model of one crate, `p`, with one file for each module.
    pub struct Sample {
        pub model: Model,
    }

    impl Sample {
        pub fn new() -> Sample {
            let mut tree = Tree::new();
            tree.child(tree.root(), NodeKind::Package, "p");
            Sample {
                model: Model {
                    tree,
                    ..Model::default()
                },
            }
        }

        /// The module at `path` below the crate, `""` for the crate itself.
        pub fn module(&mut self, path: &str) -> NodeId {
            let tree = &mut self.model.tree;
            let mut node = tree.child(tree.root(), NodeKind::Package, "p");
            for name in path.split("::").filter(|name| !name.is_empty()) {
                node = tree.child(node, NodeKind::Module, name);
            }
            if !self.model.files.iter().any(|file| file.module == node) {
                self.model.files.push(File {
                    language: Language::Rust,
                    path: format!("src/{}.rs", path.replace("::", "/")),
                    module: node,
                    test: false,
                    lines: 1,
                    lookups: None,
                    boolean_signatures: Vec::new(),
                    parrot_comments: Vec::new(),
                    structural_bodies: Vec::new(),
                });
            }
            node
        }

        /// A file of `module`'s at `path`, of `lines` lines.
        pub fn file(&mut self, module: NodeId, path: &str, lines: usize) {
            self.model.files.push(File {
                language: Language::Rust,
                path: path.into(),
                module,
                test: false,
                lines,
                lookups: None,
                boolean_signatures: Vec::new(),
                parrot_comments: Vec::new(),
                structural_bodies: Vec::new(),
            });
        }

        pub fn item(&mut self, owner: NodeId, name: &str, kind: ItemKind) -> ItemId {
            let file = self
                .model
                .files
                .iter()
                .position(|file| file.module == owner);
            self.model.items.push(Item {
                works: false,
                envy_works: false,
                line: None,
                test: false,
                exported: false,
                name: name.into(),
                owner,
                module: None,
                file: file.map(FileId::new),
                kind,
                parent: None,
                trait_impl: false,
                takes_self: false,
                holds_nothing: false,
                may_escape: false,
                implements: None,
                overrides: false,
                constructs: false,
                forwards_out: false,
            });
            ItemId::new(self.model.items.len() - 1)
        }

        /// An item of `parent`'s, written in `owner`.
        pub fn member(
            &mut self,
            parent: ItemId,
            owner: NodeId,
            name: &str,
            kind: ItemKind,
        ) -> ItemId {
            let id = self.item(owner, name, kind);
            self.model.items[id.index()].parent = Some(parent);
            id
        }

        /// A reference to `item` in `holder`'s code, on a line of its own.
        pub fn refer(&mut self, holder: ItemId, item: ItemId) {
            let from = self.model.items[holder.index()].owner;
            let file = self.model.files.iter().position(|file| file.module == from);
            self.model.references.push(Reference {
                file: FileId::new(file.expect("a module of the sample's")),
                line: u32::try_from(self.model.references.len()).unwrap() + 1,
                in_formatted_return: false,
                from,
                holder: Some(holder),
                item,
                copies: false,
                fresh: false,
                initializes: false,
                test: false,
            });
        }

        /// The same, where the code only takes a copy of `item`'s value.
        pub fn read(&mut self, holder: ItemId, item: ItemId) {
            self.refer(holder, item);
            self.model.references.last_mut().expect("just added").copies = true;
        }
    }

    #[test]
    fn displaying_a_deep_module_stops_at_the_nearest_package() {
        let mut tree = Tree::new();
        let outer = tree.child(tree.root(), NodeKind::Package, "outer");
        let inner =
            tree.child_with_lang(outer, NodeKind::Package, "app", Some(Language::TypeScript));
        let mut id = inner;
        for _ in 0..24_000 {
            id = tree.child(id, NodeKind::Module, "part");
        }
        assert_eq!(tree.display(id), format!("app{}", "/part".repeat(24_000)));
    }

    #[test]
    fn language_names_and_aliases_round_trip_case_insensitively() {
        let mut seen = std::collections::HashSet::new();
        for &language in Language::ALL {
            let name = language.name();
            assert!(seen.insert(name), "duplicate language name `{name}`");
            assert_eq!(Language::parse(name), Some(language));
            assert_eq!(Language::parse(&name.to_ascii_uppercase()), Some(language));
            for &alias in language.aliases() {
                assert!(seen.insert(alias), "duplicate language alias `{alias}`");
                assert_eq!(Language::parse(alias), Some(language));
                assert_eq!(Language::parse(&alias.to_ascii_uppercase()), Some(language));
            }
        }
        for unknown in ["", "cobol", "tsx", "mjs"] {
            assert_eq!(Language::parse(unknown), None, "{unknown}");
        }
    }
}
