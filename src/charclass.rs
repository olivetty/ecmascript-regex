// Copyright 2026 olivetty (https://github.com/olivetty)
// SPDX-License-Identifier: MIT
//
// Adapted from lucid-softworks/lumen, crates/lumen/src/regex.rs at 8d5c43b5353e (MIT, Copyright (c) 2026 Lucid
// Softworks limited; the licence is LICENSE-LUMEN). Moved here from regex.rs; changes are listed in
// CHANGES.md.

//! Character classes: sets of code points with the case rules, and the small predicates they use.

#[derive(Default, Clone)]
pub(crate) struct CharClass {
    // Filled when lowering to matcher instructions. One bit per ASCII character.
    pub(crate) ascii: [u64; 2],
    pub(crate) negate: bool,
    pub(crate) ranges: Vec<(u32, u32)>,
    /// Builtin sub-classes by letter: 'd','w','s' (and uppercase negated forms expanded inline).
    pub(crate) builtins: Vec<char>,
    /// Unicode property escapes `\p{…}` / `\P{…}`: `(negated, sorted codepoint ranges)`.
    pub(crate) props: Vec<(bool, &'static [(u32, u32)])>,
}

impl CharClass {
    // Ranges are inclusive. Construct the bitmap in O(number of class atoms)
    // without enumerating large Unicode ranges or testing every ASCII value.
    pub(crate) fn ascii_mask(&self) -> [u64; 2] {
        fn range(lo: u32, hi: u32) -> u128 {
            (u128::MAX << lo) & (u128::MAX >> (127 - hi))
        }
        // Written out as numbers, not computed by `const fn` calls: Rattle's front end wants `const_eval` for those.
        // DIGIT is '0'..='9'; WORD is DIGIT, 'A'..='Z', '_' and 'a'..='z'; SPACE is 9..=13 and ' '.
        const DIGIT: u128 = 0x03ff_0000_0000_0000;
        const WORD: u128 = 0x07ff_fffe_87ff_fffe_03ff_0000_0000_0000;
        const SPACE: u128 = 0x0000_0000_0000_0001_0000_3e00;
        let mut bits = 0;
        for &(lo, hi) in &self.ranges {
            if lo < 128 {
                bits |= range(lo, hi.min(127));
            }
        }
        for b in &self.builtins {
            bits |= match b {
                'd' => DIGIT,
                'D' => !DIGIT,
                'w' => WORD,
                'W' => !WORD,
                's' => SPACE,
                'S' => !SPACE,
                _ => unreachable!(),
            };
        }
        if self.negate {
            bits = !bits;
        }
        [bits as u64, (bits >> 64) as u64]
    }

    #[inline]
    pub(crate) fn matches(&self, u: u32, icase: bool, unicode: bool) -> bool {
        // Scoped modifiers can switch case folding on and off at run time.
        if u < 128 && !icase && self.props.is_empty() {
            return self.ascii[(u >> 6) as usize] & (1 << (u & 63)) != 0;
        }
        self.matches_slow(u, icase, unicode)
    }

    pub(crate) fn matches_slow(&self, u: u32, icase: bool, unicode: bool) -> bool {
        let mut hit = self.matches_raw2(u, icase, unicode);
        let c = char::from_u32(u);
        if !hit && icase {
            if let Some(c) = c {
                if unicode {
                    // Try every member of the character's case-fold orbit.
                    for alt in fold_orbit(u) {
                        if alt != u && self.matches_raw2(alt, icase, unicode) {
                            hit = true;
                            break;
                        }
                    }
                } else {
                    // Legacy Canonicalize: compare via simple uppercase, never folding a
                    // non-ASCII character onto an ASCII one.
                    let cu = canonicalize_legacy(c);
                    if cu != c && self.matches_raw2(cu as u32, icase, unicode) {
                        hit = true;
                    }
                    // A member whose canonical form equals cu also matches (/[k]/i vs 'K').
                    if !hit {
                        for alt in c.to_lowercase().chain(c.to_uppercase()) {
                            if alt != c
                                && canonicalize_legacy(alt) == cu
                                && self.matches_raw2(alt as u32, icase, unicode)
                            {
                                hit = true;
                                break;
                            }
                        }
                    }
                }
            }
        }
        hit ^ self.negate
    }
    pub(crate) fn matches_raw2(&self, u: u32, icase: bool, unicode: bool) -> bool {
        // Class membership is decided in true code-point space: smuggled surrogate atoms in the
        // class's own ranges decode to their surrogate values.
        for &(lo, hi) in &self.ranges {
            if u >= lo && u <= hi {
                return true;
            }
        }
        for &b in &self.builtins {
            if builtin_matches_ic(b, u, icase, unicode) {
                return true;
            }
        }
        for &(neg, ranges) in &self.props {
            // Ranges are sorted and disjoint: binary-search for the one that could contain `u`.
            let in_range = ranges
                .binary_search_by(|&(lo, hi)| {
                    if u < lo {
                        std::cmp::Ordering::Greater
                    } else if u > hi {
                        std::cmp::Ordering::Less
                    } else {
                        std::cmp::Ordering::Equal
                    }
                })
                .is_ok();
            if in_range ^ neg {
                return true;
            }
        }
        false
    }
}

pub(crate) fn builtin_matches_ic(b: char, u: u32, icase: bool, unicode: bool) -> bool {
    let c = char::from_u32(u);
    match b {
        'd' => c.map(|c| c.is_ascii_digit()).unwrap_or(false),
        'D' => !c.map(|c| c.is_ascii_digit()).unwrap_or(false),
        'w' => is_word_ic(u, icase, unicode),
        'W' => !is_word_ic(u, icase, unicode),
        's' => c.map(js_whitespace).unwrap_or(false),
        'S' => !c.map(js_whitespace).unwrap_or(false),
        _ => false,
    }
}

/// A JS LineTerminator code point.
pub(crate) fn is_line_terminator_u32(c: u32) -> bool {
    matches!(c, 0x0A | 0x0D | 0x2028 | 0x2029)
}

pub(crate) fn is_word(c: u32) -> bool {
    char::from_u32(c)
        .map(|c| c.is_ascii_alphanumeric() || c == '_')
        .unwrap_or(false)
}

/// GetWordCharacters: under unicode case-insensitive matching, characters whose case fold lands
/// in [A-Za-z0-9_] (ſ, K) are word characters too.
pub(crate) fn is_word_ic(c: u32, icase: bool, unicode: bool) -> bool {
    if is_word(c) {
        return true;
    }
    if !(icase && unicode) {
        return false;
    }
    fold_orbit(c).any(is_word)
}

/// The canonical full case-folding representative of a code point (identity outside any orbit).
pub(crate) fn fold_canon(u: u32) -> u32 {
    match super::fold_tables::FOLD_CANON.binary_search_by_key(&u, |&(m, _)| m) {
        Ok(k) => super::fold_tables::FOLD_CANON[k].1,
        Err(_) => u,
    }
}

/// Every member of `u`'s case-fold orbit (just `u` when it has none).
pub(crate) fn fold_orbit(u: u32) -> impl Iterator<Item = u32> {
    let canon = fold_canon(u);
    let t = super::fold_tables::FOLD_ORBITS;
    let lo = t.partition_point(|&(c, _)| c < canon);
    let hi = t.partition_point(|&(c, _)| c <= canon);
    let mut own = if lo == hi { Some(u) } else { None };
    t[lo..hi]
        .iter()
        .map(|&(_, m)| m)
        .chain(std::iter::from_fn(move || own.take()))
}

/// The JS WhiteSpace + LineTerminator set: includes U+FEFF and NBSP, but NOT U+0085 (NEL) or
/// other control characters Rust's `is_whitespace` accepts.
pub(crate) fn js_whitespace(c: char) -> bool {
    matches!(
        c,
        '\t' | '\n' | '\u{0B}' | '\u{0C}' | '\r' | ' ' | '\u{A0}' | '\u{1680}' | '\u{2000}'
            ..='\u{200A}'
                | '\u{2028}'
                | '\u{2029}'
                | '\u{202F}'
                | '\u{205F}'
                | '\u{3000}'
                | '\u{FEFF}'
    )
}

pub(crate) fn uprop_has(name: &str, c: char) -> bool {
    let u = c as u32;
    super::props_tables::lookup(name, None).is_some_and(|r| {
        r.binary_search_by(|&(lo, hi)| {
            if u < lo {
                std::cmp::Ordering::Greater
            } else if u > hi {
                std::cmp::Ordering::Less
            } else {
                std::cmp::Ordering::Equal
            }
        })
        .is_ok()
    })
}
/// IdentifierStart for a RegExp capture-group name (ID_Start ∪ {$, _}).
/// The legacy (non-Unicode) Canonicalize: the simple uppercase mapping, except that a non-ASCII
/// character never canonicalizes onto an ASCII one (so /\u212a/i does not match 'K' without /u).
pub(crate) fn canonicalize_legacy(c: char) -> char {
    let mut up = c.to_uppercase();
    let (first, rest) = (up.next(), up.next());
    match (first, rest) {
        (Some(u), None) => {
            if (c as u32) >= 128 && (u as u32) < 128 {
                c
            } else {
                u
            }
        }
        _ => c,
    }
}

/// A regular-expression SyntaxCharacter (the only chars an identity escape may name in /u mode).
pub(crate) fn is_regex_syntax_char(c: char) -> bool {
    matches!(
        c,
        '^' | '$' | '\\' | '.' | '*' | '+' | '?' | '(' | ')' | '[' | ']' | '{' | '}' | '|'
    )
}

pub(crate) fn regex_ident_start(c: char) -> bool {
    if c.is_ascii() {
        return c == '$' || c == '_' || c.is_ascii_alphabetic();
    }
    uprop_has("ID_Start", c)
}
/// IdentifierPart for a capture-group name (ID_Continue ∪ {$, _, ZWNJ, ZWJ}).
pub(crate) fn regex_ident_part(c: char) -> bool {
    if c.is_ascii() {
        return c == '$' || c == '_' || c.is_ascii_alphanumeric();
    }
    c == '\u{200C}' || c == '\u{200D}' || uprop_has("ID_Continue", c)
}

pub(crate) enum ClassAtom {
    Char(u32),
    Builtin(char),
    Prop((bool, &'static [(u32, u32)])),
}

pub(crate) fn push_class_atom(cc: &mut CharClass, a: ClassAtom) {
    match a {
        ClassAtom::Char(c) => cc.ranges.push((c, c)),
        ClassAtom::Builtin(b) => cc.builtins.push(b),
        ClassAtom::Prop(p) => cc.props.push(p),
    }
}

pub(crate) fn compile_class(cc: &CharClass) -> CharClass {
    CharClass {
        ascii: cc.ascii_mask(),
        negate: cc.negate,
        ranges: cc.ranges.clone(),
        builtins: cc.builtins.clone(),
        props: cc.props.clone(),
    }
}
