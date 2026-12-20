# ecmascript-regex: JavaScript regular expressions, built with Rattle

JavaScript's regular expressions in Rust, as a library: a pattern parser that reports the early errors the language
reports, and a backtracking matcher over UTF-16 text. A pattern that backtracks without end does not hang: the matcher has a budget of steps,
and when it is spent the answer is `Exhausted`, which is not the same as "no match".

It is an adaptation of the regular-expression engine of [Lumen](https://github.com/lucid-softworks/lumen) (MIT), cut into
files, with a different matcher and a different set of limits. [CHANGES.md](CHANGES.md) lists what was changed and why. It builds with cargo and with [Rattle](https://github.com/anthropics/rattle), whose compiler proves it memory safe (see "Built with Rattle").

## What it reads

- The syntax of ECMA-262: groups, named groups (also the same name in different alternatives), backreferences,
  lookahead and lookbehind, lazy and bounded repeats, inline modifiers (`(?i:...)`), character classes and escapes.
- The flags `d g i m s u v y` (`u` and `v` together are refused, as in the language).
- `\p{...}` and `\P{...}` from the Unicode 17.0.0 character database, case folding for `i`, and for `v` the class set
  operations (`--`, `&&`, `\q{...}`) and the properties of strings such as `\p{RGI_Emoji}`.
- Subjects and patterns are UTF-16 code units, as in the language: without `u` or `v` an element is a code unit,
  with them a code point.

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

## Limits

These are set so that a hostile pattern or subject is refused or given up on, never a crash or a stall.

| Limit | Value |
|---|---|
| Groups, lookarounds and classes open at once | 500 in an optimized build (measured: 499 nest, 500 do not). The parse also has a stack budget in bytes, and an unoptimized build has larger frames: there the deepest nesting that still matches is 105 |
| A counted repeat `{n,m}` of a group or of more than one element | 1,000. So `(?:ab){1001}` is refused with "repetition count too large" although the language accepts it (V8 does); this is a false error for a valid pattern, and `validate` gives it too. A repeat of one element, `a{1001}`, has no such limit |
| Nodes after unrolling repeats | 500,000 (`(?:(?:ab){1000}){1000}` is refused; V8 accepts it) |
| Stack of the pattern parser | 1 MiB |
| Instructions run by one `exec` | 20,000,000 |
| The backtrack stack | 2^21 entries of 32 bytes (64 MiB, as V8's) |

The matcher keeps its choices on the heap, so a repeated group does not use a Rust stack frame for each iteration.
A group repeat such as `(a|b)*c` is answered up to 300,000 repeats and `(?:a|b)+c` up to 1,000,000 (measured in the
project this code was taken from, see below; a check of this repository found the same thresholds: a match at 300,000 and
`Exhausted` at 350,000 for the first, a match at 1,000,000 and `Exhausted` at 1,100,000 for the second); beyond that the
answer is `Exhausted`. V8 reaches farther on these.

## What is checked

- `cargo test`: 61 cases whose answers the language fixes (each was also run in Node when written), 8 hostile
  patterns (100,000 nested groups and the like: refused at once), and subjects of 100,000 and 5,000,000 elements.
- Against Node 26.7.0 (V8), run for this repository with `tools/compare_with_node.py`: three seeds (11, 12 and 13) of random patterns
  (groups, named groups, backreferences, the four lookarounds, lazy and bounded repeats, classes, `\p{..}`, flags
  `imsuvy`) on random subjects with astral characters: **672,921 cases; 672,891 gave the same answer and 30 were left out, none differed**. The answers were 100,911
  matches, 270,719 non-matches and 301,261 errors (both refuse the pattern), and the 30 cases left out are those where Node answers
  at a position inside a surrogate pair under `u` or `v`, where the specification never does.
  ```
  cargo build --release --example lines
  python3 -I tools/compare_with_node.py target/release/examples/lines /path/to/node fuzz --seed 11
  ```
- Measured earlier, in the project this code was taken from, with the same engine code and not run again here: the
  regular-expression literals of 869 scripts from 50 real web pages (149,518 cases, no difference from Node), and
  test262's `built-ins/RegExp` (530,948 cases: the same except 79, all of them where V8 departs from what test262
  says, for example `/[\q{a}]/iv.test("A")`, which test262 says is true and V8 false). Those runs read the literals
  with that project's script parser, which is not part of this repository, and its comparison tool left those 79
  out by name. The tool of this repository does not have that list but a broader filter (`KNOWN` in
  `tools/compare_with_node.py`: with `v` and `i`, patterns that use `[^`, `\p{`, `\q{`, `--` or `&&`, and inline modifiers
  under `i`); it left out 0 cases in seeds 11 to 13. Four seeds of about 224,000 random cases (898,000)
  there gave 3 cases where this engine answered `Exhausted` and Node answered: patterns that backtrack exponentially
  (one needs 3.9 billion steps, and V8 took 14.8 s on it; another V8 answers in 2 ms by dropping the impossible branch
  of `[\b]^` when it compiles the pattern).
- cargo-fuzz, with the address sanitizer, found an overflow in a decimal escape of 20 digits or more in 18,000 runs
  (fixed; the fuzz target is not in this repository). After the fix, two more runs of 10 minutes (261,229 and 97,282 runs)
  found nothing. These runs were made on the copy of the project this code was taken from.

## What it is not

- Not tuned for speed. Lumen's first-byte and literal-prefix scans, its all-ASCII matcher and its caches were left
  out, so that there is one matcher for every subject. No speed figures are given here.
- A backtracking matcher can be given a pattern that takes exponential time; this one gives up (`Exhausted`) after
  20,000,000 instructions. V8 answers some such patterns because it analyses the pattern first (for example
  `[\b]^`); this engine tries the impossible branch and may give up where V8 answers.
- It follows the specification where V8 departs from it (the cases above), so on those it will not agree with Node.
- `\p{...}` follows Unicode 17.0.0; the case-folding table was generated by Lumen from Python's `casefold` (Unicode 16),
  and the RGI emoji sequences from test262's fixtures, which mirror the Unicode emoji data files. The scripts that
  generated the tables are Lumen's and are not in this repository.
- A pattern that holds, as a literal character, one of U+10F800 to U+10FFFF (private-use characters of plane 16) under `u`
  or `v` is read as a lone surrogate: this code, like Lumen's, holds lone surrogates in UTF-8 as characters of that range
  (`jstr.rs`). `/\u{10F800}/u` written as an escape works; node reads the literal character the other way. Rare, and wrong.
- `Regex::source` is the pattern as text, with lone surrogates lost (`from_utf16_lossy`).
- Tested with `nightly-2026-08-15`; the code uses no `#![feature]`, but it has not been built with a stable toolchain.
  There is no `unsafe` in it.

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
