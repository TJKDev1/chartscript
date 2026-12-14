//! The walk that resolves names, and the scopes it keeps as it goes.

use alloc::borrow::ToOwned;
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec::Vec;

use chartscript_syntax::ast::{
    AssignStmt, AstNode, FnDecl, ForStmt, InputDecl, LetDecl, NameExpr, Param, StateDecl, UseDecl,
};
use chartscript_syntax::{
    Children, LanguageVersion, MAX_ERRORS, NodeId, Span, SyntaxKind, SyntaxNode, SyntaxToken,
    SyntaxTree,
};

use super::suggest::closest;
use super::{Declaration, DeclarationId, DeclarationKind, Names, Resolution};
use crate::builtins::{BUILTINS, builtin};
use crate::errors::{CheckError, CheckErrorKind, NameKind, ScriptValue};

/// The script's own scope, the first opened.
const SCRIPT: ScopeId = 0;

/// How many visible declarations a suggestion looks at, the nearest first, so 100 unknown names in
/// a script of 1 MiB of declarations cost 100 times this at most, not 100 times every name.
const SUGGESTED_DECLARATIONS: usize = 500;

/// A scope's index in [`Resolver::scopes`].
type ScopeId = usize;

pub(super) struct Resolver<'a> {
    tree: &'a SyntaxTree,
    version: LanguageVersion,
    /// Every scope opened so far, to find a declaration after its scope closed.
    scopes: Vec<Scope>,
    /// The scopes open now, the script's first.
    open: Vec<OpenScope>,
    /// How many of the open scopes are functions' bodies: 0 or 1, because functions are only
    /// declared at the top level.
    functions_open: usize,
    /// Each name visible now and the declarations of it, the visible one last. A name has more
    /// than one only after an error, or when a function's name repeats one of the script's `let`
    /// or `state`.
    visible: BTreeMap<&'a str, Vec<DeclarationId>>,
    /// The names declared in the open scopes, innermost last, so closing a scope takes its own
    /// out of `visible`.
    declared_names: Vec<&'a str>,
    /// The first declaration of each name in each scope, open or closed.
    first_in_scope: BTreeMap<(ScopeId, &'a str), DeclarationId>,
    declarations: Vec<Declaration>,
    /// Where each declaration is, by its index.
    placements: Vec<Placement>,
    declared_by: Vec<(NodeId, DeclarationId)>,
    uses: Vec<(NodeId, Resolution)>,
    /// The names that resolved to nothing, in source order. The errors for them wait for the end
    /// of the walk, when every later declaration is known, and are worked out only for those kept.
    unresolved: Vec<Unresolved<'a>>,
    errors: Vec<CheckError>,
    /// The name of the `let`, `state`, `input` or `use` being walked, whose value can't read it.
    declaring: Option<&'a str>,
}

#[derive(Clone, Debug)]
struct Scope {
    parent: Option<ScopeId>,
    kind: ScopeKind,
    /// The declarations in the scope, in source order.
    declarations: Vec<DeclarationId>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ScopeKind {
    Script,
    Function,
    Block,
}

#[derive(Clone, Copy, Debug)]
struct OpenScope {
    id: ScopeId,
    /// The node that closes the scope when the walk leaves it.
    node: NodeId,
    /// The length of `declared_names` when the scope opened.
    names_before: usize,
}

/// Where a declaration is visible.
#[derive(Clone, Copy, Debug)]
struct Placement {
    scope: ScopeId,
    /// The offset from which its scope sees it: the end of its statement for a `let`, `state`,
    /// `input` or `use`, and its name for the rest.
    visible_from: u32,
}

/// A name that resolved to nothing.
#[derive(Clone, Debug)]
struct Unresolved<'a> {
    name: &'a str,
    span: Span,
    scope: ScopeId,
    in_function: bool,
    /// Whether it's the name of the declaration it's in, as in `let x = x + 1`.
    in_own_declaration: bool,
    assigned: bool,
}

/// An error found by the walk, or a name that resolved to nothing, whose error the walk works out
/// once it knows the error is kept.
enum Pending<'a> {
    Found(CheckError),
    Unresolved(Unresolved<'a>),
}

impl Pending<'_> {
    const fn start(&self) -> u32 {
        match self {
            Self::Found(error) => error.span.start,
            Self::Unresolved(name) => name.span.start,
        }
    }
}

impl<'a> Resolver<'a> {
    pub(super) fn new(tree: &'a SyntaxTree) -> Self {
        Self {
            tree,
            version: tree.version().unwrap_or(LanguageVersion::NEWEST),
            scopes: Vec::new(),
            open: Vec::new(),
            functions_open: 0,
            visible: BTreeMap::new(),
            declared_names: Vec::new(),
            first_in_scope: BTreeMap::new(),
            declarations: Vec::new(),
            placements: Vec::new(),
            declared_by: Vec::new(),
            uses: Vec::new(),
            unresolved: Vec::new(),
            errors: Vec::new(),
            declaring: None,
        }
    }

    /// Walks the tree in source order, with an explicit stack of the nodes open, and returns
    /// what it found.
    pub(super) fn run(mut self) -> Names {
        let root = self.tree.root();
        self.open_scope(ScopeKind::Script, root.id());
        let mut stack: Vec<(SyntaxNode<'a>, Children<'a>)> = Vec::from([(root, root.children())]);
        while let Some((open, children)) = stack.last_mut() {
            let parent = *open;
            if let Some(child) = children.next() {
                if self.enter(child, parent) {
                    stack.push((child, child.children()));
                }
            } else {
                stack.pop();
                self.leave(parent);
            }
        }
        self.finish()
    }

    /// Handles `node` before its children, and says whether to walk into them.
    fn enter(&mut self, node: SyntaxNode<'a>, parent: SyntaxNode<'a>) -> bool {
        if self
            .tree
            .broken_statements()
            .binary_search(&node.id())
            .is_ok()
        {
            self.declare_skipped(node);
            return false;
        }
        let kind = node.kind();
        if kind == SyntaxKind::Error {
            false
        } else if kind == SyntaxKind::FnDecl {
            if let Some(name) = FnDecl::cast(node).and_then(FnDecl::name) {
                self.declare(name, DeclarationKind::Function, node, false);
            }
            self.open_scope(ScopeKind::Function, node.id());
            true
        } else if let Some(param) = Param::cast(node) {
            if let Some(name) = param.name() {
                self.declare(name, DeclarationKind::Parameter, node, false);
            }
            false
        } else if kind == SyntaxKind::Block {
            self.enter_block(node, parent);
            true
        } else if kind == SyntaxKind::ReturnStmt {
            self.check_return(node);
            true
        } else if kind == SyntaxKind::NameExpr {
            self.resolve(node, is_assigned(node, parent));
            false
        } else {
            if let Some((name, _)) = statement_name(node) {
                self.declaring = Some(name.text());
            }
            true
        }
    }

    /// Handles `node` after its children: declares the name of a `let`, `state`, `input` or
    /// `use`, whose value is resolved by now, and closes the scope `node` opened.
    fn leave(&mut self, node: SyntaxNode<'a>) {
        if let Some((name, kind)) = statement_name(node) {
            self.declaring = None;
            self.declare(name, kind, node, false);
        }
        if self.open.last().is_some_and(|open| open.node == node.id()) {
            self.close_scope();
        }
    }

    /// Opens the scope of a block. A function's body shares the scope of its parameters, so a
    /// local can't repeat one, and a `for` loop's block holds its variable.
    fn enter_block(&mut self, block: SyntaxNode<'a>, parent: SyntaxNode<'a>) {
        if parent.kind() == SyntaxKind::FnDecl {
            return;
        }
        self.open_scope(ScopeKind::Block, block.id());
        if let Some(variable) = ForStmt::cast(parent).and_then(ForStmt::variable) {
            self.declare(variable, DeclarationKind::LoopVariable, parent, false);
        }
    }

    /// Declares the names a statement with a syntax error declares, without an error of their
    /// own, so their uses resolve (ADR 0015, "Errors and recovery").
    fn declare_skipped(&mut self, statement: SyntaxNode<'a>) {
        if let Some((name, kind)) = statement_name(statement) {
            self.declare(name, kind, statement, true);
        } else if let Some(name) = FnDecl::cast(statement).and_then(FnDecl::name) {
            self.declare(name, DeclarationKind::Function, statement, true);
        } else if statement.kind() == SyntaxKind::GroupDecl {
            for input in statement.children() {
                if let Some(name) = InputDecl::cast(input).and_then(InputDecl::name) {
                    self.declare(name, DeclarationKind::Input, input, true);
                }
            }
        }
    }

    /// GRAMMAR.md §5: `return` only goes in a function's body.
    fn check_return(&mut self, statement: SyntaxNode<'a>) {
        if self.functions_open > 0 {
            return;
        }
        let keyword = statement
            .tokens()
            .find(|token| token.kind() == SyntaxKind::ReturnKw);
        let span = keyword.map_or_else(|| statement.span(), SyntaxToken::span);
        self.error(span, CheckErrorKind::ReturnOutsideFunction);
    }

    fn open_scope(&mut self, kind: ScopeKind, node: NodeId) {
        let parent = self.open.last().map(|open| open.id);
        let id = self.scopes.len();
        self.scopes.push(Scope {
            parent,
            kind,
            declarations: Vec::new(),
        });
        self.open.push(OpenScope {
            id,
            node,
            names_before: self.declared_names.len(),
        });
        if kind == ScopeKind::Function {
            self.functions_open = self.functions_open.saturating_add(1);
        }
    }

    fn close_scope(&mut self) {
        let Some(closed) = self.open.pop() else {
            return;
        };
        if self.scope_kind(closed.id) == Some(ScopeKind::Function) {
            self.functions_open = self.functions_open.saturating_sub(1);
        }
        for name in self.declared_names.drain(closed.names_before..) {
            if let Some(declarations) = self.visible.get_mut(name) {
                declarations.pop();
                if declarations.is_empty() {
                    self.visible.remove(name);
                }
            }
        }
    }

    /// Declares `name` in the innermost scope, with an error first if the declaration breaks a
    /// rule of LANGUAGE.md §6. A skipped declaration gets no error, because its statement has one.
    fn declare(
        &mut self,
        name: SyntaxToken<'a>,
        kind: DeclarationKind,
        node: SyntaxNode<'a>,
        skipped: bool,
    ) {
        let text = name.text();
        if !skipped && let Some(error) = self.declaration_error(text, kind) {
            self.error(name.span(), error);
        }
        let id = DeclarationId(u32::try_from(self.declarations.len()).unwrap_or(u32::MAX));
        let scope = self.current_scope();
        self.declarations.push(Declaration {
            kind,
            name: name.span(),
            node: node.id(),
            skipped,
        });
        let visible_from = match kind {
            DeclarationKind::Let
            | DeclarationKind::State
            | DeclarationKind::Input
            | DeclarationKind::Library => node.span().end,
            DeclarationKind::Function
            | DeclarationKind::Parameter
            | DeclarationKind::LoopVariable => name.span().start,
        };
        self.placements.push(Placement {
            scope,
            visible_from,
        });
        if let Some(open) = self.scopes.get_mut(scope) {
            open.declarations.push(id);
        }
        self.declared_by.push((node.id(), id));
        self.visible.entry(text).or_default().push(id);
        self.declared_names.push(text);
        self.first_in_scope.entry((scope, text)).or_insert(id);
    }

    /// The error for declaring `name` as a `kind` here, if it's wrong (LANGUAGE.md §4, §6).
    fn declaration_error(&self, name: &str, kind: DeclarationKind) -> Option<CheckErrorKind> {
        if let Some(builtin) = builtin(name, self.version).filter(|found| !found.can_be_declared())
        {
            return Some(CheckErrorKind::HidesBuiltin { builtin });
        }
        let existing = self.visible_declaration(name)?;
        let declared = self.declarations.get(existing.index())?;
        if self.scope_of(existing) == Some(self.current_scope()) {
            let could_assign = is_variable(kind) && is_variable(declared.kind);
            return Some(CheckErrorKind::DeclaredTwice {
                first: declared.name,
                could_assign,
            });
        }
        if self.functions_open > 0 && self.script_value(existing).is_some() {
            // The function can't see it, so its own name hides nothing.
            return None;
        }
        Some(CheckErrorKind::HidesName {
            outer: declared.name,
        })
    }

    /// Resolves the `NameExpr` `node`, which an assignment changes when `assigned`.
    fn resolve(&mut self, node: SyntaxNode<'a>, assigned: bool) {
        let Some(name) = NameExpr::cast(node).and_then(NameExpr::name) else {
            return;
        };
        let text = name.text();
        let resolution = if let Some(id) = self.visible_declaration(text) {
            self.check_use(id, name.span(), assigned);
            Resolution::Declared(id)
        } else if let Some(found) = builtin(text, self.version).filter(|found| found.is_bare_name())
        {
            if assigned {
                let kind = NameKind::Builtin(found.kind);
                self.error(name.span(), CheckErrorKind::NotAssignable { name: kind });
            }
            Resolution::Builtin(found)
        } else {
            self.unresolved(text, name.span(), assigned);
            Resolution::Unresolved
        };
        self.uses.push((node.id(), resolution));
    }

    /// Checks a use of the visible declaration `id`: a function can't touch the script's `let`
    /// and `state` (LANGUAGE.md §9), and only those two can be assigned (GRAMMAR.md §5).
    fn check_use(&mut self, id: DeclarationId, span: Span, assigned: bool) {
        if self.functions_open > 0
            && let Some(declared) = self.script_value(id)
        {
            let error = if assigned {
                CheckErrorKind::FunctionAssignsScriptValue { declared }
            } else {
                CheckErrorKind::FunctionReadsScriptValue { declared }
            };
            self.error(span, error);
            return;
        }
        let Some(kind) = self.declarations.get(id.index()).map(|found| found.kind) else {
            return;
        };
        if assigned && !is_variable(kind) {
            let name = NameKind::Declared(kind);
            self.error(span, CheckErrorKind::NotAssignable { name });
        }
    }

    /// Records a name that resolved to nothing, for [`finish`](Self::finish).
    fn unresolved(&mut self, name: &'a str, span: Span, assigned: bool) {
        self.unresolved.push(Unresolved {
            name,
            span,
            scope: self.current_scope(),
            in_function: self.functions_open > 0,
            in_own_declaration: self.declaring == Some(name),
            assigned,
        });
    }

    /// Keeps the first [`MAX_ERRORS`] errors in source order, and works out the error for each
    /// name kept among them that resolved to nothing, now that every declaration is known. The
    /// names past them cost nothing more, so a script of unknown names stays linear.
    fn finish(mut self) -> Names {
        let found = core::mem::take(&mut self.errors)
            .into_iter()
            .map(Pending::Found);
        let unresolved = core::mem::take(&mut self.unresolved)
            .into_iter()
            .map(Pending::Unresolved);
        let mut pending: Vec<Pending<'a>> = found.chain(unresolved).collect();
        pending.sort_by_key(Pending::start);
        let more_errors = pending.len().saturating_sub(MAX_ERRORS);
        pending.truncate(MAX_ERRORS);
        let errors = pending
            .into_iter()
            .map(|error| match error {
                Pending::Found(kept) => kept,
                Pending::Unresolved(name) => CheckError {
                    span: name.span,
                    kind: self.unresolved_error(&name),
                },
            })
            .collect();
        Names {
            declarations: self.declarations,
            declared_by: self.declared_by,
            uses: self.uses,
            errors,
            more_errors,
        }
    }

    /// The error for a name that resolved to nothing: it's declared later in a scope around it,
    /// or in its own declaration, or it's the script's `let` or `state` read in a function, or
    /// it's unknown.
    fn unresolved_error(&self, name: &Unresolved<'a>) -> CheckErrorKind {
        let mut scope = Some(name.scope);
        while let Some(id) = scope {
            if let Some(found) = self.first_in_scope.get(&(id, name.name)) {
                return self.declared_elsewhere(name, *found);
            }
            scope = self.scopes.get(id).and_then(|open| open.parent);
        }
        CheckErrorKind::UnknownName {
            suggestion: self.suggest(name),
        }
    }

    /// The name visible where `name` is, or the built-in, closest to it. The names are the
    /// [`SUGGESTED_DECLARATIONS`] declared nearest above it in the scopes around it, innermost
    /// first, leaving out the script's `let` and `state` in a function.
    fn suggest(&self, name: &Unresolved<'a>) -> Option<String> {
        let source = self.tree.source();
        let scopes = core::iter::successors(Some(name.scope), |id| {
            self.scopes.get(*id).and_then(|scope| scope.parent)
        });
        let declared = scopes
            .filter_map(|id| self.scopes.get(id))
            .flat_map(|scope| scope.declarations.iter().rev().copied())
            .filter(|id| !name.in_function || self.script_value(*id).is_none())
            .filter(|id| {
                self.placements
                    .get(id.index())
                    .is_some_and(|placement| placement.visible_from <= name.span.start)
            })
            .take(SUGGESTED_DECLARATIONS)
            .filter_map(|id| self.declarations.get(id.index()))
            .map(|declaration| declaration.name.text(source));
        let builtins = BUILTINS
            .iter()
            .filter(|candidate| candidate.is_bare_name() && candidate.is_in(self.version))
            .map(|candidate| candidate.name);
        closest(name.name, declared.chain(builtins)).map(str::to_owned)
    }

    /// The error for `name`, which resolved to nothing though `found` declares it in a scope
    /// around it.
    fn declared_elsewhere(&self, name: &Unresolved<'a>, found: DeclarationId) -> CheckErrorKind {
        if name.in_function
            && let Some(declared) = self.script_value(found)
        {
            return if name.assigned {
                CheckErrorKind::FunctionAssignsScriptValue { declared }
            } else {
                CheckErrorKind::FunctionReadsScriptValue { declared }
            };
        }
        if name.in_own_declaration {
            return CheckErrorKind::UsedInOwnDeclaration;
        }
        let declared = self
            .declarations
            .get(found.index())
            .map_or(name.span, |declaration| declaration.name);
        CheckErrorKind::UsedBeforeDeclaration { declared }
    }

    fn error(&mut self, span: Span, kind: CheckErrorKind) {
        self.errors.push(CheckError { span, kind });
    }

    /// The declaration of `name` visible here.
    fn visible_declaration(&self, name: &str) -> Option<DeclarationId> {
        self.visible.get(name).and_then(|ids| ids.last()).copied()
    }

    fn current_scope(&self) -> ScopeId {
        self.open.last().map_or(SCRIPT, |open| open.id)
    }

    fn scope_of(&self, id: DeclarationId) -> Option<ScopeId> {
        self.placements
            .get(id.index())
            .map(|placement| placement.scope)
    }

    fn scope_kind(&self, id: ScopeId) -> Option<ScopeKind> {
        self.scopes.get(id).map(|scope| scope.kind)
    }

    /// How the script declared `id`, if it's a `let` or `state` of the script's own scope,
    /// which functions can't touch.
    fn script_value(&self, id: DeclarationId) -> Option<ScriptValue> {
        if self.scope_of(id) != Some(SCRIPT) {
            return None;
        }
        match self.declarations.get(id.index())?.kind {
            DeclarationKind::Let => Some(ScriptValue::Let),
            DeclarationKind::State => Some(ScriptValue::State),
            DeclarationKind::Input
            | DeclarationKind::Function
            | DeclarationKind::Parameter
            | DeclarationKind::LoopVariable
            | DeclarationKind::Library => None,
        }
    }
}

/// The name a `let`, `state`, `input` or `use` declares, and what it is.
fn statement_name(node: SyntaxNode<'_>) -> Option<(SyntaxToken<'_>, DeclarationKind)> {
    if let Some(declaration) = LetDecl::cast(node) {
        Some((declaration.name()?, DeclarationKind::Let))
    } else if let Some(declaration) = StateDecl::cast(node) {
        Some((declaration.name()?, DeclarationKind::State))
    } else if let Some(declaration) = InputDecl::cast(node) {
        Some((declaration.name()?, DeclarationKind::Input))
    } else {
        Some((UseDecl::cast(node)?.alias()?, DeclarationKind::Library))
    }
}

/// Whether `name`, a `NameExpr`, is what its parent assigns.
fn is_assigned(name: SyntaxNode<'_>, parent: SyntaxNode<'_>) -> bool {
    AssignStmt::cast(parent)
        .and_then(AssignStmt::target)
        .is_some_and(|target| target.syntax().id() == name.id())
}

/// Whether a name declared as `kind` can be assigned: a `let` or a `state` (GRAMMAR.md §5).
const fn is_variable(kind: DeclarationKind) -> bool {
    match kind {
        DeclarationKind::Let | DeclarationKind::State => true,
        DeclarationKind::Input
        | DeclarationKind::Function
        | DeclarationKind::Parameter
        | DeclarationKind::LoopVariable
        | DeclarationKind::Library => false,
    }
}
