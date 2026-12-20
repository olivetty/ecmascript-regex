// Copyright 2026 olivetty (https://github.com/olivetty)
// SPDX-License-Identifier: MIT
//
// Adapted from lucid-softworks/lumen, crates/lumen/src/regex.rs at 8d5c43b5353e (MIT, Copyright (c) 2026 Lucid
// Softworks limited; the licence is LICENSE-LUMEN). The scan of the run is Lumen's; where Lumen called the
// continuation once for each count, this leaves a choice on the backtrack stack (backtrack.rs).

//! The matcher's repeat of a single-element matcher (`a*`, `\w+`, `.{2,5}`, `\p{L}+`).

use super::*;

impl<I: ReInput> Matcher<I> {
    /// `Inst::Many` at `*pc`, with the subject at `*pos`.
    pub(crate) fn exec_many(&mut self, prog: &[Inst], pc: &mut usize, pos: &mut usize) -> Flow {
        let here = *pc;
        let at = *pos;
        let (rep, min, max, greedy) = match &prog[here] {
            Inst::Many { rep, min, max, greedy } => (rep, *min, *max, *greedy),
            _ => return Flow::Fail,
        };
        // A lazy repeat can finish at its minimum. Scanning the full suffix first makes repeated short matches
        // quadratic.
        let room = if self.back { at } else { self.input.len() - at };
        let limit = max.unwrap_or(room).min(room);
        if min > limit {
            return Flow::Fail;
        }
        let cap = if greedy { limit } else { min };
        let back = self.back;
        let idx = |k: usize| if back { at - 1 - k } else { at + k };
        let mut avail = 0;
        // Hoist the active flags and class dispatch out of the ASCII run. Resume the ordinary predicate at a wide
        // element.
        if let Rep::Class(class) = rep {
            if !self.icase() && class.props.is_empty() {
                let bits = class.ascii;
                while avail < cap {
                    let c = self.input.at(idx(avail));
                    if c >= 128 || bits[(c >> 6) as usize] & (1 << (c & 63)) == 0 {
                        break;
                    }
                    avail += 1;
                }
            }
        }
        while avail < cap && self.rep_matches(rep, self.input.at(idx(avail))) {
            avail += 1;
        }
        if avail < min {
            return Flow::Fail;
        }
        // A fixed count has no alternatives. A greedy run also cannot give back a character to a disjoint literal,
        // even across capture boundaries.
        let disjoint_literal = || {
            let mut next = here + 1;
            while matches!(prog.get(next), Some(Inst::Save(_))) {
                next += 1;
            }
            let excludes = |to: usize| matches!(prog.get(to), Some(Inst::Char(c)) if !self.rep_matches(rep, *c));
            match prog.get(next) {
                Some(Inst::Split(a, b)) => excludes(*a) && excludes(*b),
                _ => excludes(next),
            }
        };
        if min == limit || (greedy && (avail == min || (!self.icase() && disjoint_literal()))) {
            *pos = if back { at - avail } else { at + avail };
            *pc = here + 1;
            return Flow::Next;
        }
        // The count is a choice: greedy goes from `avail` down to `min`, lazy from `min` up to `limit`. The
        // continuation runs in this frame; a failure of it comes back to the entry left on the backtrack stack.
        let n = if greedy {
            if avail > min {
                self.push(Bt::Greedy { pc: here as u32, pos: at, n: avail - 1, min });
            }
            avail
        } else {
            let first = if self.continuation_viable(prog, here + 1, if back { at - min } else { at + min }, 16, 0) != Some(false) {
                Some(min)
            } else {
                self.lazy_next(prog, here, at, min, limit)
            };
            match first {
                None => return Flow::Fail,
                Some(n) => {
                    if n < limit {
                        self.push(Bt::Lazy { pc: here as u32, pos: at, n, limit });
                    }
                    n
                }
            }
        };
        *pos = if back { at - n } else { at + n };
        *pc = here + 1;
        Flow::Next
    }
}
