# ChartScript: reference grammar

Status: **draft**. This is the exact syntax of the language described in
[LANGUAGE.md](LANGUAGE.md). Where the two disagree, this file decides the syntax and
LANGUAGE.md decides the meaning, and the disagreement is a bug to fix in one of them.

The parser is hand-written recursive descent ([ADR 0015](adr/0015-hand-written-parser.md)) and
follows this grammar looking at most two tokens ahead. The second token is needed only to tell
`name = …` and `name: …` from an expression that starts with a name (§4). §5 lists the rules that
need names and types, which the type checker enforces. §7 gives the limits on a script's size and
nesting, and how the parser recovers from an error.

## 1. Notation

```
rule   = a b          a then b
       | c            or c
x?                    optional
x*                    zero or more
( … )                 grouping
"if"  '"'             a keyword or symbol, written as it appears
IDENT                 a token from §2, in capitals
// …                  a remark, not part of the rule
```

`NL` is a line end and `EOF` the end of the file. Both are tokens.

## 2. Tokens

Source is UTF-8. Names, keywords and numbers are ASCII; text and comments may hold any character.
A byte order mark (U+FEFF) at the very start is skipped.

### Spaces, comments and line ends

- Spaces and tabs separate tokens and are otherwise ignored.
- `//` starts a comment that runs to the end of the line.
- A line end is LF or CRLF. A run of line ends, including blank and comment-only lines between
  them, is one `NL` token. A CR on its own is an error (§7), in text and comments too, because
  some editors show it as a line end. In a comment, it also ends the comment.

The lexer drops an `NL`:

1. at the start of the file;
2. inside `( )` and `[ ]`, at any depth, but not inside a `{` opened within them, which only an
   invalid script has;
3. after a token that can't end a statement: `,` `(` `[` `{` `=` `+=` `-=` `*=` `/=` `:` `+` `-` `*` `/`
   `mod` `??` `==` `!=` `<` `<=` `>` `>=` `is` `and` `or` `not` `then` `else` `..` `..=`;
4. before a token that can't start a statement: `}` `then` `else` `and` `or`.

For rules 3 and 4, `&&`, `||` and `!`, which are errors (§7), count as the `and`, `or` and `not`
they were written for, so the one mistake gives one error.

Rule 3 lets a long expression break after an operator or a comma. Rule 4 lets it break before
`then`, `else`, `and` or `or`, and lets `else` start the line after a `}`. A line that starts with `-`
is a new statement, so `a` on one line and `-b` on the next is two statements, and the second is an
error, because a statement can't start with `-`.

### Names and keywords

```
IDENT  = letter ( letter | digit | "_" )*
letter = "a"…"z" | "A"…"Z"
digit  = "0"…"9"
```

These are keywords and can't be used as names:

```
indicator strategy library version input group let state fn export return use as
if then else when on for in and or not is mod na true false
```

These words have a meaning only where the grammar names them, and are ordinary names elsewhere:
`chartscript` `chart` `pane` `tick` `close` `every` `bar` `from` `to` `step`.

After `.`, the lexer reads any word as an `IDENT`, keywords included. So a function that a library
exports stays callable as `lv.select(…)` from a script whose language version made `select` a
keyword.

### Numbers and unit literals

```
NUMBER    = digits ( "." digits )? exponent?
digits    = digit ( "_"? digit )*
exponent  = ( "e" | "E" ) ( "+" | "-" )? digits

PERCENT   = NUMBER "%"
RISK      = NUMBER "R"
TIMEFRAME = digits ( "m" | "h" | "d" | "w" | "mo" )
```

The lexer reads a `NUMBER`, taking an `e` or `E` as an exponent only when a digit, or a sign and a
digit, follows it. Then it reads a `%`, or every letter, digit and `_` directly after the number, and
decides by what it read:

| After the number | Token |
|---|---|
| nothing | `NUMBER` |
| `%` | `PERCENT` |
| `R` | `RISK` |
| `m` `h` `d` `w` `mo`, after a number with no `.` or exponent | `TIMEFRAME` |
| anything else | An error. `1.5h` gets "timeframes are whole numbers; write `90m`", and `5mod` gets "put a space before `mod`" |

`10_000` is ten thousand. A `_` must sit between two digits: `1__0` and `1_` are errors. `_1` is
neither a number nor a name, because a name starts with a letter, so it's an error. A `%` that
doesn't follow a number is an error that suggests `mod`.

A `NUMBER` is the 64-bit floating-point number nearest its decimal value, and a `PERCENT` the one
nearest a hundredth of it, rounded once. A literal whose value rounds past the largest number is an
error: "this number is too large; the largest is about 1.8e308". For a `PERCENT` the value is the
hundredth, so `1e309%` is fine ([ADR 0013](adr/0013-bit-identical-numbers.md)).

### Versions

```
VERSION       = digits "." digits ( "." digits )?
VERSION_RANGE = digits "." ( "x" | digits ( "." ( "x" | digits ) )? )
```

`VERSION` is `1.0` or `1.0.2`. `VERSION_RANGE` is `1.x`, `1.2`, `1.2.x` or `1.2.3`.

The lexer reads a `VERSION` when the previous token is `version`, and a `VERSION_RANGE` when the
previous two are `use` and a `TEXT`, in each case only on the same line as that previous token.
Anywhere else, `1.10` is the number 1.1.

```
LANGUAGE_VERSION = "1"…"9" digit*
```

`LANGUAGE_VERSION` is the version of the language on the script's first line (§3), not a library's
`VERSION`. The lexer reads one only after `chartscript` as the script's first word. Anything else
there, up to a comment or the line end, is an error: `0`, `01`, `1_0`, `2.0` and `1 indicator` all
are. LANGUAGE.md §2 gives the errors for a version line that's wrong or missing
([ADR 0016](adr/0016-language-version-line.md)).

### Text

```
TEXT          = '"' ( char | escape | "{{" | "}}" | interpolation )* '"'
char          = any character except '"', "\", "{", "}" and a line end
escape        = "\" ( '"' | "\" | "n" | "t" | "u{" hex+ "}" )
interpolation = "{" expr format? "}"
format        = ":" digits       // no spaces inside it or before the "}"
```

- Text can't span lines. A line end inside quotes is an error, and so is a lone `}`, which suggests
  `}}`.
- `\u{…}` holds the hex code of a Unicode character: at most `10FFFF`, and not `D800` to `DFFF`.
- For an interpolation, the lexer takes everything up to the next `}`, which can't contain `"`, `{`
  or a line end; a `{` whose `}` doesn't come first is an error that suggests `{{`. If what the
  lexer took ends in `:` and digits outside any parentheses, they set the decimals. The parser then
  reads the rest as an `expr`. So `{close:2}` is `close` with two decimals, and `{f(a: 1):2}` is
  `f(a: 1)` with two, but in `{close: 2}` and `{close:2 }` the `:` is part of the expression. At
  most 20 decimals: `{close:21}` is an error, "a number prints with at most 20 decimals"
  ([ADR 0013](adr/0013-bit-identical-numbers.md)).

### Colours

```
COLOR = "#" hex hex hex hex hex hex ( hex hex )?
hex   = digit | "a"…"f" | "A"…"F"
```

Six digits are red, green and blue; eight add opacity. Theme roles such as `up` are ordinary names.

### Symbols

```
( ) [ ] { } , : . = += -= *= /= == != < <= > >= + - * / ?? .. ..=
```

## 3. Scripts

```
script         = version_line ( run_script | library_script )
version_line   = "chartscript" LANGUAGE_VERSION NL     // the same in every language version

run_script     = run_header uses ( NL top_item )* NL? EOF
run_header     = "indicator" TEXT placement?
               | "strategy" TEXT placement? ( "," named_arg )*
placement      = "on" "chart"
               | "in" "pane"
top_item       = fn_decl
               | input_decl
               | group_decl
               | statement

library_script = "library" TEXT "version" VERSION uses ( NL "export"? fn_decl )* NL? EOF

uses           = ( NL use_decl )*
use_decl       = "use" TEXT VERSION_RANGE "as" IDENT

fn_decl        = "fn" IDENT "(" params? ")" ( "=" expr | block )
params         = param ( "," param )* ","?
param          = IDENT ( ":" IDENT )?             // the type: number, bool, text, color …
```

So the version line comes first, then the header, then `use`. `input`, `group` and `fn` come only at
the top level, and `export` only in a library. Blank lines and comments may come before the version
line, because the lexer drops an `NL` at the start of the file.

A parameter's type is inferred when it isn't written, and a list parameter is always inferred.

## 4. Statements and expressions

### Statements

```
statement   = let_decl
            | state_decl
            | if_stmt
            | when_stmt
            | for_stmt
            | return_stmt
            | name_stmt

input_decl  = "input" IDENT "=" expr input_limit? TEXT
input_limit = "from" expr "to" expr ( "step" expr )?
            | "step" expr
            | "from" "[" expr ( "," expr )* ","? "]"
group_decl  = "group" TEXT "{" ( input_decl ( NL input_decl )* )? "}"

let_decl    = "let" IDENT "=" expr
state_decl  = "state" IDENT "=" expr

if_stmt     = "if" expr block ( "else" ( if_stmt | block ) )?
when_stmt   = "when" expr when_timing? block
when_timing = "on" ( "tick" | "close" | "every" ( "bar" | "tick" ) )
for_stmt    = "for" IDENT "in" expr ( ( ".." | "..=" ) expr )? block
return_stmt = "return" expr
name_stmt   = postfix ( assign_op expr )?
assign_op   = "=" | "+=" | "-=" | "*=" | "/="

block       = "{" ( statement ( NL statement )* )? "}"
```

- **The first token picks the statement.** A keyword picks its rule, and anything else is a
  `name_stmt`.
- **A `name_stmt` is an assignment or a call.** With `=` or a compound operator such as `+=`, the
  left side must be a plain name: `peak = high`, `total += x`. Without, it must end in a call:
  `plot(r, "RSI")` or `pivots.push(high)`.
- **An `if` condition ends at `{`**, because no expression contains `{`. An `if` at the start of a
  statement is always an `if` statement.
- **`for` reads an expression, then checks for `..` or `..=`.** With one, it loops over a range;
  without, over a list.
- **The default of an `input` ends at `step`, `from` or its label**, and the lower bound at `to`,
  because none of them can continue an expression. After `from`, a `[` starts a list of choices.

### Expressions

From loosest to tightest:

```
expr        = "if" expr "then" expr "else" expr
            | or_expr
or_expr     = and_expr ( "or" and_expr )*
and_expr    = not_expr ( "and" not_expr )*
not_expr    = "not" not_expr
            | comparison
comparison  = coalesce ( compare_op coalesce | "is" "not"? "na" )?
compare_op  = "==" | "!=" | "<" | "<=" | ">" | ">="
coalesce    = additive ( "??" additive )*
additive    = term ( ( "+" | "-" ) term )*
term        = unary ( ( "*" | "/" | "mod" ) unary )*
unary       = "-" unary
            | postfix
postfix     = primary ( "[" expr "]" | "." IDENT | "(" args? ")" )*
primary     = NUMBER | PERCENT | RISK | TIMEFRAME | TEXT | COLOR
            | "true" | "false" | "na"
            | IDENT
            | "(" expr ")"

args        = arg ( "," arg )* ","?
arg         = named_arg
            | expr
named_arg   = IDENT ":" expr
```

- **An argument is named when it's a name followed by `:`.** The parser checks the second token.
- **The `else` branch reaches as far as it can.** `if a then b else c + 1` is
  `if a then b else (c + 1)`. Parentheses limit it.
- **Comparisons don't chain.** `a < b < c` is an error that suggests `a < b and b < c`.
- **`??` and the arithmetic operators group from the left.** `a - b - c` is `(a - b) - c`.
- **`-` before a number is an operator.** `-5` is `-(5)`, so `x[-1]` holds a negative index, which §5
  rejects.

## 5. Rules after parsing

The type checker enforces these. The section numbers point into LANGUAGE.md.

**Where things may appear**
- `state` is allowed at the top level of a script or of a function body, and not inside `if`, `when`
  or `for`, or after an early `return` (below). A `state` that only exists on some bars would start
  at an unpredictable bar.
- `return` is only allowed in a function body.
- `when` is only allowed at the top level of a script, because each one remembers its condition from
  the bar before ([ADR 0002](adr/0002-when-fires-on-the-change.md)).
- Outputs (`plot`, `hline`, `fill`, `marker`, `paint_candles`, `paint_background`, `show`) are only
  allowed at the top level of a script, outside every block. The titles of `plot`, `hline` and
  `marker` are literal text without a `{…}`, and no two match (LANGUAGE.md §8).
- A function can't call outputs or effects. Its caller does that with what it returns.
- Libraries that use each other can't form a cycle.

**Names (§4, §6, §9)**
- A name is declared once per scope and used only below its declaration. Inner scopes can't hide
  outer names, and built-in names can't be declared again. Inputs and functions share the top-level
  scope. LANGUAGE.md §6, "Scopes", gives the scopes and the messages.
- The constants in [BUILTINS.md](BUILTINS.md) §3 are the exception. A script may declare one of
  their names, but not as a value of the constant's own type. Where a place expects that type, the
  constant wins. Elsewhere the script's own name wins if it declares one, and the constant otherwise
  ([ADR 0004](adr/0004-constants-by-expected-type.md)).
- Only names declared with `let` or `state` can be assigned, and a name holding a list can't be.
- `push`, `set`, `remove` and `clear` only change a list declared with `let` or `state`, and not
  inside a `for` over that same list, at any depth. A constant place in `at`, `set` or `remove`
  must be a whole number, 0 or more ([ADR 0017](adr/0017-removing-and-replacing-list-items.md)).
- A bare read of a `state` that comes before the first statement assigning it, in source order, is an
  error that suggests `x[1]` ([ADR 0003](adr/0003-state-reads-before-assignment.md)). A read inside
  that statement comes before it too, and so does `x[0]`, and a first assignment can't be `+=`,
  `-=`, `*=` or `/=`. A `state` that no statement assigns may be read bare.
- A function reads its parameters, inputs and built-ins only, and can't call itself, directly or
  through other functions.

**Arguments (§7)**
- Positional arguments come before named ones, and each name appears once.
- `record(…)` takes one or more arguments, all named ([ADR 0007](adr/0007-record-values.md)).
- In a script that starts `in pane`, every `label` passes `at:`.

**History and data (§3, §5, §10)**
- In `x[n]`, an `n` that's a constant must be a whole number, 0 or more: `x[-1]`, `x[1.5]` and
  `x[na]` are errors. A computed `n` is rounded down when the script runs, and one that is `na` or
  below 0 gives the type's empty value.
- `x[n]` isn't allowed on a list, on a name declared inside an `if`, `when` or `for` block or after
  an early `return` (below), on a loop's variable, or on a type with no history: `dash`, `kind`,
  `shape`, `place`, `timeframe`, `fraction`, `risk`, `symbol`
  ([ADR 0005](adr/0005-values-of-every-type.md)), or on a record with such a field (§5).
- `==`, `!=`, `<`, `<=`, `>` and `>=` don't take a bare `na`, in brackets or after `-`, beside a
  number or a colour, or beside another `na` (§5). `is na` tests for it.
- On the first bar, `x[n]` on a `state` is its initial value, for any `n`.
- Lengths, `capacity`, `occurrence`, `offset:`, `hline`'s price, `fade`'s opacity and `mix`'s
  share are constants ([BUILTINS.md](BUILTINS.md) §2). Each length is a whole number in its range,
  from 1 to 10,000 for most, an offset is a whole number, and a share and an opacity go from 0% to
  100%. The opacity of `fill`, `paint_background` and `box` needn't be a constant, but a constant one
  has the same range. An input
  passed as one can't have a default or a `from … to` outside that range (BUILTINS.md §2 lists them
  and their ranges).
- The first argument of `bars`, `new_bar`, `intrabars`, `intrabar_delta` and `intrabar_high_time`,
  and the `symbol:` argument, must be a literal or an input.
- History on a value counts the bars of its clock, the chart's or a `bars(…)` call's, and a stateful
  call steps once per bar of it ([BUILTINS.md](BUILTINS.md) §11).
- A script reads at most 8 symbols.

**Effects and state (§8, §9)**
- `alert`, `label`, `segment`, `box`, `enter`, `exit` and `cancel` are only allowed inside `when`.
- `enter`, `exit`, `cancel`, `position` and `equity` are only allowed in a strategy, not in an
  indicator or a library (§11).
- A stateful call isn't allowed inside an `if` or `when` block, the branches of an `if` expression, or
  the right side of `and` or `or`. The condition of a `when` is fine. So is the condition of the
  first `if` in a chain, wherever the `if` statement itself may hold one. An `else if` is inside the
  `else` branch of the `if` before it, so its condition isn't
  ([ADR 0021](adr/0021-stateful-calls-in-else-if.md)). Inside `for`, a stateful call is allowed
  only when the loop's bounds are constants. Reading the history of a computed expression, such as
  `(a + b)[1]`, counts as a stateful call. History on a name doesn't: a bar field, an input, a `let`
  or `state` declared outside `if`, `when` and `for` blocks and not after an early `return`, or a
  field of `bars(…)`. The script keeps that history anyway. History on a function's parameter, or on its own `let` or `state`, isn't a
  stateful call either, but it makes the function stateful, because each call keeps its own copy of
  that history.
- A stateful call or a `state` declaration isn't allowed after an early `return`, one inside an `if`
  or `for` block. A stateful call isn't allowed anywhere in the body of a `for` with a `return` in it
  ([ADR 0026](adr/0026-stateful-calls-after-an-early-return.md)).
- A function is stateful when it declares `state`, calls something stateful, or reads the history
  of a computed expression, of a parameter, or of its own `let` or `state`.

**Limits** ([ADR 0014](adr/0014-the-vm.md))
- Functions call each other at most 32 deep. The error is at the call that goes deeper:
  `functions call each other 33 deep here; the limit is 32`.
- Once every function call is expanded in place, and every loop that holds a stateful call is
  unrolled, the script has at most 250,000 operations. Each counts its price in fuel (LANGUAGE.md
  §8), whether or not it runs, except what comes after a `return` in the same block. A loop that
  isn't unrolled counts one pass. An operation that gives a list, such as `list(…)`, `let copy = xs` or a
  branch of an `if` expression, also counts the copy of one item: 1 for every 8 values of the item, rounded
  down. A branch or a `return` that is itself an `if` expression or a call counts it only there. Window
  lengths, inner bars, bytes of text, the number of items in a list, drawings taken back and the
  price of keeping state add nothing
  ([ADR 0023](adr/0023-what-an-operation-costs.md)). The error is at the call or the unrolled loop
  in the script's own code that passes the limit, or at the operation when it's in neither: `once its functions and loops are expanded, this script has more than 250,000 operations;
  it passes the limit in the call here`, or `in the loop here`, or `here`.
- The script's state, history, lists and indicators fit in 32 MiB, counting each text value at
  1,024 bytes. The error is at the largest part: `this script needs 41 MiB for its state, history,
  lists and indicators, and a script may use 32 MiB; this history is the largest part`. For
  another part it ends ``this `state` ``, `this list`, `this copy of a list` or `this indicator`.
- A record has at most 64 fields, counting those of the records inside it.
- The colours a script can make, those it writes and those `fade` and `mix` give, number at most 256:
  ``this script can make more than 256 colours, the most it can have; it passes the limit here; a `mix`
  makes one for each pair of colours it can be given``. A
  name has the colours of everything that's assigned to it, wherever it's read, and `x[n]` those of `x`.
  A `mix` can't take a colour it made itself: ``this `mix` can take a colour it made itself, because its
  result goes back into a name or a list it reads; keep the result in a name of its own, as in
  `let mixed = mix(…)`, and don't assign that back or put it in that list``. A
  `fade` can. [ADR 0027](adr/0027-which-colours-a-script-can-make.md) says which colours count.
- Each output counts the different colours its colour argument can give, a default included and `na`
  left out. Added up over all outputs they number at most 4,096, which keeps the settings window
  bounded ([ADR 0023](adr/0023-what-an-operation-costs.md)).

**Units (§4)**
- `RISK` is only allowed as the value of `take:` or `trail:`, and as the default, bounds, step and
  choices of an input. Such an input has type `risk`, and its name is only allowed as the value of
  `take:` or `trail:`, so text can't hold it either, as in `"{reward}"`
  ([ADR 0020](adr/0020-risk-inputs.md)).

## 6. Examples

The awkward spots, each parsed as described above:

```chartscript
plot(r, "RSI",
     color: if r > upper then down
            else if r < lower then up
            else muted)

if close > open {
    streak = streak[1] + 1
}
else {
    streak = 0
}

for i in 0..length {
    total = total + close[i]
}
for p in pivots {
    top = max(top, p)
}

when r > upper {
    alert("RSI {r:1} on {tf}")
}
```

- The `plot` call spans three lines, which rule 2 allows inside parentheses. `color:` is a named
  argument because a name is followed by `:`.
- The `else` lines start with `else`, so rule 4 joins them to the line before.
- The first `for` sees `..` after `0` and loops over a range. The second sees `{` after `pivots` and
  loops over the list.
- `{r:1}` prints `r` with one decimal.

## 7. Limits and errors

These hold in every script and every language version, and the parser enforces them
([ADR 0015](adr/0015-hand-written-parser.md)).

### Limits

- **Size.** A script is at most 1,048,576 bytes (1 MiB).
- **Nesting.** A script nests at most 256 levels. The top level of the script is level 0, and each
  of these adds one level to what is inside it:
  - a pair of brackets: `( )`, `[ ]` or `{ }`, which includes a call's arguments, an index, a block
    and a `{…}` in text;
  - an `if`, statement or expression, together with all its `else if` branches;
  - a chain of operators of the same precedence (§4), such as `a + b - c` or `a and b and c`,
    however long it is, and a comparison;
  - each `-` or `not` in front of a value.

  `.` and the name after it add nothing. So `f(a + b * c)` reaches level 3: the call's brackets,
  the `+` chain, then the `*` chain. A 1,000-term sum is one level, and so is an `if` with 1,000
  `else if` branches. A script that goes past 256 levels is an error at the first token that does.

### Positions

Errors give a line and a column, both counted from 1. A line ends at LF or CRLF. A CR on its own
is an error and doesn't end the line. Columns count Unicode scalar values, so a tab, an `é` and an
emoji are one column each.

### Recovery

After a syntax error the parser recovers and reads on, so one pass reports errors in several
statements. To recover, it applies these rules:

1. A broken statement ends at the next `NL` at its own depth, or at the `}` that closes its block.
2. A broken argument or index ends at the next `,` or at the bracket that closes it.
3. A missing token is reported, and the parser goes on as if it were there when the next token could
   follow it.
4. A `{` with no `}` runs to the end of the script, and the error points at the `{`.
5. A block's `{` at the start of the line after its statement is reported, and the block read as
   if the `{` ended the line before. When a statement that needs a block ends its line with no
   `{`, the lines after it that are indented deeper are read as its block, and a `}` with no `{`
   right after them ends it, so the mistake gives one error.

Before the parser reads, the lexer closes brackets left open, so that a missing `)` ends its own
statement instead of swallowing the rest of the file:

- An open `(` or `[` is closed before a `}` that closes a `{` outside it, and before a line whose
  first token is `let`, `state`, `input`, `group`, `fn`, `export`, `use`, `when`, `for` or
  `return`. None of these can appear inside brackets in a valid script, so valid scripts are
  unaffected.
- A `{…}` in text isn't a bracket here. Its closing `}` doesn't close anything else, and a `(` or
  `[` opened inside it is closed at the end of the `{…}`.
- A `)` or `]` closes the nearest open bracket of its kind inside the same `{…}`, closing any `(` or
  `[` opened inside that one first. A closing bracket with nothing of its kind to close is an error.
- Every bracket still open at the end of the script, `{` included, is closed there.
- To close a bracket, the lexer adds the matching closing bracket, holding no text, right after the
  last token before the place where it closes. The parser reads it like one the script wrote, and
  the error points at the opening bracket.
- Brackets are closed before §2's rules for line ends apply, so the line end before such a `let` is
  outside the brackets and ends the statement.

### How many errors

- **One per statement.** A statement reports at most one syntax error, whether it comes from the
  lexer, such as `1.5h`, or from the parser. Later ones in the same statement are dropped, because
  they usually follow from the first. A statement inside a block is a statement of its own, so each
  statement in a block can report one. The header, the version line and each `use` count as
  statements.
- **100 per script.** A script reports at most 100 errors, syntax errors and the checker's together,
  in the order they appear in the script. Where several start at the same place, a syntax error
  comes first, then the checker's in the order it finds them. If there are more than 100, a last
  line says how many: `and 37 more errors`. The message for a bug in ChartScript is always reported,
  past the 100 too.
- **100 warnings per script.** Warnings (LANGUAGE.md §12) are counted apart from errors. A script
  reports the first 100 in the order they appear, and a last line says how many more there are:
  `and 3 more warnings`.
- **One for a newer version.** A script written for a newer language version than the compiler's gets
  that error and no other (LANGUAGE.md §2).
- **No knock-on errors.** The checker skips the smallest statement that holds a syntax error and
  checks the rest. A name such a statement declares is still declared, and its uses give no errors
  of their own. A skipped statement may also be the `return` a function needs, or the first to
  assign a `state`, so nothing is reported for the lack of one.

### Messages

The messages for the common syntax errors, which tests check in full:

| Script | Message |
|---|---|
| `plot(r, "RSI"`, then a line starting with `let` | this `(` is never closed; add `)` after `"RSI"` |
| `if a {` and no `}` | this `{` is never closed; add `}` where its block ends |
| `x = 2)` | this `)` has no `(` to close; remove it |
| `let t = if a b else c` | an `if` expression needs `then`; add `then` after `a` |
| `let t = if a then b` | an `if` expression needs `else`, so it has a value on every bar; add `else` and a value, such as `else na` |
| `if a = b {` | `=` assigns a value; write `==` to compare |
| `let in = 3` | `in` is a keyword, so it can't be a name; pick another name |
| `a < b < c` | comparisons don't chain; write `a < b and b < c` |
| `x % 2` | `%` only makes fractions such as `25%`; write `x mod 2` for the remainder |
| `1.5h` | timeframes are whole numbers; write `90m` |
| `1.5mo`, which no smaller unit makes whole | timeframes are whole numbers, such as `90m` or `4h` |
| `5mod 2` | put a space before `mod` |
| `5x` | `x` isn't a unit; a number can end in `%`, `R`, `m`, `h`, `d`, `w` or `mo` |
| `1_` | a `_` in a number goes between two digits, as in `10_000` |
| `1e309` | this number is too large; the largest is about 1.8e308 |
| `_x` | a name starts with a letter, not `_` |
| `#fff` | a colour is `#` and 6 or 8 hex digits, such as `#7c5cff` |
| `version 1` | a library's version is two or three whole numbers, such as `1.0` or `1.0.2` |
| `use "levels" 1` | a version range is written `1.x`, `1.2`, `1.2.x` or `1.2.3` |
| `"RSI` and the line end | this text is never closed; add `"` before the line ends |
| `"{close"` | this `{` is never closed; add `}` after the expression, or write `{{` for a brace |
| `"a } b"` | this `}` has no `{` to close; write `}}` for a brace in text |
| `"\q"` | `\q` isn't an escape; write `\\` for a backslash |
| `"\u{D800}"` | a `\u` escape holds a character's code in hex, as in `\u{1F600}` |
| `"{close:21}"` | a number prints with at most 20 decimals |
| `a && b` | write `and` instead of `&&` |
| `a \|\| b` | write `or` instead of `\|\|` |
| `!a` | write `not` instead of `!` |
| `'RSI'` | text goes in double quotes, as in `"RSI"` |
| `@`, or `é` outside text | `@` can only appear in text and comments |
| `x = a +` at the end of the script | expected a value after `+`, found the end of the script |
| `let = 1` | expected a name after `let`, found `=` |
| `if a then b`, a statement | expected `{` after `a`, found `then` |
| `let x = 1 2` | expected the end of the line after `1`, found `2` |
| `x = 1 + if a then b else c` | an `if` expression inside an operator goes in brackets, as in `1 + (if a then b else c)` |
| `a is na == b` | comparisons don't chain; write `a is na and a == b` |
| `x is 5` | `is` only checks for `na`, as in `x is na`; write `==` to compare two values |
| `x is not 5` | `is not` only checks for `na`, as in `x is not na`; write `!=` to compare two values |
| `x == 1`, a statement | `==` compares two values; write `=` to assign |
| `x[1] = 2` | only a name can be assigned with `=`, as in `peak = high` |
| `close`, a statement | a value on its own does nothing; assign it with `=`, or pass it to a function such as `plot` |
| `plot(r, title = "RSI")` | a named argument is written `name: value`, as in `title: "RSI"` |
| `float x = 1.0`, and so for any word before a name and `=` | write `let` instead of `float`; a name takes its type from its value |
| `var x = 1` | write `state` instead of `var` |
| `elif a {` | write `else if` instead of `elif` |
| `function f(a)`, and so for `def` and `func` | write `fn` instead of `function` |
| `if a`, then `{` on the next line | put `{` at the end of the line before |
| `a`, then a line starting with `- b` | a statement can't start with `-`; to continue the line before, move `-` to the end of that line |
| `if a {`, then a line starting with `+ b` | a statement can't start with `+`; it starts with a name or a keyword such as `let` |
| `else` with no `if` block before it | this `else` has no `if` before it; an `else` follows the `}` of an `if` |
| `if a {} else {} else {}` | an `if` has one final `else`, after its `else if` branches; remove this one, or make the one before it `else if` |
| `input` in a block, and so for `group`, `fn` and `export` | `input` only goes at the top level of a script, outside every block |
| `use` after another item, or in a block | a `use` goes right after the header, before the rest of the script |
| No header after the version line | after the version line comes the header: `indicator "…"`, `strategy "…"` or `library "…" version 1.0` |
| A second header | a script has one header, right after the version line; remove this one |
| `export fn` in an indicator or a strategy | only a library exports functions; remove `export` |
| `let x = 1` in a library | a library holds only functions, written `fn` or `export fn` |
| `let x = 1` in a group | a `group` holds only inputs |
| `strategy "s", 10_000` | a strategy's options are named, as in `capital: 10_000` |
| A CR on its own | a line ends with LF or CRLF, not CR alone; save the script with other line ends |
| 300 nested `(` | this nests more than 256 levels deep; move part of it into a `let` |
| 300 nested blocks | this nests more than 256 levels deep; move part of it into a function |
| A 2 MB script | this script is 2000000 bytes, and a script can be at most 1048576 (1 MiB) |
| A parser bug | the parser stopped here because of a bug in ChartScript; please report it with this script |
| A compiler bug | this script doesn't compile because of a bug in ChartScript; please report it with this script |

Anything else the grammar needs and doesn't find gets an error like `let = 1`'s: `expected`, what
goes there, the token before it and what's there instead. The token before is left out where a
statement goes, and a text shows whole, as `"RSI"`.

LANGUAGE.md §2 gives the messages for the version line.
