// Copyright 2026 olivetty (https://github.com/olivetty)
// SPDX-License-Identifier: MIT
//
// Adapted from lucid-softworks/lumen, crates/lumen/src/regex.rs at 8d5c43b5353e (MIT, Copyright (c) 2026 Lucid
// Softworks limited; the licence is LICENSE-LUMEN). Moved here from regex.rs; changes are listed in
// CHANGES.md.

//! The program: the instructions, and the lowering of the pattern tree to them.

use super::*;

#[derive(Clone)]
pub(crate) enum Inst {
    Char(u32),
    Any,
    Class(Rc<CharClass>),
    Save(usize),
    Split(usize, usize),
    Jmp(usize),
    Match,
    AssertStart,
    AssertEnd,
    WordBoundary(bool),
    Backref(usize),
    /// `\k<name>` where the name is shared by several groups: matches via whichever captured.
    BackrefAlt(Rc<Vec<usize>>),
    /// Reset capture slots for groups `lo..=hi` at the start of a quantifier iteration.
    ClearCaps(usize, usize),
    Look {
        negate: bool,
        prog: Rc<Vec<Inst>>,
    },
    /// `(?<=…)` / `(?<!…)`: the body must match text ending at the current position.
    LookBehind {
        negate: bool,
        prog: Rc<Vec<Inst>>,
    },
    /// A repeated single-character matcher (`a*`, `\w+`, `.{2,5}`, `\p{L}+`). Consumed iteratively so
    /// a long run doesn't recurse once per character (which overflows the backtracking depth limit).
    Many {
        rep: Rep,
        min: usize,
        max: Option<usize>,
        greedy: bool,
    },
    /// `(?ims-ims:…)` inline modifiers: push a new `(icase, multiline, dotall)` flag set for the
    /// group body (`Some` = add/remove, `None` = inherit), then `PopFlags` restores it.
    PushFlags(Option<bool>, Option<bool>, Option<bool>),
    PopFlags,
    /// RepeatMatcher's empty-iteration rule: `SetMark` records the position entering an optional
    /// quantifier iteration; `CheckProgress` FAILS (forcing backtracking into the body or out of
    /// the loop) when the iteration consumed nothing.
    SetMark(usize),
    CheckProgress(usize),
}

/// A single-codepoint matcher, for the `Inst::Many` fast path.
#[derive(Clone)]
pub(crate) enum Rep {
    Char(u32),
    Any,
    Class(Rc<CharClass>),
}

/// What lowering counts across the whole pattern, sub-programs included.
pub(crate) struct Lowering {
    /// The ids given to loops so far (`SetMark` / `CheckProgress`).
    pub(crate) marks: usize,
    /// Nodes lowered so far, each copy of an unrolled repeat counting again: the work, and so the size of the program.
    pub(crate) work: usize,
}

/// The most nodes that lowering may visit: `(?:(?:ab){1000}){1000}` would make a million, a few more levels would make
/// the program too big for memory, so a pattern past this is refused ("too large", as V8 says). `\p{RGI_Emoji}` needs
/// about 40,000.
pub(crate) const MAX_WORK: usize = 500_000;

pub(crate) fn compile(node: &Node, prog: &mut Vec<Inst>, nmarks: &mut Lowering) -> Result<(), String> {
    nmarks.work += 1;
    if nmarks.work > MAX_WORK {
        return Err("regular expression is too large".into());
    }
    match node {
        Node::Empty => {}
        Node::Char(c) => prog.push(Inst::Char(*c)),
        Node::Any => prog.push(Inst::Any),
        Node::Class(cc) => prog.push(Inst::Class(Rc::new(compile_class(cc)))),
        Node::Start => prog.push(Inst::AssertStart),
        Node::End => prog.push(Inst::AssertEnd),
        Node::WordB(b) => prog.push(Inst::WordBoundary(*b)),
        Node::Backref(n) => prog.push(Inst::Backref(*n)),
        Node::BackrefAlt(v) => prog.push(Inst::BackrefAlt(Rc::new(v.clone()))),
        // Resolved to `Backref` before compile; treat any stray one as group 0 (never matches).
        Node::NamedBackref(_) => prog.push(Inst::Backref(0)),
        Node::Modifier { add, remove, inner } => {
            let opt = |a: bool, r: bool| {
                if a {
                    Some(true)
                } else if r {
                    Some(false)
                } else {
                    None
                }
            };
            prog.push(Inst::PushFlags(
                opt(add.0, remove.0),
                opt(add.1, remove.1),
                opt(add.2, remove.2),
            ));
            compile(inner, prog, nmarks)?;
            prog.push(Inst::PopFlags);
        }
        Node::Concat(v) => {
            for n in v {
                compile(n, prog, nmarks)?;
            }
        }
        Node::Alt(v) => {
            let mut jmp_ends = Vec::new();
            for (i, alt) in v.iter().enumerate() {
                if i < v.len() - 1 {
                    let sp = prog.len();
                    prog.push(Inst::Split(0, 0));
                    let a_start = prog.len();
                    compile(alt, prog, nmarks)?;
                    jmp_ends.push(prog.len());
                    prog.push(Inst::Jmp(0));
                    let next = prog.len();
                    prog[sp] = Inst::Split(a_start, next);
                } else {
                    compile(alt, prog, nmarks)?;
                }
            }
            let end = prog.len();
            for j in jmp_ends {
                prog[j] = Inst::Jmp(end);
            }
        }
        Node::Group(idx, inner) => {
            if let Some(i) = idx {
                prog.push(Inst::Save(2 * i));
            }
            compile(inner, prog, nmarks)?;
            if let Some(i) = idx {
                prog.push(Inst::Save(2 * i + 1));
            }
        }
        Node::Look(negate, inner) => {
            let mut sub = Vec::new();
            compile(inner, &mut sub, nmarks)?;
            sub.push(Inst::Match);
            prog.push(Inst::Look {
                negate: *negate,
                prog: Rc::new(sub),
            });
        }
        Node::LookBehind(negate, inner) => {
            // The body is compiled from the REVERSED AST and executed right-to-left.
            let mut sub = Vec::new();
            compile(&reverse_node(inner), &mut sub, nmarks)?;
            sub.push(Inst::Match);
            prog.push(Inst::LookBehind {
                negate: *negate,
                prog: Rc::new(sub),
            });
        }
        Node::Repeat(inner, min, max, greedy) => {
            compile_repeat(inner, *min, *max, *greedy, prog, nmarks)?
        }
    }
    Ok(())
}

pub(crate) fn compile_repeat(
    inner: &Node,
    min: usize,
    max: Option<usize>,
    greedy: bool,
    prog: &mut Vec<Inst>,
    nmarks: &mut Lowering,
) -> Result<(), String> {
    // Fast path: a repeated single-character atom consumes iteratively (no per-character
    // recursion), so arbitrarily large counts (up to 2^53-1) cost nothing to compile.
    if let Some(rep) = single_char_rep(inner) {
        prog.push(Inst::Many {
            rep,
            min,
            max,
            greedy,
        });
        return Ok(());
    }
    // The general path unrolls `min` copies, so bound it to keep compiled programs small.
    if min > MAX_REPEAT || max.map(|m| m > MAX_REPEAT).unwrap_or(false) {
        return Err("repetition count too large".into());
    }
    // RepeatMatcher clears the captures inside the atom at the start of every iteration.
    let span = cap_span(inner);
    let body_with_clear = |prog: &mut Vec<Inst>, nmarks: &mut Lowering| -> Result<(), String> {
        if let Some((lo, hi)) = span {
            prog.push(Inst::ClearCaps(lo, hi));
        }
        compile(inner, prog, nmarks)
    };
    for _ in 0..min {
        body_with_clear(prog, nmarks)?;
    }
    // Optional iterations enforce the RepeatMatcher empty-iteration rule: an iteration that
    // consumes nothing fails, backtracking into the body's other alternatives or out of the loop.
    // Mark ids are globally unique across the whole pattern (nested sub-programs included).
    pub(crate) fn next_mark(nmarks: &mut Lowering) -> usize {
        let id = nmarks.marks;
        nmarks.marks += 1;
        id
    }
    match max {
        None => {
            // Greedy: L1: Split(body, end); body; Jmp(L1); end.
            let id = next_mark(nmarks);
            let l1 = prog.len();
            let sp = prog.len();
            prog.push(Inst::Split(0, 0));
            let body = prog.len();
            prog.push(Inst::SetMark(id));
            body_with_clear(prog, nmarks)?;
            prog.push(Inst::CheckProgress(id));
            prog.push(Inst::Jmp(l1));
            let end = prog.len();
            prog[sp] = if greedy {
                Inst::Split(body, end)
            } else {
                Inst::Split(end, body)
            };
        }
        Some(m) => {
            // A consuming prefix proves progress on success. Omitting the
            // mark also exposes literal choices to the matcher.
            fn consumes(node: &Node) -> bool {
                match node {
                    Node::Char(_) | Node::Class(_) | Node::Any => true,
                    Node::Group(_, inner) => consumes(inner),
                    Node::Concat(nodes) => nodes.first().is_some_and(consumes),
                    _ => false,
                }
            }
            let needs_mark = !consumes(inner);
            let extra = m.saturating_sub(min);
            let mut splits = Vec::new();
            for _ in 0..extra {
                let id = needs_mark.then(|| next_mark(nmarks));
                let sp = prog.len();
                prog.push(Inst::Split(0, 0));
                let body = prog.len();
                splits.push((sp, body));
                if let Some(id) = id {
                    prog.push(Inst::SetMark(id));
                }
                body_with_clear(prog, nmarks)?;
                if let Some(id) = id {
                    prog.push(Inst::CheckProgress(id));
                }
            }
            let end = prog.len();
            for (sp, body) in splits {
                prog[sp] = if greedy {
                    Inst::Split(body, end)
                } else {
                    Inst::Split(end, body)
                };
            }
        }
    }
    Ok(())
}

/// The AST with every concatenation reversed, so a forward compile of the result consumed
/// right-to-left implements backwards matching. Alternative ORDER is preserved; nested
/// lookarounds keep their own orientation (their compile handles direction independently).
pub(crate) fn reverse_node(node: &Node) -> Node {
    match node {
        Node::Concat(v) => Node::Concat(v.iter().rev().map(reverse_node).collect()),
        Node::Alt(v) => Node::Alt(v.iter().map(reverse_node).collect()),
        Node::Group(idx, inner) => Node::Group(*idx, Box::new(reverse_node(inner))),
        Node::Repeat(inner, min, max, greedy) => {
            Node::Repeat(Box::new(reverse_node(inner)), *min, *max, *greedy)
        }
        Node::Modifier { add, remove, inner } => Node::Modifier {
            add: *add,
            remove: *remove,
            inner: Box::new(reverse_node(inner)),
        },
        other => other.clone(),
    }
}

/// If `node` matches exactly one code point, return it as a `Rep` (for the `Inst::Many` fast path).
pub(crate) fn single_char_rep(node: &Node) -> Option<Rep> {
    match node {
        Node::Char(c) => Some(Rep::Char(*c)),
        Node::Any => Some(Rep::Any),
        Node::Class(cc) => Some(Rep::Class(Rc::new(compile_class(cc)))),
        _ => None,
    }
}
