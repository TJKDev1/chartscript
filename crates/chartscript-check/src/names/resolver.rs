//! The walk that resolves names, and the scopes it keeps as it goes.

use alloc::collections::BTreeMap;
use alloc::vec::Vec;

use chartscript_syntax::ast::{
    AssignStmt, AstNode, FnDecl, ForStmt, InputDecl, LetDecl, NameExpr, Param, PostfixExpr,
    StateDecl, UseDecl,
};
use chartscript_syntax::{
    LanguageVersion, NodeId, Span, SyntaxKind, SyntaxNode, SyntaxToken, SyntaxTree,
};

use super::suggest::closest;
use super::{Declaration, DeclarationId, DeclarationKind, Names, Resolution};
use crate::builtins::{BUILTINS, builtin};
use crate::errors::{CheckError, CheckErrorKind, KeptErrors, NameKind, ScriptValue, TypeError};
use crate::kept::Kept;
use crate::walk::{Visitor, is_broken, walk};
use crate::work::{Counted as _, count_steps};
use crate::written::pine_nz_callee;

/// The script's own scope, the first opened.
const SCRIPT: ScopeId = 0;

/// How many visible declarations a suggestion looks at, the nearest first, so 100 unknown names in
/// a script of 1 MiB of declarations cost 100 times this at most, not 100 times every name.
const SUGGESTED_DECLARATIONS: usize = 500;

/// A scope's index in [`Resolver::scopes`].
type ScopeId = usize;

/// The walk's state: what is visible now, and what `finish` needs to explain the names that
/// resolved to nothing.
pub(super) struct Resolver<'a> {
    tree: &'a SyntaxTree,
    version: LanguageVersion,

    // What decides how a name resolves as the walk goes.
    /// Each name visible now and the declarations of it, the visible one last. A name has more
    /// than one only after an error, or when a function's name repeats one of the script's `let`
    /// or `state`.
    visible: BTreeMap<&'a str, Vec<DeclarationId>>,
    /// The names declared in the open scopes, innermost last, so closing a scope takes its own
    /// out of `visible`.
    declared_names: Vec<&'a str>,
    /// The scopes open now, the script's first.
    open: Vec<OpenScope>,
    /// Whether the walk is in a function's body. Functions are only declared at the top level, so
    /// they never nest.
    in_function: bool,
    /// Whether the walk is in the script's header, whose options take constants only.
    in_header: bool,
    /// Whether the walk is in an input's default, bound, step or choice. Each is written out, so
    /// the type checker refuses an undeclared name in one (LANGUAGE.md §6).
    in_input: bool,
    /// The name of the `let`, `state`, `input` or `use` being walked, whose value can't read it.
    declaring: Option<&'a str>,

    // What `finish` reads to explain a name that resolved to nothing.
    /// Every scope opened so far, to find a declaration after its scope closed.
    scopes: Vec<Scope>,
    /// The first declaration of each name in each scope, open or closed.
    first_in_scope: BTreeMap<(ScopeId, &'a str), DeclarationId>,
    /// Where each declaration is visible from, by its index. Only suggestions read it, because the
    /// walk's order already decides what's visible.
    placements: Vec<Placement>,
    /// The names that resolved to nothing, in source order. The errors for them wait for the end
    /// of the walk, when every later declaration is known, and are worked out only for those kept.
    unresolved: Vec<Unresolved<'a>>,

    // What the walk gives back.
    declarations: Vec<Declaration>,
    declared_by: Vec<(NodeId, DeclarationId)>,
    uses: Vec<(NodeId, Resolution)>,
    errors: KeptErrors,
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
    used: NameUse,
}

/// How a name that resolved to nothing is used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NameUse {
    Read,
    Assigned,
    /// Called as Pine's `nz(…)`, whose error the type checker gives.
    PineNzCall,
    /// The whole default of an input.
    InputDefault,
}

impl<'a> Resolver<'a> {
    pub(super) fn new(tree: &'a SyntaxTree) -> Self {
        Self {
            tree,
            version: tree.rules_version(),
            visible: BTreeMap::new(),
            declared_names: Vec::new(),
            open: Vec::new(),
            in_function: false,
            in_header: false,
            in_input: false,
            declaring: None,
            scopes: Vec::new(),
            first_in_scope: BTreeMap::new(),
            placements: Vec::new(),
            unresolved: Vec::new(),
            declarations: Vec::new(),
            declared_by: Vec::new(),
            uses: Vec::new(),
            errors: KeptErrors::default(),
        }
    }

    /// Walks the tree in source order, and returns what it found.
    pub(super) fn run(mut self) -> Names {
        let root = self.tree.root();
        self.open_scope(ScopeKind::Script, root.id());
        walk(root, &mut self);
        self.finish()
    }
}

impl<'a> Visitor<'a> for Resolver<'a> {
    fn enter(&mut self, node: SyntaxNode<'a>, parent: SyntaxNode<'a>) -> bool {
        let kind = node.kind();
        if is_broken(self.tree, node.id()) {
            self.declare_skipped(node);
            false
        } else if kind == SyntaxKind::Error {
            false
        } else if is_header(node) {
            self.in_header = true;
            true
        } else if is_input_part(kind) {
            self.in_input = true;
            true
        } else if kind == SyntaxKind::FnDecl {
            if let Some(name) = FnDecl::cast(node).and_then(FnDecl::name) {
                self.declare(name, DeclarationKind::Function, node, false);
            }
            self.open_scope(ScopeKind::Function, node.id());
            true
        } else if kind == SyntaxKind::Param {
            if let Some(name) = Param::cast(node).and_then(Param::name) {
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
            self.resolve(node, parent);
            false
        } else {
            // A let, state, input or use: its value is walked before `leave` declares its name.
            if let Some((name, _)) = statement_name(node) {
                self.declaring = Some(name.text());
            }
            true
        }
    }

    /// Handles `node` after its children: declares the name of a `let`, `state`, `input` or
    /// `use`, whose value is resolved by now, and closes the scope `node` opened.
    fn leave(&mut self, node: SyntaxNode<'a>) {
        if is_header(node) {
            self.in_header = false;
        }
        if is_input_part(node.kind()) {
            self.in_input = false;
        }
        if let Some((name, kind)) = statement_name(node) {
            self.declaring = None;
            self.declare(name, kind, node, false);
        }
        if self.open.last().is_some_and(|open| open.node == node.id()) {
            self.close_scope();
        }
    }
}

impl<'a> Resolver<'a> {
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
            for input in statement.children().counted() {
                if let Some(name) = InputDecl::cast(input).and_then(InputDecl::name) {
                    self.declare(name, DeclarationKind::Input, input, true);
                }
            }
        }
    }

    /// GRAMMAR.md §5: `return` only goes in a function's body.
    fn check_return(&mut self, statement: SyntaxNode<'a>) {
        if self.in_function {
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
            self.in_function = true;
        }
    }

    fn close_scope(&mut self) {
        let Some(closed) = self.open.pop() else {
            return;
        };
        if self.scope_kind(closed.id) == Some(ScopeKind::Function) {
            self.in_function = false;
        }
        for name in self.declared_names.drain(closed.names_before..).counted() {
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
        // A script is at most 1 MiB, so it has far fewer than u32::MAX declarations.
        let id = DeclarationId(u32::try_from(self.declarations.len()).unwrap_or(u32::MAX));
        let scope = self.current_scope();
        self.declarations.push(Declaration {
            kind,
            name: name.span(),
            node: node.id(),
            skipped,
        });
        self.placements.push(Placement {
            scope,
            visible_from: visible_from(kind, name, node),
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
        let scope = self.current_scope();
        if self.scope_of(existing) == Some(scope) {
            // The first declaration, which a third one names too.
            let first = self
                .first_in_scope
                .get(&(scope, name))
                .and_then(|first| self.declarations.get(first.index()))
                .unwrap_or(declared);
            let could_assign = is_variable(kind) && is_variable(declared.kind);
            return Some(CheckErrorKind::DeclaredTwice {
                first: first.name,
                could_assign,
            });
        }
        if self.in_function && self.script_value(existing).is_some() {
            // The function can't see it, so its own name hides nothing.
            return None;
        }
        Some(CheckErrorKind::HidesName {
            outer: declared.name,
        })
    }

    /// Resolves the `NameExpr` `node`, inside `parent`.
    ///
    /// In a function the script's `let` and `state` are invisible (LANGUAGE.md §9), so their
    /// names mean a built-in there if one has the name, such as the constant `up` (ADR 0004).
    /// Otherwise the name resolves to nothing, and [`finish`](Self::finish) explains why.
    fn resolve(&mut self, node: SyntaxNode<'a>, parent: SyntaxNode<'a>) {
        let Some(expr) = NameExpr::cast(node) else {
            return;
        };
        let Some(name) = expr.name() else {
            return;
        };
        let assigned = is_assigned(node, parent);
        let text = name.text();
        let declared = self
            .visible_declaration(text)
            .filter(|id| !self.in_function || self.script_value(*id).is_none());
        let resolution = if let Some(id) = declared {
            self.check_assignment(id, name.span(), assigned);
            Resolution::Declared(id)
        } else if let Some(found) = builtin(text, self.version).filter(|found| found.is_bare_name())
        {
            if assigned {
                let what = NameKind::Builtin(found.kind);
                self.error(name.span(), CheckErrorKind::NotAssignable { what });
            }
            Resolution::Builtin(found)
        } else if self.in_header {
            self.error(name.span(), CheckErrorKind::NameInHeader);
            Resolution::Unresolved
        } else if self.in_input {
            // The type checker says the whole part has to be written out. The resolver gives that
            // error only for a default that's one name, which may be a built-in's, misspelt.
            if parent.kind() == SyntaxKind::InputDefault {
                self.unresolved(text, name.span(), NameUse::InputDefault);
            }
            Resolution::Unresolved
        } else {
            let pine_nz = PostfixExpr::cast(parent)
                .and_then(pine_nz_callee)
                .is_some_and(|callee| callee.syntax().id() == node.id());
            let used = if assigned {
                NameUse::Assigned
            } else if pine_nz {
                NameUse::PineNzCall
            } else {
                NameUse::Read
            };
            self.unresolved(text, name.span(), used);
            Resolution::Unresolved
        };
        self.uses.push((node.id(), resolution));
    }

    /// Checks an assignment to the declaration `id`: only a `let` or a `state` can be assigned
    /// (GRAMMAR.md §5).
    fn check_assignment(&mut self, id: DeclarationId, span: Span, assigned: bool) {
        let Some(kind) = self.declarations.get(id.index()).map(|found| found.kind) else {
            return;
        };
        if assigned && !is_variable(kind) {
            let what = NameKind::Declared(kind);
            self.error(span, CheckErrorKind::NotAssignable { what });
        }
    }

    /// Records a name that resolved to nothing, for [`finish`](Self::finish).
    fn unresolved(&mut self, name: &'a str, span: Span, used: NameUse) {
        self.unresolved.push(Unresolved {
            name,
            span,
            scope: self.current_scope(),
            in_function: self.in_function,
            in_own_declaration: self.declaring == Some(name),
            used,
        });
    }

    /// Works out the error for each name that resolved to nothing, now that every declaration
    /// is known, and keeps the first [`MAX_ERRORS`](chartscript_syntax::MAX_ERRORS) errors in
    /// source order. A suggestion is worked out only for a name whose error is kept, so a script
    /// of unknown names stays linear. Pine's `nz(…)` has its error from the type checker.
    fn finish(mut self) -> Names {
        for name in core::mem::take(&mut self.unresolved).into_iter().counted() {
            // An input's default takes no declared name, wherever it's declared.
            if name.used != NameUse::InputDefault
                && let Some(kind) = self.declared_out_of_reach(&name)
            {
                self.error(name.span, kind);
            } else if name.used != NameUse::PineNzCall {
                let mut errors = core::mem::take(&mut self.errors);
                errors.push_with(name.span, |kept| {
                    CheckError::new(name.span, self.unknown(&name, kept))
                });
                self.errors = errors;
            }
        }
        // This caps the name errors alone. GRAMMAR.md §7 caps syntax and check errors together,
        // which the checker's driver does when it merges the lists (#102).
        let (errors, more_errors) = self.errors.into_sorted();
        Names {
            declarations: self.declarations,
            declared_by: self.declared_by,
            uses: self.uses,
            errors,
            more_errors,
        }
    }

    /// The error for `name`, which resolved to nothing. An input's default is written out, so the
    /// only names suggested for one are built in, and no declaration would help (LANGUAGE.md §6).
    fn unknown(&self, name: &Unresolved<'a>, kept: &Kept) -> CheckErrorKind {
        let is_default = name.used == NameUse::InputDefault;
        let suggestion = self
            .suggest(name)
            .filter(|found| !is_default || builtin(found, self.version).is_some());
        if is_default && suggestion.is_none() {
            return CheckErrorKind::Type(TypeError::InputDefaultNotWrittenOut);
        }
        CheckErrorKind::UnknownName {
            suggestion: suggestion.map(|found| kept.copy(found)),
        }
    }

    /// The error for a name that resolved to nothing though the script declares it: later in a
    /// scope around it, or in its own declaration, or as the script's `let` or `state`, read in a
    /// function. The innermost scope that declares it decides, so a function's own local declared
    /// below the use wins over the script's `let`. `None` for a name declared nowhere.
    fn declared_out_of_reach(&self, name: &Unresolved<'a>) -> Option<CheckErrorKind> {
        let mut scope = Some(name.scope);
        while let Some(id) = scope {
            count_steps(1);
            if let Some(found) = self.first_in_scope.get(&(id, name.name)) {
                return Some(self.declared_elsewhere(name, *found));
            }
            scope = self.scopes.get(id).and_then(|open| open.parent);
        }
        None
    }

    /// The name visible where `name` is, or the built-in, closest to it. The names are the
    /// [`SUGGESTED_DECLARATIONS`] declared nearest above it in the scopes around it, innermost
    /// first, leaving out the script's `let` and `state` in a function.
    fn suggest(&self, name: &Unresolved<'a>) -> Option<&'a str> {
        let source = self.tree.source();
        let scopes = core::iter::successors(Some(name.scope), |id| {
            self.scopes.get(*id).and_then(|scope| scope.parent)
        });
        let declared = scopes
            .filter_map(|id| self.scopes.get(id))
            .flat_map(|scope| scope.declarations.iter().rev().copied())
            .counted()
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
        closest(name.name, declared.chain(builtins))
    }

    /// The error for `name`, which resolved to nothing though `found` declares it in a scope
    /// around it.
    fn declared_elsewhere(&self, name: &Unresolved<'a>, found: DeclarationId) -> CheckErrorKind {
        if name.in_function
            && let Some(keyword) = self.script_value(found)
        {
            return if name.used == NameUse::Assigned {
                CheckErrorKind::FunctionAssignsScriptValue { keyword }
            } else {
                CheckErrorKind::FunctionReadsScriptValue { keyword }
            };
        }
        if name.in_own_declaration {
            return CheckErrorKind::UsedInOwnDeclaration;
        }
        let declaration = self
            .declarations
            .get(found.index())
            .map_or(name.span, |declaration| declaration.name);
        CheckErrorKind::UsedBeforeDeclaration { declaration }
    }

    fn error(&mut self, span: Span, kind: CheckErrorKind) {
        self.errors.push(CheckError::new(span, kind));
    }

    /// The declaration of `name` visible here.
    #[cfg_attr(test, track_caller)]
    fn visible_declaration(&self, name: &str) -> Option<DeclarationId> {
        count_steps(1);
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

/// Where the scope of a declaration sees it from: a `let`, `state`, `input` or `use` after its
/// statement, so its value can't read it, and the rest from their name.
fn visible_from(kind: DeclarationKind, name: SyntaxToken<'_>, node: SyntaxNode<'_>) -> u32 {
    match kind {
        DeclarationKind::Let
        | DeclarationKind::State
        | DeclarationKind::Input
        | DeclarationKind::Library => node.span().end,
        DeclarationKind::Function | DeclarationKind::Parameter | DeclarationKind::LoopVariable => {
            name.span().start
        }
    }
}

/// The name a `let`, `state`, `input` or `use` declares, and what it is, or `None` for any other
/// node.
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

/// Whether `node` is a header that takes options: an indicator's or a strategy's.
fn is_header(node: SyntaxNode<'_>) -> bool {
    matches!(
        node.kind(),
        SyntaxKind::IndicatorHeader | SyntaxKind::StrategyHeader
    )
}

/// Whether a node of `kind` is a part of an input that's written out (LANGUAGE.md §6).
const fn is_input_part(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::InputDefault
            | SyntaxKind::InputFrom
            | SyntaxKind::InputTo
            | SyntaxKind::InputStep
            | SyntaxKind::InputChoices
    )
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
