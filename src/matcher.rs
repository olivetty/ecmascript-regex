// Copyright 2026 olivetty (https://github.com/olivetty)
// SPDX-License-Identifier: MIT
//
// Adapted from lucid-softworks/lumen, crates/lumen/src/regex.rs at 8d5c43b5353e (MIT, Copyright (c) 2026 Lucid
// Softworks limited; the licence is LICENSE-LUMEN). Moved here from regex.rs; changes are listed in
// CHANGES.md.

//! The backtracking matcher: its state, the subject as elements, and the per-element tests.

use super::*;

/// How far the Rust stack may grow below the function that began the match, in bytes (see `guard.rs`). Since the matcher keeps its choices on the heap (backtrack.rs), the stack grows only by one
/// frame for each lookaround that is open, and the pattern's nesting bounds that; the check is for the safety of the
/// bound, not for the subject. Lumen recursed at each choice and counted frames, with a ceiling of 3,000.
pub(crate) const STACK_BUDGET: usize = 2 << 20;

/// The matcher's view of a subject: element `i` as a code point or code unit.
pub trait ReInput: Copy {
    fn len(&self) -> usize;
    fn at(&self, i: usize) -> u32;
}

impl ReInput for &[u32] {
    #[inline(always)]
    fn len(&self) -> usize {
        <[u32]>::len(self)
    }
    #[inline(always)]
    fn at(&self, i: usize) -> u32 {
        self[i]
    }
}

pub(crate) struct Matcher<I: ReInput> {
    pub(crate) input: I,
    pub(crate) caps: Vec<Option<usize>>,
    pub(crate) marks: Vec<Option<usize>>,
    pub(crate) steps: u64,
    /// The choices and the undo records, newest last (backtrack.rs).
    pub(crate) bt: Vec<Bt>,
    /// An address on the stack where the match began (see `STACK_BUDGET`).
    pub(crate) stack_base: usize,
    /// Set when the step budget, the backtrack stack or the stack's budget ran out: every `run` then fails at once, so that no alternative
    /// of lower priority can win over the one that was cut short.
    pub(crate) exhausted: bool,
    /// Matching direction: a lookbehind body (compiled from the reversed AST) consumes leftward.
    pub(crate) back: bool,
    /// `(icase, multiline, dotall)` stack — the base flags, plus an entry per active `(?ims-ims:…)`
    /// inline-modifier group. Reads use the top; the group's Push/Pop instructions undo on backtrack.
    pub(crate) flags: Vec<(bool, bool, bool)>,
    /// Unicode mode (`u`/`v`): case-insensitive matching uses full case folding instead of the
    /// legacy Canonicalize (simple uppercase, never folding non-ASCII to ASCII).
    pub(crate) unicode: bool,
}

impl<I: ReInput> Matcher<I> {
    #[inline(always)]
    pub(crate) fn icase(&self) -> bool {
        self.flags.last().unwrap().0
    }
    #[inline(always)]
    pub(crate) fn multiline(&self) -> bool {
        self.flags.last().unwrap().1
    }
    #[inline(always)]
    pub(crate) fn dotall(&self) -> bool {
        self.flags.last().unwrap().2
    }
    /// Compare two subject/pattern code points under the active case rules.
    #[inline(always)]
    pub(crate) fn eqc_uu(&self, a: u32, b: u32) -> bool {
        if a == b {
            return true;
        }
        if self.icase() {
            let (ca, cb) = match (char::from_u32(a), char::from_u32(b)) {
                (Some(x), Some(y)) => (x, y),
                _ => return false, // lone surrogates have no case
            };
            if self.unicode {
                // Full case folding via the generated orbit table (ſ≡s, ΐ≡ΐ, K≡k, ...).
                return fold_canon(ca as u32) == fold_canon(cb as u32);
            }
            return canonicalize_legacy(ca) == canonicalize_legacy(cb);
        }
        false
    }

    /// The next element to consume and the position after it, honouring the match direction.
    #[inline(always)]
    pub(crate) fn step(&self, pos: usize) -> Option<(u32, usize)> {
        if self.back {
            if pos > 0 {
                Some((self.input.at(pos - 1), pos - 1))
            } else {
                None
            }
        } else if pos < self.input.len() {
            Some((self.input.at(pos), pos + 1))
        } else {
            None
        }
    }

    #[inline(always)]
    pub(crate) fn rep_matches(&self, rep: &Rep, c: u32) -> bool {
        match rep {
            Rep::Char(ch) => self.eqc_uu(c, *ch),
            Rep::Any => self.dotall() || !is_line_terminator_u32(c),
            Rep::Class(cc) => cc.matches(c, self.icase(), self.unicode),
        }
    }

    /// Conservative viability test for the continuation at `pc` and `pos`.
    ///
    /// `Some(false)` proves that its first consuming instruction cannot match here; `Some(true)`
    /// is only a possible match, and `None` means stateful bytecode prevented a proof. Lazy
    /// quantifiers use this to skip impossible retry positions without changing match order.
    pub(crate) fn continuation_viable(
        &self,
        prog: &[Inst],
        mut pc: usize,
        pos: usize,
        mut budget: usize,
        mut tainted_groups: u128,
    ) -> Option<bool> {
        while budget > 0 {
            budget -= 1;
            match &prog[pc] {
                Inst::Char(expected) => {
                    return Some(
                        self.step(pos)
                            .is_some_and(|(found, _)| self.eqc_uu(found, *expected)),
                    );
                }
                Inst::Any => {
                    return Some(self.step(pos).is_some_and(|(found, _)| {
                        self.dotall() || !is_line_terminator_u32(found)
                    }));
                }
                Inst::Class(class) => {
                    return Some(self.step(pos).is_some_and(|(found, _)| {
                        class.matches(found, self.icase(), self.unicode)
                    }));
                }
                Inst::Many { rep, min, .. } => {
                    let matches_here = self
                        .step(pos)
                        .is_some_and(|(found, _)| self.rep_matches(rep, found));
                    if *min > 0 || matches_here {
                        return Some(matches_here);
                    }
                    pc += 1;
                }
                Inst::Backref(group) => {
                    let group = *group;
                    if group >= 128 || tainted_groups & (1u128 << group) != 0 {
                        return None;
                    }
                    if group == 0 || 2 * group + 1 >= self.caps.len() {
                        pc += 1;
                        continue;
                    }
                    match (self.caps[2 * group], self.caps[2 * group + 1]) {
                        (Some(a), Some(b)) if a != b => {
                            let first =
                                self.input
                                    .at(if self.back { a.max(b) - 1 } else { a.min(b) });
                            return Some(
                                self.step(pos)
                                    .is_some_and(|(found, _)| self.eqc_uu(found, first)),
                            );
                        }
                        _ => {
                            pc += 1; // an empty or unset backreference consumes nothing
                        }
                    }
                }
                Inst::BackrefAlt(groups) => {
                    if groups
                        .iter()
                        .any(|&group| group >= 128 || tainted_groups & (1u128 << group) != 0)
                    {
                        return None;
                    }
                    let captured = groups.iter().copied().find_map(|group| {
                        match (self.caps[2 * group], self.caps[2 * group + 1]) {
                            (Some(a), Some(b)) => Some((a.min(b), a.max(b))),
                            _ => None,
                        }
                    });
                    match captured {
                        Some((a, b)) if a != b => {
                            let first = self.input.at(if self.back { b - 1 } else { a });
                            return Some(
                                self.step(pos)
                                    .is_some_and(|(found, _)| self.eqc_uu(found, first)),
                            );
                        }
                        _ => pc += 1,
                    }
                }
                Inst::AssertStart => {
                    if pos != 0
                        && !(self.multiline() && is_line_terminator_u32(self.input.at(pos - 1)))
                    {
                        return Some(false);
                    }
                    pc += 1;
                }
                Inst::AssertEnd => {
                    if pos != self.input.len()
                        && !(self.multiline() && is_line_terminator_u32(self.input.at(pos)))
                    {
                        return Some(false);
                    }
                    pc += 1;
                }
                Inst::WordBoundary(want) => {
                    let before =
                        pos > 0 && is_word_ic(self.input.at(pos - 1), self.icase(), self.unicode);
                    let after = pos < self.input.len()
                        && is_word_ic(self.input.at(pos), self.icase(), self.unicode);
                    if (before != after) != *want {
                        return Some(false);
                    }
                    pc += 1;
                }
                Inst::Jmp(target) => pc = *target,
                Inst::Split(a, b) => {
                    let left = self.continuation_viable(prog, *a, pos, budget, tainted_groups);
                    let right = self.continuation_viable(prog, *b, pos, budget, tainted_groups);
                    return match (left, right) {
                        (Some(false), Some(false)) => Some(false),
                        (Some(true), _) | (_, Some(true)) => Some(true),
                        _ => None,
                    };
                }
                Inst::Match => return Some(true),
                // Capture writes do not themselves consume input. Keep walking, but remember
                // which groups have changed so a following backreference never consults stale
                // state. This is especially valuable for `.*?\k` continuations: the compiler's
                // group-end Save no longer hides the backreference's first-character filter.
                Inst::Save(slot) => {
                    let group = *slot / 2;
                    if group >= 128 {
                        return None;
                    }
                    tainted_groups |= 1u128 << group;
                    pc += 1;
                }
                Inst::ClearCaps(lo, hi) => {
                    if *hi >= 128 {
                        return None;
                    }
                    for group in *lo..=*hi {
                        tainted_groups |= 1u128 << group;
                    }
                    pc += 1;
                }
                Inst::SetMark(_) => pc += 1,
                // These affect the next predicate or can branch on mutable state.
                Inst::Look { .. }
                | Inst::LookBehind { .. }
                | Inst::PushFlags(..)
                | Inst::PopFlags
                | Inst::CheckProgress(_) => return None,
            }
        }
        None
    }

}
