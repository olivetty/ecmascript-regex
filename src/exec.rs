// Copyright 2026 olivetty (https://github.com/olivetty)
// SPDX-License-Identifier: MIT
//
// Adapted from lucid-softworks/lumen, crates/lumen/src/regex.rs at 8d5c43b5353e (MIT, Copyright (c) 2026 Lucid
// Softworks limited; the licence is LICENSE-LUMEN). The entry points are new.

//! The entry points: compile a pattern, and find a match from a start position.

use super::*;

/// What `exec` found.
pub enum Outcome {
    /// The groups, in elements of the subject: group 0 is the whole match; `None` is a group that did not take part.
    Match(Vec<Option<(usize, usize)>>),
    NoMatch,
    /// The step budget, the backtrack stack or the stack's budget ran out before the answer was known (not the same as no match).
    Exhausted,
}

pub struct Regex {
    pub(crate) prog: Vec<Inst>,
    pub(crate) nmarks: usize,
    pub unicode: bool,
    pub ngroups: usize,
    pub source: String,
    pub flags: String,
    pub global: bool,
    pub ignore_case: bool,
    pub multiline: bool,
    pub dotall: bool,
    pub sticky: bool,
    /// `(?<name>…)` group names paired with their capture index.
    pub names: Vec<(String, usize)>,
}

pub(crate) struct CompiledPattern {
    pub(crate) prog: Vec<Inst>,
    pub(crate) nmarks: usize,
    pub(crate) ngroups: usize,
    pub(crate) names: Vec<(String, usize)>,
    pub(crate) unicode: bool,
}

impl Regex {
    /// Check a literal's early errors (pattern and flags) without keeping the program. Lowering is still done: it
    /// also checks the limit on counted repeats.
    pub fn validate(pattern: &str, flags: &str) -> Result<(), String> {
        let units = crate::jstr::units(pattern);
        Self::compile_pattern(&units, flags).map(|_| ())
    }

    /// The subject, as this pattern reads it (code units without `u` or `v`, code points with them). Build the text
    /// with this and not with `ReText::new`, so that the mode is always the pattern's.
    pub fn text(&self, units: &[u16]) -> ReText {
        ReText::new(self.unicode, units)
    }

    /// A pattern given as UTF-16 units, as `new RegExp(source, flags)` has it.
    pub fn new(pattern: &[u16], flags: &str) -> Result<Regex, String> {
        let CompiledPattern {
            prog,
            nmarks,
            ngroups,
            names,
            unicode,
        } = Self::compile_pattern(pattern, flags)?;
        // The `flags` accessor returns flags in canonical order.
        let canonical: String = "dgimsuvy".chars().filter(|c| flags.contains(*c)).collect();
        let source = String::from_utf16_lossy(pattern);
        Ok(Regex {
            prog,
            nmarks,
            unicode,
            ngroups,
            source: if source.is_empty() { "(?:)".into() } else { source },
            flags: canonical,
            global: flags.contains('g'),
            ignore_case: flags.contains('i'),
            multiline: flags.contains('m'),
            dotall: flags.contains('s'),
            sticky: flags.contains('y'),
            names,
        })
    }

    pub(crate) fn compile_pattern(pattern: &[u16], flags: &str) -> Result<CompiledPattern, String> {
        let mut seen = String::new();
        for f in flags.chars() {
            if !"dgimsuvy".contains(f) {
                return Err(format!("invalid regular expression flag {f}"));
            }
            if seen.contains(f) {
                return Err(format!("duplicate regular expression flag {f}"));
            }
            seen.push(f);
        }
        if flags.contains('u') && flags.contains('v') {
            return Err("the u and v regular expression flags are mutually exclusive".into());
        }
        let unicode = flags.contains('u') || flags.contains('v');
        let unicode_sets = flags.contains('v');
        let elems = pattern_elements(unicode, pattern);
        let named_mode = unicode || has_named_group(&elems);
        let total_groups = count_capture_groups(&elems);
        let mut p = Parser {
            chars: elems,
            pos: 0,
            total_groups,
            ngroups: 0,
            names: Vec::new(),
            unicode,
            unicode_sets,
            ignore_case: flags.contains('i'),
            named_mode,
            name_refs: Vec::new(),
            stack_base: crate::guard::stack_mark(),
            nesting: 0,
        };
        let mut ast = p.parse_alt()?;
        if p.pos != p.chars.len() {
            return Err("unexpected character in pattern".into());
        }
        // Resolve `\k<name>` references now that every group name is known.
        for name in &p.name_refs {
            if !p.names.iter().any(|(n, _)| n == name) {
                return Err(format!("invalid named back reference <{name}>"));
            }
        }
        // Duplicate group names are allowed only across distinct alternation branches.
        validate_group_names(&ast, &p.names)?;
        // In Unicode mode a decimal escape must name an existing capture group.
        if unicode {
            let mut max_ref = 0usize;
            max_backref(&ast, &mut max_ref);
            if max_ref > p.ngroups {
                return Err(format!(
                    "back reference \\{max_ref} exceeds the number of capture groups"
                ));
            }
        }
        resolve_named_backrefs(&mut ast, &p.names);
        // Wrap the whole match in group-0 saves.
        let mut prog = vec![Inst::Save(0)];
        let mut lowering = Lowering { marks: 0, work: 0 };
        compile(&ast, &mut prog, &mut lowering)?;
        let nmarks = lowering.marks;
        prog.push(Inst::Save(1));
        prog.push(Inst::Match);
        Ok(CompiledPattern {
            prog,
            nmarks,
            ngroups: p.ngroups,
            names: p.names,
            unicode,
        })
    }


    /// Find the first match at or after element `start` of `text` (only at `start` for a sticky pattern).
    pub fn exec(&self, text: &ReText, start: usize) -> Outcome {
        let input: &[u32] = &text.elems[..];
        if start > input.len() {
            return Outcome::NoMatch;
        }
        let mut m = Matcher {
            input,
            caps: vec![None; 2 * (self.ngroups + 1)],
            marks: vec![None; self.nmarks],
            steps: 0,
            bt: Vec::new(),
            stack_base: crate::guard::stack_mark(),
            exhausted: false,
            back: false,
            flags: vec![(self.ignore_case, self.multiline, self.dotall)],
            unicode: self.unicode,
        };
        let mut from = start;
        loop {
            if from > input.len() {
                return Outcome::NoMatch;
            }
            m.caps.fill(None);
            m.marks.fill(None);
            m.flags.truncate(1);
            m.bt.clear();
            let found = m.run(&self.prog, 0, from);
            if m.exhausted {
                return Outcome::Exhausted;
            }
            if found {
                let mut groups = Vec::with_capacity(self.ngroups + 1);
                for group in 0..=self.ngroups {
                    groups.push(match (m.caps[2 * group], m.caps[2 * group + 1]) {
                        (Some(a), Some(b)) => Some((a.min(b), a.max(b))),
                        _ => None,
                    });
                }
                return Outcome::Match(groups);
            }
            if self.sticky {
                return Outcome::NoMatch;
            }
            from += 1;
        }
    }
}
