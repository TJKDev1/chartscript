# 0015: A hand-written parser and a lossless syntax tree

- Status: accepted
- Date: 2026-12-14
- Issue: #5

## Context

The parser is the first code to read a stranger's script, so ADR 0001's rules weigh most on it:

- Every error has a line, a column and, where one is likely, the fix, in the language's words
  (LANGUAGE.md §12).
- After an error the parser recovers, so one pass reports errors in several statements (#12).
- No source text makes it panic, hang or allocate without bound, and recursion has a depth limit.
- It is `no_std` + `alloc` and builds for `wasm32v1-none`, because the compiler runs inside the
  `script.chartscript` plugin.

Later the language server (#47) and the formatter (#48) build on the same parser. The language
server needs the span of every token and a tree for a half-written script. The formatter needs the
comments where they were. Errors also become data with a fix as a text edit (#46).

The grammar is small and was written for a hand-written parser: it needs at most two tokens of
lookahead (GRAMMAR.md). The hard parts are in the lexer: line ends that end a statement only
sometimes, words that are keywords only in one place, unit literals decided by the letters after a
number, version tokens after `version` and `use`, and expressions inside text.

## Options

For the parser:

1. **A combinator library such as `chumsky`.** It works without `std` and has recovery built in.
   Its errors are sets of expected tokens ("found `x`, expected `,` or `)`"). Turning those into
   §12 messages means guessing afterwards what the parser was doing, which the parser knew. Its
   recovery skips to delimiters, while ours should follow statement ends. It builds whatever tree
   the combinators return, with no comments or spaces, so the formatter would need a second tree.
   Its deeply generic types slow builds, and its code isn't held to ADR 0001's lints, yet it would
   sit on the path of every untrusted script.
2. **A lexer generator such as `logos`, with a hand-written parser.** `logos` handles plain tokens,
   but the hard tokens depend on context, so they'd be hand-written anyway. It saves a few hundred
   lines and adds a procedural macro.
3. **A generated parser: LALRPOP, pest or tree-sitter.** LR and PEG generators give generic errors
   and coarse recovery. Tree-sitter is C, not `no_std`, and would be a second grammar to keep in
   step with this one. It stays a good fit for the highlighting grammar (#49), which is another job.
4. **A hand-written lexer and recursive-descent parser, with no dependencies.** More code to write
   and test. Every error is written where the parser knows which construct it's in and which
   bracket it opened, recovery follows our statement ends, and the code follows ADR 0001.

For the tree:

- **A. An abstract syntax tree with spans**, and comments in a list beside it. The checker reads it
  directly. The formatter has to guess which node each comment belongs to, a common source of
  comments that move. A half-written statement needs an optional field for every part.
- **B. A lossless syntax tree.** Every byte of the source is in exactly one token, comments and
  spaces included, and tokens sit in nodes. Printing the tree gives back the source, so #13's round
  trip holds by construction. The formatter sees each comment where it is, the language server finds
  the node under the cursor, and a broken statement is a node with an error inside. Typed views over
  the tree give the checker what an abstract tree would. It costs that one extra layer.

## Decision

Option 4 with tree B: a hand-written lexer and recursive-descent parser with no dependencies,
building a lossless syntax tree. It goes in `chartscript-syntax`
([ADR 0011](0011-crates-and-the-plugin.md)). It reads the version line first and then uses that
version's keywords and rules ([ADR 0016](0016-language-version-line.md)).

GRAMMAR.md §7 states what a script sees: the limits on size and nesting, how the parser recovers
after an error, and the messages. This ADR gives the reasons, and how the parser keeps those rules.

### Limits

- **Size.** A script is at most 1,048,576 bytes (1 MiB). The largest corpus script is under 7 KB.
  A larger script gets one error before lexing, and every offset then fits in a `u32`.
- **Depth.** A script nests at most 256 levels, counted in the language's terms: brackets, `if`,
  operator chains, `-` and `not` (GRAMMAR.md §7). The parser counts exactly those, not tree nodes,
  so adding a wrapper node to the tree never changes which scripts compile. A chain holds its first
  operand, which the parser has read by the time it sees the operator, so when the parser sees the
  operator, it adds a level to everything it has read of that operand.

  The parser reads expressions by precedence climbing, and is written so one level costs at most 3
  tree levels and 12 parser stack frames: a call's arguments, the costliest level, take 12 frames
  in a build that inlines nothing, a bracket or a block 8. So the tree is at most
  3 × 256 + 5 = 773 nodes deep, and later passes over it (the checker, #14) may recurse. Four of
  the 5 are what level 0 can hold: the script, a top-level item, a part of it such as an input's
  `from` or a header's argument, and a postfix chain. The fifth is at the deepest level: a postfix
  chain's base, `a` in `a.b`, is a node below the level's own three, because no deeper level's
  call sits beside it, so `input x = f(f(…a.b…)) "L"` with 256 calls is 773 nodes deep. That needs
  one promise from the parser: an `input`, `group` or `fn` inside a block is an error, and its
  tokens go in an `Error` node with no declaration node under it, because a declaration there
  would add its own parts to the block's level. A test builds a script at the
  limit from each kind of level, parses it and runs the checker over it on `wasm32` in a stack of
  `PLUGIN_STACK_SIZE` bytes, the constant the plugin is linked with, so the kind that costs the most
  stack is covered. The same test checks the tree's depth.

  An operator chain counts once however long it is, and so does an else-if chain. Counting each
  operator would make a 300-term sum or a long else-if chain invalid forever, though the parser
  reads both in a loop. It's settled now because it decides which scripts are valid, and version 1
  freezes that.
- **Progress.** The parser counts how many times it looks at a token or opens a node without taking
  a token, and taking a token resets the count. The most looks between two tokens come from
  unwinding after an error at the depth limit or at the end of the script, when each of up to 256
  levels looks at the next token a few times as it closes, at most 2 today. The limit is 16,384:
  256 levels × 16 looks × 4 for margin. At the limit the parser stops with an internal error and
  puts the tokens it hasn't read in one `Error` node, so the tree still holds the whole source. No
  script, valid or not, should reach it, so the fuzz target fails whenever this error appears. A
  parser bug then can't loop forever.
- **Nodes and errors.** The progress limit alone would allow 16,384 nodes per token, too loose to
  mean anything. The real bound is nodes ≤ 4 × tokens + 1,024: four per token plus four per level
  of nesting. The builder checks it as it goes and stops with the same internal error if a node
  would break it, and the fuzz target checks it on every input. Tokens are at most two per byte,
  counting the empty closing brackets below. The parser also counts every node it opens, the
  ones it abandons included, and every error it reports, and stops with the internal error past
  twice the node limit. The margin over the node limit is for the abandoned nodes and the errors,
  a few per token or level at most. So a parser bug can't write events without bound either.

  A script reports at most 100 errors and counts the rest, and a statement reports one. The
  builder applies both rules, because it knows which statement each error is in: the innermost
  open where the parser reported it, or, for the lexer's, where its token goes. In source order,
  it keeps the first error of each statement, then the first 100 of those. An internal error is
  kept past the 100, so the fuzz target always sees it.

### Tokens

One enum, `SyntaxKind`, names every token and node kind. A token is a kind and a span:

```rust
pub struct Span { pub start: u32, pub end: u32 }      // byte offsets, end excluded
pub struct Token { pub kind: SyntaxKind, pub span: Span }
```

The lexer never fails. A character or literal it can't read, such as `1.5h`, becomes an `Error`
token with an error recorded, and lexing goes on. Spaces and tabs are `Whitespace`, `//` to the line
end is `Comment`, each LF or CRLF is a `LineEnd`, and a byte order mark at the start is `Bom`. These
are trivia, which the parser doesn't see. A CR with no LF after it is an `Error` token, not a line
end (GRAMMAR.md §2).

A second pass prepares the tokens for the parser. First it closes brackets left open, where
GRAMMAR.md §7 says. Closing adds an empty `)` or `]` token, which holds no source text, so
printing the tree still gives the source back. The parser reads it as a real bracket and reports
the error at the opening one. The words a line has to start with to close a bracket can't appear
inside brackets in a valid script, so the rule changes nothing for one. In a script with a missing
`)` it keeps the error to one statement instead of letting the bracket swallow the rest of the
file.

Then the pass applies GRAMMAR.md §2's four rules for line ends. It closes brackets first, so the
line end before a `let` that closed a `(` is no longer inside brackets. Where a run of line ends,
blank lines and comment-only lines ends a statement, the pass turns its first `LineEnd` into a
`Newline`, the grammar's `NL`. The other line ends stay trivia.

Text is several tokens, so the language server can complete names inside `{…}`. `"RSI {r:1}"` is
`TextStart`, `TextChunk` (`RSI `), `InterpolationOpen`, the expression's own tokens (`r`),
`InterpolationFormat` (`:1`), `InterpolationClose` and `TextEnd`. Escapes and `{{` stay inside the
chunk. The parser reads the tokens between the braces as an `expr`.

### The tree

```rust
pub struct SyntaxTree {
    source: Box<str>,
    tokens: Vec<Token>,        // every token, trivia included, in source order
    nodes: Vec<Node>,          // pre-order: a node comes before its children
    errors: Vec<SyntaxError>,
}

pub struct Node {
    pub kind: SyntaxKind,
    pub first_token: u32,      // tokens[first_token..end_token] are this node's
    pub end_token: u32,
    pub subtree_end: u32,      // nodes[index + 1..subtree_end] are its descendants
}
```

A node's id is its index in `nodes`. Its first child is the next node, and each further child
starts at the `subtree_end` of the one before, so walking the tree needs no pointers.

A chain the parser reads in a loop is one flat node. `a + b - c` is one `BinaryExpr` with three
operands and two operators, and an else-if chain is one `If` with a branch per condition. The typed
view folds a chain from the left, so the checker still sees `(a + b) - c`. So the tree's depth
follows what the script nests, not how long its chains are.

The parser doesn't build the tree directly. It writes events: open a node, take a token, report an
error, close a node. An open node can later be wrapped in a new parent, which chains need, because
the parser only knows a chain has started once it has read the first operand. A builder turns the
events into the tree and puts the trivia back:

- Spaces and line ends go to the innermost node open at that point.
- A comment on a line of its own goes to the statement after it, so the formatter moves it with that
  statement. With no statement after it in the block, it goes to the block. A comment before the
  version line goes to the version line's node. A comment on a line of its own inside brackets,
  where no statement opens, goes to the innermost node open there, like spaces.
- A comment after code on the same line goes to the statement on that line.

An `Error` node where a statement goes, at the top level, in a block or in a group, counts as a
statement for these rules and for the one error per statement. So a line the parser reads as no
statement keeps its comment and reports one error.

The checker reads the tree through typed views, one per node kind, in an `ast` module: `LetDecl`
with `name()` and `value()`, `Expr` as an enum over the expression kinds, and so on. A part that may
be missing in a broken script returns an `Option`. A view finds a part by its kind or by the token
before it, so a missing part never makes it return the wrong one. A part neither would find gets a
node of its own, as an input's default does: in `input x = from 1 "L"` the default is missing, and
`"L"` is still the label. The one view that goes by order is an `if` expression's branch with no
`then`: its condition is the first child node and its value the second, because the parser reads
the condition first. An `Error` node counts in that order, so in `if 1.5h b` the condition is
missing, not `b`.

### Errors and recovery

A syntax error is data. The fix is a text edit that #46 hands to the language server and to the AI
that writes scripts:

```rust
pub struct SyntaxError { pub span: Span, pub kind: SyntaxErrorKind }   // kind: #[non_exhaustive]
pub struct Fix { pub span: Span, pub replacement: String }             // from SyntaxError::fix()
```

One function turns any compiler error into `Line L, column C: message`. Columns count Unicode
scalar values from 1, as GRAMMAR.md §7 says, and the language server converts spans to its own
positions.

GRAMMAR.md §7 has the recovery rules, the bracket closing, the limit of one error per statement and
the messages. The reasons:

- Recovery follows statement ends, the unit a user writes and fixes. One mistake gives one error,
  and the statements around it are read as usual. Skipping to the next delimiter, as libraries do,
  reports errors for tokens that are fine.
- A statement gets one error, because a second one in the same statement is usually caused by the
  first. Each statement inside its blocks still gets its own.
- A script gets at most 100, because a pasted file of something else would otherwise give
  thousands, and the AI that writes scripts reads them all.
- A missing token is treated as present when the next token could follow it, so the rest of the
  statement is read as written: `if a b else c` reports only the missing `then`.

The checker skips the smallest statement that holds each syntax error, not the whole top-level
item, and checks everything else. A skipped `let`, `state`, `input` or `fn` whose name the parser
read still declares that name, with an error type that every use accepts without an error of its
own. So a typo neither hides the type errors elsewhere nor causes new ones, such as "unknown name"
at every use of a name whose `let` had a typo. Bytecode is only made from a script with no errors.

The language server parses the whole file again on every edit. The parser is linear in the source,
and scripts are small, so no incremental parsing is planned.

## Consequences

- No new dependency. The lexer, parser and tree are more code than a library would need, and the
  fuzz target (#13) is what keeps that code honest. It fails on the internal error and on a tree
  that breaks the node bound.
- Printing the tree gives the source back, so the round-trip test (#13) holds by construction.
- The formatter (#48) and the language server (#47) work on the parser's own tree, comments
  included. The highlighting grammar (#49) stays a separate TextMate grammar, checked against the
  corpus.
- Every new syntax node needs a typed view, and the checker handles missing parts.
- GRAMMAR.md §7 states the size and nesting limits, the recovery rules and the messages. They are
  part of the language: a script nested 300 levels deep is invalid in every version.
