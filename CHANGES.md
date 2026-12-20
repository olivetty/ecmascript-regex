# What differs from Lumen's engine

The base is `crates/lumen/src/regex.rs` (and its three table files) of [Lumen](https://github.com/lucid-softworks/lumen)
at commit `8d5c43b5353e`, MIT. Each change below was found by comparing with Node, by test262 or by the fuzzer, not by
reading.

**Cut into files.** One file of Lumen's became thirteen of at most 458 lines (the pattern parser, the classes, the class
sets, the lowering, the matcher, the repeats, the entry points...), with the three generated tables kept whole.

**Left out**, as it only makes a match faster: the first-byte and literal-prefix scan, the all-ASCII matcher over bytes
(the only `unsafe`), the cache of the first match of a subject, and the recycled buffers in a `thread_local!`. The
matcher is the same for every subject.

**A budget that is total.** The budget is 20,000,000 instructions for one `exec`, and its end is an answer of its own,
`Exhausted`. Lumen counted 2,000,000 steps for each start position and read the end of the budget as "no match", so a
pattern that backtracks without end answered wrongly, and slowly.

**An iterative matcher** (`backtrack.rs`, `repeat.rs`, `run.rs`). Lumen called itself at each choice (an alternative, a
capture, a flag, a repeat's count) and counted frames, with a ceiling of 3,000; a subject of some thousands of units
in a repeated group used up the thread's stack. Here a choice is an entry of a stack on the heap (an alternative, a
greedy or lazy count, and the undo of a capture, a mark, a flag or a lookaround's captures). A failure pops entries,
undoing as it goes, until it finds a choice. The only recursion left is one frame for each open lookaround, which the
nesting bound limits. The stack holds at most 2^21 entries of 32 bytes (64 MiB, V8's own bound).

**Bounds on nesting and size**: 500 open groups, lookarounds and classes, 1 MiB of stack for the parse, and 500,000
nodes for the lowering, each copy of an unrolled repeat counting. Before, 100,000 `(` killed the process, and so did
`(?:(?:(?:a)+?)+?)+?` nested a hundred deep (a program of 2^100 instructions). A real pattern nests a dozen levels and
has a few hundred nodes.

**Four bugs of Lumen's engine**, found by comparing with Node (the first, the second and the fourth are reported:
[lucid-softworks/lumen#142](https://github.com/lucid-softworks/lumen/issues/142), checked on its `main`, `deb1932`; the
third shows only in a build with overflow checks):

- the captures that a positive lookahead or lookbehind made stayed when what followed it failed (`/(?=(a))b|a/` gave
  group 1 set);
- `^*`, `$+`, `\b{2}` and `\B?` were accepted (they are syntax errors, in Annex B too);
- a decimal escape of 20 digits or more overflowed a `usize` (found by the fuzzer);
- a count too big for a `usize`, `a{99999999999999999999}`, was read as 0, and a maximum as the minimum.

**Written so that the Rattle front end accepts it**: the table of tables of `\p{..}` as table numbers and a `match`, the
masks of `\d`, `\w`, `\s` as numbers, and one closure parameter typed.

**New here**: the subject (`ReText`: a subject of UTF-16 units, as elements), the entry points (`exec.rs`), the checks
(`check.rs`) and the comparison with Node (`tools/`).

The files `jstr.rs` (UTF-16 and the "smuggled" lone surrogates) and `guard.rs` (where the stack is) are small parts
that the engine needs, kept in this repository so that it stands alone.
