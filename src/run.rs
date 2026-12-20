// Copyright 2026 olivetty (https://github.com/olivetty)
// SPDX-License-Identifier: MIT
//
// Adapted from lucid-softworks/lumen, crates/lumen/src/regex.rs at 8d5c43b5353e (MIT, Copyright (c) 2026 Lucid
// Softworks limited; the licence is LICENSE-LUMEN). Moved here from regex.rs; changes are listed in
// CHANGES.md.

//! The backtracking matcher: the instruction loop. It keeps its choices on a stack of its own (backtrack.rs) and
//! recurses only for the body of a lookaround, so the depth of the Rust stack is the nesting of the pattern, which
//! the parser bounds.

use super::*;

impl<I: ReInput> Matcher<I> {
    /// Runs `prog` from instruction `pc` with the subject at `pos`: whether `Inst::Match` was reached. On `false` the
    /// state is as it was at the call (unless the match was exhausted, when nothing is trusted). On `true` the
    /// entries of the run stay on the backtrack stack, above the length it had at the call, and the caller drops them.
    pub(crate) fn run(&mut self, prog: &[Inst], pc: usize, pos: usize) -> bool {
        if self.exhausted {
            return false;
        }
        if self.stack_base.saturating_sub(crate::guard::stack_mark()) > STACK_BUDGET {
            self.exhausted = true;
            return false;
        }
        let base = self.bt.len();
        let mut pc = pc;
        let mut pos = pos;
        loop {
            self.steps += 1;
            if self.steps > STEP_LIMIT || self.exhausted {
                self.exhausted = true;
                return false;
            }
            match self.exec_inst(prog, &mut pc, &mut pos) {
                Flow::Next => {}
                Flow::Matched => return true,
                Flow::Fail => {
                    if self.exhausted {
                        return false;
                    }
                    match self.backtrack(prog, base) {
                        Some((resume_pc, resume_pos)) => {
                            pc = resume_pc;
                            pos = resume_pos;
                        }
                        None => return false,
                    }
                }
            }
        }
    }

    /// One instruction at `*pc` with the subject at `*pos`.
    fn exec_inst(&mut self, prog: &[Inst], pc: &mut usize, pos: &mut usize) -> Flow {
        match &prog[*pc] {
            Inst::Match => Flow::Matched,
            Inst::Char(c) => match self.step(*pos) {
                Some((e, next)) if self.eqc_uu(e, *c) => {
                    *pc += 1;
                    *pos = next;
                    Flow::Next
                }
                _ => Flow::Fail,
            },
            Inst::Any => match self.step(*pos) {
                Some((e, next)) if self.dotall() || !is_line_terminator_u32(e) => {
                    *pc += 1;
                    *pos = next;
                    Flow::Next
                }
                _ => Flow::Fail,
            },
            Inst::Class(cc) => match self.step(*pos) {
                Some((e, next)) if cc.matches(e, self.icase(), self.unicode) => {
                    *pc += 1;
                    *pos = next;
                    Flow::Next
                }
                _ => Flow::Fail,
            },
            Inst::Save(slot) => {
                let slot = *slot;
                let old = self.caps[slot];
                self.push(Bt::Cap { slot: slot as u32, old });
                self.caps[slot] = Some(*pos);
                *pc += 1;
                Flow::Next
            }
            Inst::Split(a, b) => {
                let (a, b) = (*a, *b);
                // When the alternatives start with different literals at most one can succeed: no choice is needed.
                if let (Inst::Char(x), Inst::Char(y)) = (&prog[a], &prog[b]) {
                    if x != y && !self.icase() {
                        let (c, next) = match self.step(*pos) {
                            Some(found) => found,
                            None => return Flow::Fail,
                        };
                        *pc = if c == *x {
                            a + 1
                        } else if c == *y {
                            b + 1
                        } else {
                            return Flow::Fail;
                        };
                        self.steps += 1;
                        *pos = next;
                        return Flow::Next;
                    }
                }
                self.push(Bt::Alt { pc: b as u32, pos: *pos });
                *pc = a;
                Flow::Next
            }
            Inst::SetMark(id) => {
                let id = *id;
                let old = self.marks[id];
                self.push(Bt::Mark { id: id as u32, old });
                self.marks[id] = Some(*pos);
                *pc += 1;
                Flow::Next
            }
            Inst::CheckProgress(id) => {
                if self.marks[*id] == Some(*pos) {
                    Flow::Fail
                } else {
                    *pc += 1;
                    Flow::Next
                }
            }
            Inst::Many { .. } => self.exec_many(prog, pc, pos),
            Inst::PushFlags(i, m, s) => {
                let cur = *self.flags.last().unwrap();
                let new = (i.unwrap_or(cur.0), m.unwrap_or(cur.1), s.unwrap_or(cur.2));
                self.push(Bt::FlagsPop);
                self.flags.push(new);
                *pc += 1;
                Flow::Next
            }
            Inst::PopFlags => {
                let popped = self.flags.pop().unwrap();
                self.push(Bt::FlagsPush(popped));
                *pc += 1;
                Flow::Next
            }
            Inst::Jmp(t) => {
                *pc = *t;
                Flow::Next
            }
            Inst::AssertStart => {
                let at = *pos;
                let ok = at == 0 || (self.multiline() && is_line_terminator_u32(self.input.at(at - 1)));
                if !ok {
                    return Flow::Fail;
                }
                *pc += 1;
                Flow::Next
            }
            Inst::AssertEnd => {
                let at = *pos;
                let ok = at == self.input.len() || (self.multiline() && is_line_terminator_u32(self.input.at(at)));
                if !ok {
                    return Flow::Fail;
                }
                *pc += 1;
                Flow::Next
            }
            Inst::WordBoundary(want) => {
                let at = *pos;
                let (icase, unicode) = (self.icase(), self.unicode);
                let before = at > 0 && is_word_ic(self.input.at(at - 1), icase, unicode);
                let after = at < self.input.len() && is_word_ic(self.input.at(at), icase, unicode);
                if (before != after) != *want {
                    return Flow::Fail;
                }
                *pc += 1;
                Flow::Next
            }
            Inst::Backref(g) => {
                let g = *g;
                if g == 0 || 2 * g + 1 >= self.caps.len() {
                    *pc += 1; // invalid group: matches empty
                    return Flow::Next;
                }
                match (self.caps[2 * g], self.caps[2 * g + 1]) {
                    (Some(a), Some(b)) => self.exec_backref(pc, pos, a, b),
                    _ => {
                        *pc += 1; // unset group matches empty
                        Flow::Next
                    }
                }
            }
            Inst::BackrefAlt(idxs) => {
                // At most one same-named group can have captured; match through that one.
                let g = idxs.iter().copied().find(|&g| {
                    2 * g + 1 < self.caps.len() && self.caps[2 * g].is_some() && self.caps[2 * g + 1].is_some()
                });
                match g {
                    None => {
                        *pc += 1; // no group captured: matches empty
                        Flow::Next
                    }
                    Some(g) => {
                        let (a, b) = (self.caps[2 * g].unwrap(), self.caps[2 * g + 1].unwrap());
                        self.exec_backref(pc, pos, a, b)
                    }
                }
            }
            Inst::ClearCaps(lo, hi) => {
                let (lo, hi) = (*lo, *hi);
                for slot in 2 * lo..2 * hi + 2 {
                    let old = self.caps[slot];
                    self.push(Bt::Cap { slot: slot as u32, old });
                    self.caps[slot] = None;
                }
                *pc += 1;
                Flow::Next
            }
            // A nested lookahead always matches forward, even inside a lookbehind body.
            Inst::Look { negate, prog: sub } => self.exec_look(pc, *pos, *negate, sub, false),
            // The body (compiled from the reversed tree) matches right to left from `pos`, so the order of the
            // alternatives, greed and captures follow the specification's backward semantics.
            Inst::LookBehind { negate, prog: sub } => self.exec_look(pc, *pos, *negate, sub, true),
        }
    }

    /// A back reference to the text between `a` and `b`, at `*pos`.
    fn exec_backref(&mut self, pc: &mut usize, pos: &mut usize, a: usize, b: usize) -> Flow {
        let (a, b) = (a.min(b), a.max(b));
        let n = b - a;
        let at = *pos;
        let start = if self.back {
            if at < n {
                return Flow::Fail;
            }
            at - n
        } else {
            if at + n > self.input.len() {
                return Flow::Fail;
            }
            at
        };
        if !(0..n).all(|index| self.eqc_uu(self.input.at(start + index), self.input.at(a + index))) {
            return Flow::Fail;
        }
        *pos = if self.back { at - n } else { at + n };
        *pc += 1;
        Flow::Next
    }

    /// A lookaround at `*pc`: the body runs to its first match (no way into it is kept, as the specification has
    /// it), in the direction `back`. A positive one that matched leaves the captures that its body made, and an
    /// entry that puts the old ones back if what follows fails; a negative one leaves none.
    fn exec_look(&mut self, pc: &mut usize, pos: usize, negate: bool, sub: &Rc<Vec<Inst>>, back: bool) -> Flow {
        let sub = sub.clone();
        let saved = Rc::new(self.caps.clone());
        self.push(Bt::Restore(saved.clone()));
        if self.exhausted {
            return Flow::Fail;
        }
        let mark = self.bt.len();
        let saved_back = std::mem::replace(&mut self.back, back);
        let matched = self.run(&sub, 0, pos);
        self.back = saved_back;
        if self.exhausted {
            return Flow::Fail;
        }
        if matched {
            self.bt.truncate(mark);
            if negate {
                self.bt.pop();
                self.caps.copy_from_slice(&saved);
                return Flow::Fail;
            }
            *pc += 1;
            Flow::Next
        } else {
            self.bt.pop();
            if negate {
                *pc += 1;
                Flow::Next
            } else {
                Flow::Fail
            }
        }
    }
}
