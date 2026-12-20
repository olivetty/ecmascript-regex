# ecmascript-regex: JavaScript regular expressions, built with Rattle

A JavaScript regular-expression engine in about 3,600 lines of Rust (plus the generated Unicode tables): no dependencies,
no `unsafe`. On **672,921 random patterns and subjects it gave the same answer as Node 26.7 (V8) in every case** (match
positions and captures, or a refusal; 30 cases are set aside where Node answers inside a surrogate pair, which the
specification never does). In the project this code was taken from, the regular-expression literals of 869 scripts from
50 real web pages (149,518 cases) and test262's `built-ins/RegExp` (530,948 cases) agreed with Node and test262 too, but
for 79 cases where V8 itself departs from test262.

It reads the syntax of ECMA-262 (named groups, lookahead and lookbehind, backreferences, inline modifiers, the `v` flag's
set operations, `\p{..}` from Unicode 17.0.0), reports the early errors that the language reports (the parser of a script
needs exactly that), and does not hang: a pattern that backtracks without end is answered `Exhausted` after a budget of
steps, a pattern that nests 100,000 groups is refused at once, and a subject of 5,000,000 elements is matched.
Rattle's compiler proves it memory-safe for any pattern and any subject (see "Built with Rattle").

Adapted from the engine of [Lumen](https://github.com/lucid-softworks/lumen) (MIT), cut into thirteen files, with an
iterative matcher and different limits: [CHANGES.md](CHANGES.md) lists what changed and why, including four bugs of
Lumen's found by the comparison with Node. It builds with cargo and with [Rattle](https://github.com/anthropics/rattle).

## Use

```rust
use ecmascript_regex::{Outcome, Regex};

let pattern: Vec<u16> = r"(?<year>\d{4})-(?<month>\d\d)".encode_utf16().collect();
let re = Regex::new(&pattern, "").expect("a valid pattern");

let subject: Vec<u16> = "released on 2026-12-20".encode_utf16().collect();
let text = re.text(&subject);

match re.exec(&text, text.elem_at_unit(0)) {
    Outcome::Match(groups) => {
        // groups[i] is Some((start, end)) in elements; text.unit_index(e) gives a UTF-16 offset
        let (a, b) = groups[1].unwrap();
        assert_eq!((text.unit_index(a), text.unit_index(b)), (12, 16));
    }
    Outcome::NoMatch => unreachable!(),
    Outcome::Exhausted => unreachable!("the step budget or the backtrack stack ran out: the answer is not known"),
}
```

`cargo run --example basic` runs a fuller version. `Regex::validate(pattern, flags)` only checks a pattern (what a script
parser needs for a regular-expression literal) and returns the message of the first early error. `exec` makes one match
from a start position and respects the `y` flag; keeping `lastIndex` is the caller's job.

## Build and test

```bash
cargo +nightly-2026-08-15 test --release
cargo +nightly-2026-08-15 test            # debug: it nests less deeply, see Limits
cargo +nightly-2026-08-15 run --release --example basic
```

Only that nightly was tried; the code uses no `#![feature]`, but a stable toolchain was not. With Rattle: clone it, put
`common --override_module=rattle=/path/to/rattle/rattle` in `user.bazelrc` (not in git), and run
`bazel build //:ecmascript_regex`. The comparison with Node (below) needs `node` and `python3`.

## Measured

| What | Against | Cases | Result |
|---|---|---|---|
| Random patterns (groups, named groups, backreferences, the four lookarounds, lazy and bounded repeats, classes, `\p{..}`, flags `imsuvy`) on random subjects with astral characters, seeds 11, 12 and 13 | Node 26.7.0 | 672,921 | 100,911 matches, 270,719 non-matches and 301,261 refusals, all the same; 30 set aside; **0 differences** |
| Unit cases whose answers the language fixes (each also run in Node when written), 8 hostile patterns, subjects of 100,000 and 5,000,000 elements | the language | `cargo test` | all pass, in the debug and the release profile |
| Regular-expression literals of 869 scripts from 50 real web pages | Node | 149,518 | 0 differences (measured earlier in the project this code was taken from, not run again here) |
| test262's `built-ins/RegExp` | test262 | 530,948 | the same but for 79 cases where V8 departs from what test262 says, such as `/[\q{a}]/iv.test("A")` (test262: true, V8: false); measured earlier, not run again here |
| cargo-fuzz with the address sanitizer | itself | 261,229 and 97,282 runs of 10 minutes after the last fix | no crash, no failed invariant (the first run found an overflow in a decimal escape of 20 digits or more, fixed; made on the copy of the project this code was taken from) |

Reproduce the first row:

```
cargo build --release --example lines
python3 -I tools/compare_with_node.py target/release/examples/lines /path/to/node fuzz --seed 11
```

`tools/compare_with_node.py` leaves out two kinds of case on purpose, because V8 departs from the specification there: a
match that starts or ends inside a surrogate pair under `u` or `v`, and the patterns of `KNOWN` (under `v` with `i`:
`[^`, `\p{`, `\q{`, `--`, `&&`; inline modifiers under `i`). In seeds 11 to 13 `KNOWN` left out 0 cases.

## What it reads

- The syntax of ECMA-262: groups, named groups (also the same name in different alternatives), backreferences,
  lookahead and lookbehind, lazy and bounded repeats, inline modifiers (`(?i:...)`), character classes and escapes.
- The flags `d g i m s u v y` (`u` and `v` together are refused, as in the language).
- `\p{...}` and `\P{...}` from the Unicode 17.0.0 character database, case folding for `i`, and for `v` the class set
  operations (`--`, `&&`, `\q{...}`) and the properties of strings such as `\p{RGI_Emoji}`.
- Subjects and patterns are UTF-16 code units, as in the language: without `u` or `v` an element is a code unit,
  with them a code point.

## Limits

A hostile pattern or subject is refused or given up on, never a crash or a stall; these are the bounds.

| Limit | Value |
|---|---|
| Groups, lookarounds and classes open at once | 500 in an optimized build (measured: 499 nest, 500 do not). The parse also has a stack budget in bytes, and an unoptimized build has larger frames: there the deepest nesting that still matches is 105 |
| A counted repeat `{n,m}` of a group or of more than one element | 1,000. So `(?:ab){1001}` is refused with "repetition count too large" although the language accepts it (V8 does); this is a false error for a valid pattern, and `validate` gives it too. A repeat of one element, `a{1001}`, has no such limit |
| Nodes after unrolling repeats | 500,000 (`(?:(?:ab){1000}){1000}` is refused; V8 accepts it) |
| Stack of the pattern parser | 1 MiB |
| Instructions run by one `exec` | 20,000,000 |
| The backtrack stack | 2^21 entries of 32 bytes (64 MiB, as V8's) |


The matcher keeps its choices on the heap, so a repeated group does not use a Rust stack frame for each iteration. A group
repeat such as `(a|b)*c` is answered up to 300,000 repeats and `(?:a|b)+c` up to 1,000,000 (measured in this repository: a
match at 300,000 and `Exhausted` at 350,000 for the first, a match at 1,000,000 and `Exhausted` at 1,100,000 for the
second); beyond that the answer is `Exhausted`, where V8 reaches farther.

- A backtracking matcher can be given a pattern that takes exponential time; this one gives up (`Exhausted`) after
  20,000,000 instructions. V8 answers some such patterns because it analyses the pattern first (`[\b]^`); this engine tries
  the impossible branch and may give up where V8 answers. In 898,000 random cases of the project this code was taken from,
  3 were such.
- Where V8 departs from the specification (the cases above) this engine follows the specification, so on those it does not
  agree with Node.
- Speed was not measured. There is one matcher for every subject: Lumen's first-byte and literal-prefix scans, its
  all-ASCII matcher and its caches were left out.
- `\p{...}` follows Unicode 17.0.0; the case-folding table was generated by Lumen from Python's `casefold` (Unicode 16),
  and the RGI emoji sequences from test262's fixtures, which mirror the Unicode emoji data files. The scripts that generated
  the tables are Lumen's and are not in this repository.
- A pattern that holds, as a literal character, one of U+10F800 to U+10FFFF (private use, plane 16) under `u` or `v` is read
  as a lone surrogate: this code, like Lumen's, holds lone surrogates in UTF-8 as characters of that range (`jstr.rs`).
  Written as an escape, `/\u{10F800}/u` works; Node reads the literal character the other way.
- `Regex::source` is the pattern as text, with lone surrogates lost (`from_utf16_lossy`).
- Only `nightly-2026-08-15` was tried. The code uses no `#![feature]`.

## Built with Rattle

[Rattle](https://github.com/anthropics/rattle) is a Rust dialect whose compiler proves memory safety. This code was
adapted from Lumen and is used as a test of it. It is plain `.rs`, so what Rattle proves is memory safety, and every `+`,
index and cast is a run-time check; no contracts are written for it, so nothing beyond memory safety is proved.
`MODULE.bazel` and `BUILD.bazel` build it with Rattle (see "Build and test").

Measured for this repository on 2026-12-20, with Rattle at commit `3237c1496` and its compiler whose SHA-256 is
`f33002fbf311d44a0c1d4df229dbcbed5bdb06e401a992fb12f615fdc35747e0`: `bazel build //:ecmascript_regex` finished without error in 87 s on one
machine (that includes proving Rattle's own standard library, which is built first), and wrote the crate's `.theorem`, not
an `.unproved` file. That is a build of a library: **no program built by Rattle from this code was run here**, so the
comparisons with Node in this repository are those of the cargo build.

Getting the engine through Rattle's front end took three changes, made in the project this code was taken from: the table
of tables of `\p{..}` written as table numbers and a `match` (a static that holds another static needs `const_eval`), the
masks of `\d`, `\w` and `\s` written as numbers (a `const fn` call needs it too), and one closure parameter typed. The
"Measured earlier" comparisons with Node above were run there with Rattle's build as well as with cargo's, and gave the
same answers.

## Origin and licence

The pattern parser, the class sets, the lowering and the Unicode tables come from Lumen (`crates/lumen/src/regex.rs`,
`unicode_props.rs`, `regex_fold.rs`, `regex_emoji.rs` at commit `8d5c43b5353e`), Copyright (c) 2026 Lucid Softworks
limited, under the MIT licence: its text is in [LICENSE-LUMEN](LICENSE-LUMEN). The changes and the new files are
MIT ([LICENSE](LICENSE)).

The design of the matcher follows the backtracking program of V8's Irregexp, QuickJS's `libregexp.c` and the
[`regress`](https://github.com/ridiculousfish/regress) crate; the bounds follow V8's (`kMaximumStackSize` in
`regexp-stack.h`). The Unicode data is under the [Unicode licence](https://www.unicode.org/license.txt).
