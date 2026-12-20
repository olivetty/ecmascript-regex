// Copyright 2026 olivetty (https://github.com/olivetty)
// SPDX-License-Identifier: MIT
//
// Adapted from lucid-softworks/lumen, crates/lumen/src/regex.rs at 8d5c43b5353e (MIT, Copyright (c) 2026 Lucid
// Softworks limited; the licence is LICENSE-LUMEN). The engine is Lumen's, cut into files; the subject and the entry points are new.

//! Regular expressions, as JavaScript's `RegExp` has them: the pattern parser (which is also what reports the early errors
//! of a regular-expression literal), the lowering to a flat program, and a backtracking matcher
//! with a budget of steps, so that a pattern that backtracks without end gives up instead of hanging.
//!
//! The pattern and the subject are UTF-16 code units, as the language has them: with the `u` or `v` flag the engine
//! matches over code points (a pair is one element), without them over units. A lone surrogate in a pattern is carried as
//! a "smuggled" private-use character (see `jstr.rs`), so that every element of a pattern is a `char`.

#[doc(hidden)]
pub mod check;
mod backtrack;
mod charclass;
mod classes;
mod classset;
mod compile;
mod emoji_tables;
mod escapes;
mod exec;
mod fold_tables;
mod guard;
mod jstr;
mod matcher;
mod parse;
mod props_tables;
mod repeat;
mod run;
mod text;

use backtrack::*;
use charclass::*;
use classset::*;
use compile::*;
use matcher::*;
use parse::*;
use text::*;

use std::rc::Rc;

pub use exec::{Outcome, Regex};
pub use text::ReText;

/// Most that a counted repeat `{n,m}` may ask for: the program holds a copy of the body for each, so this bounds its size.
const MAX_REPEAT: usize = 1000;
/// The most groups, lookarounds and classes that a pattern may have open at once. Real patterns nest a dozen.
const MAX_NESTING: u32 = 500;
/// How far the stack may grow while a pattern is parsed, in bytes.
const PARSE_STACK_BUDGET: usize = 1 << 20;
/// How many instructions one `exec` may run, over all its start positions, before it gives up (`Outcome::Exhausted`).
const STEP_LIMIT: u64 = 20_000_000;

// ---------------------------------------------------------------------------------------------
// AST
// ---------------------------------------------------------------------------------------------

#[derive(Clone)]
enum Node {
    Empty,
    Char(u32),
    Any,
    Class(CharClass),
    Concat(Vec<Node>),
    Alt(Vec<Node>),
    Group(Option<usize>, Box<Node>),
    Repeat(Box<Node>, usize, Option<usize>, bool),
    Start,
    End,
    WordB(bool),
    Backref(usize),
    /// `\k<name>` — resolved to a group index after the whole pattern is parsed.
    NamedBackref(String),
    /// `\k<name>` naming several duplicate groups — matches via whichever of them captured.
    BackrefAlt(Vec<usize>),
    Look(bool, Box<Node>),
    /// `(?<=…)` / `(?<!…)` lookbehind: assert the body matches text *ending* at the current position.
    LookBehind(bool, Box<Node>),
    /// `(?ims-ims:…)` inline-modifier group: `(add, remove)` flag deltas over `(i, m, s)`.
    Modifier {
        add: (bool, bool, bool),
        remove: (bool, bool, bool),
        inner: Box<Node>,
    },
}

struct Parser {
    chars: Vec<char>,
    /// Total capturing groups in the whole pattern (prescanned): Annex B decides decimal escapes
    /// (backreference vs legacy octal) against this count.
    total_groups: usize,
    pos: usize,
    ngroups: usize,
    names: Vec<(String, usize)>,
    /// `u` or `v` flag: enables Unicode mode (notably `\p{…}` property escapes).
    unicode: bool,
    /// The `v` flag: classes are ClassSetExpressions (nested classes, `&&`, `--`, `\q{}`).
    unicode_sets: bool,
    /// The active i flag, including inline modifiers, for v-mode set arithmetic.
    ignore_case: bool,
    /// Whether `\k` is a named back-reference here: true in Unicode mode, or when the pattern
    /// contains a named group (`(?<name>…)`). Otherwise `\k` is the literal character `k` (Annex B).
    named_mode: bool,
    /// `\k<name>` references collected during parsing, validated against `names` afterwards.
    name_refs: Vec<String>,
    /// Where the stack was when the parse began, and how many groups, lookarounds and classes are open now: the two
    /// bounds in `parse.rs` (`enter`), so that a pattern that nests a million `(` is refused, not a stack overflow.
    stack_base: usize,
    nesting: u32,
}
