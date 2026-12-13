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
   but the hard tokens depend on context, so they'd be hand-written anyway. It saves a few hundred lines and adds a procedural macro.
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
building a lossless syntax tree. It goes in whichever crate the layout decision (#2) gives the
syntax. It reads the version line first and then uses that version's keywords and rules
([ADR 0016](0016-language-version-line.md)).

### Limits

- **Size.** A script is at most 1,048,576 bytes (1 MiB). The largest corpus script is under 7 KB.
  A larger script gets one error before lexing. Every offset then fits in a `u32`, and tokens, nodes
  and errors are each at most linear in the source.
- **Depth.** The tree is at most 256 nodes deep. A chain like `a + b + c` nests to the left, and the
  parser builds it in a loop, but each operator still adds a level to the tree, so it counts. The
  same count bounds the parser's own recursion, and later passes may recurse over the tree because
  the bound holds for them. A test parses a script at the limit on `wasm32` with the plugin's stack
  and runs the checker over it.
- **Progress.** The parser counts how many times it looks at a token or opens a node without taking
  a token. Taking a token resets the count. At 256 the parser stops with an internal error. So even a
  parser bug can't loop forever, and the parser makes at most 256 nodes or errors per token.

### Tokens

One enum, `SyntaxKind`, names every token and node kind. A token is a kind and a span:

```rust
pub struct Span { pub start: u32, pub end: u32 }      // byte offsets, end excluded
pub struct Token { pub kind: SyntaxKind, pub span: Span }
```

The lexer never fails. A character or literal it can't read becomes an `Error` token with an error
recorded, such as `1.5h`, and lexing goes on. Spaces and tabs are `Whitespace`, `//` to the line end
is `Comment`, and each LF or CRLF is a `LineEnd`. These are trivia, which the parser doesn't see.

A second pass applies GRAMMAR.md §2's four rules for line ends. Where a run of line ends, blank
lines and comment-only lines ends a statement, the pass turns its first `LineEnd` into a `Newline`,
the grammar's `NL`. The other line ends stay trivia.

The same pass closes every open `(` and `[` before a `}`, and before a line that starts with a
keyword that can only start a statement or declaration: `let`, `state`, `input`, `group`, `fn`,
`export`, `use`, `when`, `for` or `return`. None of those can appear inside brackets in a valid
script, so the rule changes nothing for one. In a script with a missing `)`, it keeps the error to
one statement instead of letting the bracket swallow the rest of the file.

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

The parser doesn't build the tree directly. It writes events: open a node, take a token, report an
error, close a node. An open node can later be wrapped in a new parent, which left-nested chains
such as `a + b` need. A builder turns the events into the tree and puts the trivia back:

- Spaces and line ends go to the innermost node open at that point.
- A comment on a line of its own goes to the statement after it, so the formatter moves it with that
  statement. With no statement after it in the block, it goes to the block.
- A comment after code on the same line goes to the statement on that line.

The checker reads the tree through typed views, one per node kind, in an `ast` module: `LetDecl`
with `name()` and `value()`, `Expr` as an enum over the expression kinds, and so on. A part that may
be missing in a broken script returns an `Option`.

### Errors and recovery

A syntax error is data. The fix is a text edit that #46 hands to the language server and to the AI
that writes scripts:

```rust
pub struct SyntaxError { pub span: Span, pub kind: SyntaxErrorKind }   // kind: #[non_exhaustive]
pub struct Fix { pub span: Span, pub replacement: String }             // from SyntaxError::fix()
```

One function turns any compiler error into `Line L, column C: message`. Columns count characters
from 1, so a tab is one column. The language server converts spans to its own positions.

The parser reports at most one error per statement. After an error it skips to the statement's end,
puts the skipped tokens in an `Error` node, and goes on:

1. **Statements** end at the next `Newline` at the same depth, or at the `}` that closes the block.
2. **Inside brackets**, a broken argument or index ends at the next `,` or the closing bracket at its
   depth.
3. **A missing token** is reported and treated as present when the token after it could follow it.
   `if a b else c` reports the missing `then` and parses the rest as if it were there.
4. **A `{` with no `}`** runs to the end of the script. The error points at the `{`.

The checker checks every top-level item that has no syntax error in it, and skips the ones that do,
so a typo neither hides the type errors elsewhere nor causes new ones. Bytecode is only made from a
script with no errors.

GRAMMAR.md §7 lists the messages for the common syntax errors, and tests check each full text.
Any other unexpected token gives "expected …, found …". The parser lists at most three expected
tokens and names tokens in words: `the end of the line`, `the end of the script`, `the name total`,
`the number 5`, `text`, or the symbol or keyword in backticks.

The language server parses the whole file again on every edit. The parser is linear in the source,
and scripts are small, so no incremental parsing is planned.

## Consequences

- No new dependency. The lexer, parser and tree are more code than a library would need, and the
  fuzz target (#13) is what keeps that code honest.
- Printing the tree gives the source back, so the round-trip test (#13) holds by construction.
- The formatter (#48) and the language server (#47) work on the parser's own tree, comments
  included. The highlighting grammar (#49) stays a separate TextMate grammar, checked against the
  corpus.
- Every new syntax node needs a typed view, and the checker handles missing parts.
- GRAMMAR.md §7 states the size and depth limits, the line-end rule for recovery and the recovery
  rules. They are part of the language: a script nested 300 levels deep is invalid.
