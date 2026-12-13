# 0016: The first line names the language version

- Status: accepted
- Date: 2026-12-14
- Issue: #6

## Context

Scripts are saved in workspaces, pasted into forums, kept in repositories and written by an AI. A
saved script has to keep compiling, and keep giving the same outputs bit for bit (LANGUAGE.md §1),
after the language changes. The changes will come: new built-ins, new keywords, rules that turn out
wrong.

Even an addition can break a script. Built-in names and keywords can't be declared again
(LANGUAGE.md §4), so a new built-in called `vwma2` makes `let vwma2 = …` an error in a script that
used to compile. A script written for a newer language should fail on an older app with a clear
error, and must never compile into something else.

Adding a version later would break every script saved without one, so it's settled before the parser
ships.

## Options

1. **The newest compiler accepts every old script.** No version anywhere. Then no keyword or built-in
   can ever be added without breaking someone's names, no rule can change, and a script that uses
   something new fails on an older app with an error about that thing instead of about the version.
2. **The host stores the version next to the script**, in the node's settings. The script's text
   doesn't carry it, so a script pasted from a forum, written by the AI or read from a file loses it,
   and the host has to guess.
3. **A version in the header**, such as `indicator "x" language 1`. The version travels with the
   text. But the header is syntax that later versions may change, with new options or new kinds of
   script, so the compiler would have to parse the header before it knows which rules to parse it
   with. It also sits next to a library's `version 1.0`, which is the library's own version.
4. **A version line of its own, first in the script:** `chartscript 1`. It travels with the text like
   option 3, and its form never changes: a word and a whole number. The compiler reads it before
   anything else and then parses with that version's rules. A host, an editor, the website or a tool
   can read it with a few lines of code. Every script gets one more line.

## Decision

Option 4, and the line is required.

```chartscript
chartscript 1
indicator "RSI signal" in pane
```

### The line

- The first line that isn't blank or a comment is `chartscript`, one or more spaces or tabs, and a
  version: a whole number from 1, written in digits with no `_`, sign or leading zero. A comment may
  follow on the same line.
- No version of the language changes this form.
- `chartscript` means something only there. Anywhere else it's an ordinary name.
- A version is one whole number, without minor versions, because any change can break a script.

### What a version promises

Version 1 is frozen when the first compiler is released (#50). Until then nobody has saved scripts,
and the drafts may still change it.

After that, a released version never changes. Every change to the language goes into the next
version, even one that only adds: a new built-in, a new named argument, a new keyword, a changed
rule or a changed output. So a script that compiles under version N on one app compiles, with the
same outputs, on every app that supports N. Changes collect in the next version until a compiler
release ships it, so versions come with releases, not with each change.

The one exception is a bug, where the compiler doesn't do what the docs of that version say. Fixing
it changes every version that has it.

A compiler supports every version from 1 to its newest, and no version is ever dropped.

### What a host does

| The script's first line | The host | Message |
|---|---|---|
| A version the compiler supports | Compiles it under that version's rules | |
| A version newer than the compiler's | Doesn't run it, and keeps its text unchanged | Line 1, column 13: this script is written for ChartScript 3, and this app supports ChartScript 1 to 2; update the app to run it |
| No version line | Gives an error whose fix inserts the line | Line 1, column 1: a script starts with the ChartScript version it's written for; add `chartscript 1` as its first line |
| `chartscript 0` | Gives an error | Line 1, column 13: ChartScript versions start at 1; write `chartscript 1` |
| A version that isn't a whole number, such as `chartscript 1.0` | Gives an error | Line 1, column 13: the ChartScript version is a whole number; write `chartscript 1` |

When a script names an older version than the newest, the editor says so and offers to upgrade it,
but never upgrades it on its own. A script with a newer version keeps its text, so the workspace
still saves it and a newer app runs it. The `1` in the missing-line message
is the newest version the compiler supports. A script with no version line is still parsed with the
newest rules, so the language server reports its other errors too.

New scripts, the editor's templates and the AI start with the newest version.

**Upgrading** is a tool (#85) that rewrites a script from its version to the newest: it renames
names that became keywords or built-ins and rewrites syntax that changed. Where it can't keep the
script's behaviour, it says where. The user sees the change before it's saved. The new text is a
new script to the engine, so the node is replaced and starts again from its first bar (engine ADR
0008).

**Libraries.** Each file compiles under its own version. A script may use a library written for its
own version or an older one. A library for a newer version is an error, because its functions may
take or return things the older version can't describe. The message is: Line 3, column 5: the
library `"levels"` is written for ChartScript 3, and this script for ChartScript 2; upgrade this
script to use it.

### In the compiler

```rust
/// A ChartScript version: 1, 2, …
pub struct LanguageVersion(NonZeroU16);

impl LanguageVersion {
    pub const V1: Self;
    pub const NEWEST: Self;
}

/// Reads the version line without parsing the rest.
pub fn read_version(source: &str) -> Result<(LanguageVersion, Span), VersionError>;
```

A version too large for a `u16` counts as newer than the compiler's.

Each keyword and built-in has a `since` version and an optional `until`, the first version without
it. A changed rule is a variant of one `Change` enum, tagged with the version that brought it, and
the code asks `version.has(Change::X)`. Searching for `Change` finds every place where versions
differ.

### In the docs

LANGUAGE.md, GRAMMAR.md and BUILTINS.md describe the newest version. LANGUAGE.md §2 lists what each
version changed from the one before, which is enough to read an older script. A built-in added
after version 1 says which version added it.

## Consequences

- Every script has one more line. The examples in the docs, the corpus and the README now start with
  `chartscript 1`.
- A script copied anywhere keeps its version, and an older app tells its user to update instead of
  failing on whatever is new.
- Adding a built-in or a keyword no longer breaks saved scripts, so the language can grow.
- The compiler keeps every version's differences forever. Collecting changes into releases keeps
  their number down, and the `Change` enum keeps them in one place.
- The engine needs nothing new: the version is part of the script's text, which the host stores
  anyway.
