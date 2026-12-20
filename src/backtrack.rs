// Copyright 2026 olivetty (https://github.com/olivetty)
// SPDX-License-Identifier: MIT

//! The backtrack stack: what the matcher keeps on the heap instead of one Rust frame for each choice.
//!
//! Lumen's matcher called itself at each choice (an alternative, a capture, a flag, a repeat's count), so a subject of
//! some thousands of units in a repeated group used up the thread's stack. Here a choice is an entry of `Matcher::bt`
//! and a change of state (a capture, a mark, a flag) leaves an entry that undoes it. Failing pops entries, undoing as
//! it goes, until a choice is found, so the state at a choice's resumption is the state when it was pushed. The design
//! is the one of Irregexp, QuickJS's `libregexp.c` and the `regress` crate (see README.md, "Origin and licence"). The stack's size is
//! bounded (`BT_LIMIT`), as V8's is (64 MiB); past it the answer is `Exhausted`.

use super::*;

/// The most entries on the stack: 2^21 of 32 bytes, 64 MiB, as much as V8 keeps for its own.
pub(crate) const BT_LIMIT: usize = 1 << 21;

/// One entry of the backtrack stack.
pub(crate) enum Bt {
    /// A choice: resume at instruction `pc` with the subject at `pos`.
    Alt { pc: u32, pos: usize },
    /// A greedy repeat (`Inst::Many` at `pc`, entered at `pos`): resume after it having consumed `n` elements; the
    /// smaller counts down to `min` are tried after that.
    Greedy { pc: u32, pos: usize, n: usize, min: usize },
    /// A lazy repeat: `n` elements were just tried; the next count that may work, up to `limit`, is tried after.
    Lazy { pc: u32, pos: usize, n: usize, limit: usize },
    /// Undo: capture slot `slot` held `old`.
    Cap { slot: u32, old: Option<usize> },
    /// Undo: progress mark `id` held `old`.
    Mark { id: u32, old: Option<usize> },
    /// Undo of `PushFlags`: drop the flag set it pushed.
    FlagsPop,
    /// Undo of `PopFlags`: put the flag set back.
    FlagsPush((bool, bool, bool)),
    /// Undo of a lookaround that matched: the captures as they were before its body ran.
    Restore(Rc<Vec<Option<usize>>>),
}

/// What an instruction did.
pub(crate) enum Flow {
    /// Go on with `pc` and `pos` as it left them.
    Next,
    /// This path cannot match: backtrack.
    Fail,
    /// `Inst::Match` was reached.
    Matched,
}

impl<I: ReInput> Matcher<I> {
    /// Pushes an entry, or marks the match exhausted if the stack is full (then every path fails at once).
    #[inline(always)]
    pub(crate) fn push(&mut self, entry: Bt) {
        if self.bt.len() >= BT_LIMIT {
            self.exhausted = true;
        } else {
            self.bt.push(entry);
        }
    }

    /// Pops entries down to length `base`, undoing each, until a choice gives the `(pc, pos)` to resume at. `None`
    /// when no choice is left above `base`: the run has failed, and the state is as it was at `base`.
    pub(crate) fn backtrack(&mut self, prog: &[Inst], base: usize) -> Option<(usize, usize)> {
        while self.bt.len() > base {
            match self.bt.pop().unwrap() {
                Bt::Alt { pc, pos } => return Some((pc as usize, pos)),
                Bt::Cap { slot, old } => self.caps[slot as usize] = old,
                Bt::Mark { id, old } => self.marks[id as usize] = old,
                Bt::FlagsPop => {
                    self.flags.pop();
                }
                Bt::FlagsPush(flags) => self.flags.push(flags),
                Bt::Restore(saved) => self.caps.copy_from_slice(&saved),
                Bt::Greedy { pc, pos, n, min } => {
                    // The entry stays for the smaller counts; it goes below what the resumed path will push.
                    if n > min {
                        self.bt.push(Bt::Greedy { pc, pos, n: n - 1, min });
                    }
                    let at = if self.back { pos - n } else { pos + n };
                    return Some((pc as usize + 1, at));
                }
                Bt::Lazy { pc, pos, n, limit } => {
                    if let Some(next) = self.lazy_next(prog, pc as usize, pos, n, limit) {
                        self.bt.push(Bt::Lazy { pc, pos, n: next, limit });
                        let at = if self.back { pos - next } else { pos + next };
                        return Some((pc as usize + 1, at));
                    }
                }
            }
        }
        None
    }

    /// For the lazy repeat at `many` entered at `pos`, after `n` elements failed: the next count to try, if the
    /// repeat may take one more element and what follows it can start there. (`continuation_viable` only skips a
    /// count that cannot match, so the order of the attempts is the same.)
    pub(crate) fn lazy_next(&self, prog: &[Inst], many: usize, pos: usize, n: usize, limit: usize) -> Option<usize> {
        let rep = match &prog[many] {
            Inst::Many { rep, .. } => rep,
            _ => return None,
        };
        let mut n = n;
        loop {
            if n == limit {
                return None;
            }
            let at = if self.back { pos - 1 - n } else { pos + n };
            if !self.rep_matches(rep, self.input.at(at)) {
                return None;
            }
            n += 1;
            let candidate = if self.back { pos - n } else { pos + n };
            if self.continuation_viable(prog, many + 1, candidate, 16, 0) != Some(false) {
                return Some(n);
            }
        }
    }
}
