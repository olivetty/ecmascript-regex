// Copyright 2026 olivetty (https://github.com/olivetty)
// SPDX-License-Identifier: MIT
//
// Adapted from lucid-softworks/lumen, crates/lumen/src/regex.rs at 8d5c43b5353e (MIT, Copyright (c) 2026 Lucid
// Softworks limited; the licence is LICENSE-LUMEN). Moved here from regex.rs; changes are listed in
// CHANGES.md.

//! Class sets of the `v` flag: code point ranges and strings, evaluated while parsing.

use super::*;


/// A `v`-mode class set: sorted, disjoint code-point ranges plus multi-code-point strings.
#[derive(Default, Clone)]
pub(crate) struct ClassSet {
    pub(crate) ranges: Vec<(u32, u32)>,
    // JavaScript strings can include isolated surrogates, which Rust char excludes.
    pub(crate) strings: Vec<Vec<u32>>,
}

impl ClassSet {
    pub(crate) fn normalize(&mut self) {
        self.ranges.sort_unstable();
        let mut out: Vec<(u32, u32)> = Vec::with_capacity(self.ranges.len());
        for &(lo, hi) in &self.ranges {
            if let Some(last) = out.last_mut() {
                if lo <= last.1.saturating_add(1) {
                    last.1 = last.1.max(hi);
                    continue;
                }
            }
            out.push((lo, hi));
        }
        self.ranges = out;
        self.strings.sort();
        self.strings.dedup();
    }

    /// Close character ranges under the matcher's case equivalence *before*
    /// complement, intersection or subtraction. Only the table's nontrivial
    /// orbits need checking, even for a range spanning all of Unicode.
    /// String alternatives use one representative per element for set comparisons.
    pub(crate) fn folded(mut self, ignore_case: bool) -> Self {
        if !ignore_case {
            return self;
        }
        let original = self.ranges.len();
        for orbit in super::fold_tables::FOLD_ORBITS.chunk_by(|a, b| a.0 == b.0) {
            let contains = |&(_, point): &(u32, u32)| {
                let ranges = &self.ranges[..original];
                let k = ranges.partition_point(|&(_, hi)| hi < point);
                ranges.get(k).is_some_and(|&(lo, _)| lo <= point)
            };
            if orbit.iter().any(contains) && !orbit.iter().all(contains) {
                self.ranges
                    .extend(orbit.iter().map(|&(_, point)| (point, point)));
            }
        }
        for point in self.strings.iter_mut().flatten() {
            *point = fold_canon(*point);
        }
        self.normalize();
        self
    }

    pub(crate) fn union(mut self, other: ClassSet) -> ClassSet {
        self.ranges.extend(other.ranges);
        self.strings.extend(other.strings);
        self.normalize();
        self
    }

    pub(crate) fn intersect(mut self, other: ClassSet) -> ClassSet {
        let mut ranges = Vec::new();
        for &(a, b) in &self.ranges {
            for &(c, d) in &other.ranges {
                let lo = a.max(c);
                let hi = b.min(d);
                if lo <= hi {
                    ranges.push((lo, hi));
                }
            }
        }
        self.strings.retain(|s| other.strings.contains(s));
        self.ranges = ranges;
        self.normalize();
        self
    }

    pub(crate) fn subtract(mut self, other: ClassSet) -> ClassSet {
        let mut ranges = self.ranges.clone();
        for &(c, d) in &other.ranges {
            let mut next = Vec::with_capacity(ranges.len() + 1);
            for &(a, b) in &ranges {
                if d < a || c > b {
                    next.push((a, b));
                    continue;
                }
                if a < c {
                    next.push((a, c - 1));
                }
                if b > d {
                    next.push((d + 1, b));
                }
            }
            ranges = next;
        }
        self.strings.retain(|s| !other.strings.contains(s));
        self.ranges = ranges;
        self.normalize();
        self
    }

    /// Complement over the full code-point space. A set containing strings may not be negated.
    pub(crate) fn complement(mut self) -> Result<ClassSet, String> {
        if !self.strings.is_empty() {
            return Err("cannot negate a class set containing strings".into());
        }
        self.normalize();
        let mut out = Vec::new();
        let mut next = 0u32;
        for &(lo, hi) in &self.ranges {
            if lo > next {
                out.push((next, lo - 1));
            }
            next = hi.saturating_add(1);
        }
        if next <= 0x10FFFF {
            out.push((next, 0x10FFFF));
        }
        self.ranges = out;
        Ok(self)
    }

    pub(crate) fn from_cp(c: u32) -> ClassSet {
        ClassSet {
            ranges: vec![(c, c)],
            strings: Vec::new(),
        }
    }
}

/// The concrete ranges of a `\d`/`\w`/`\s` class escape (for `v`-mode set arithmetic).
pub(crate) fn builtin_class_set(b: char, ignore_case: bool) -> ClassSet {
    let base = match b.to_ascii_lowercase() {
        'd' => vec![(0x30, 0x39)],
        'w' => vec![(0x30, 0x39), (0x41, 0x5A), (0x5F, 0x5F), (0x61, 0x7A)],
        's' => {
            let mut r = vec![
                (0x09, 0x0D),
                (0x20, 0x20),
                (0x85, 0x85),
                (0xA0, 0xA0),
                (0x1680, 0x1680),
                (0x2000, 0x200A),
                (0x2028, 0x2029),
                (0x202F, 0x202F),
                (0x205F, 0x205F),
                (0x3000, 0x3000),
                (0xFEFF, 0xFEFF),
            ];
            r.sort_unstable();
            r
        }
        _ => Vec::new(),
    };
    let mut set = ClassSet {
        ranges: base,
        strings: Vec::new(),
    };
    if b.is_ascii_uppercase() {
        set = set.folded(ignore_case).complement().unwrap();
    }
    set
}

/// The derivable Unicode "properties of strings" (UTS #51 definitions built from the bundled
/// emoji binary-property tables). The RGI_* curated lists are not derivable and stay unsupported.
pub(crate) fn property_of_strings(name: &str) -> Option<ClassSet> {
    let ranges_of = |prop: &str| -> Vec<(u32, u32)> {
        super::props_tables::lookup(prop, None)
            .map(|r| r.to_vec())
            .unwrap_or_default()
    };
    match name {
        "Basic_Emoji" => {
            // Emoji_Presentation singletons, plus (Emoji minus Emoji_Presentation) + FE0F.
            let ep = ClassSet {
                ranges: ranges_of("Emoji_Presentation"),
                strings: Vec::new(),
            };
            let emoji = ClassSet {
                ranges: ranges_of("Emoji"),
                strings: Vec::new(),
            };
            let text_only = emoji.subtract(ep.clone());
            let mut strings = Vec::new();
            for &(lo, hi) in &text_only.ranges {
                for u in lo..=hi {
                    strings.push(vec![u, 0xFE0F]);
                }
            }
            let mut set = ep;
            set.strings = strings;
            set.normalize();
            Some(set)
        }
        "Emoji_Keycap_Sequence" => {
            let mut strings = Vec::new();
            for c in "#*0123456789".chars() {
                strings.push(vec![c as u32, 0xFE0F, 0x20E3]);
            }
            Some(ClassSet {
                ranges: Vec::new(),
                strings,
            })
        }
        "RGI_Emoji_Modifier_Sequence" => {
            let bases = ranges_of("Emoji_Modifier_Base");
            let mut strings = Vec::new();
            for &(lo, hi) in &bases {
                for u in lo..=hi {
                    for m in 0x1F3FB..=0x1F3FF {
                        strings.push(vec![u, m]);
                    }
                }
            }
            Some(ClassSet {
                ranges: Vec::new(),
                strings,
            })
        }
        "RGI_Emoji_Flag_Sequence" => Some(ClassSet {
            ranges: Vec::new(),
            strings: super::emoji_tables::RGI_FLAG_SEQUENCES
                .iter()
                .map(|s| s.chars().map(u32::from).collect())
                .collect(),
        }),
        "RGI_Emoji_ZWJ_Sequence" => Some(ClassSet {
            ranges: Vec::new(),
            strings: super::emoji_tables::RGI_ZWJ_SEQUENCES
                .iter()
                .map(|s| s.chars().map(u32::from).collect())
                .collect(),
        }),
        "RGI_Emoji" => {
            // The union table: single code points join the ranges, sequences the strings.
            let mut set = ClassSet {
                ranges: Vec::new(),
                strings: Vec::new(),
            };
            for s in super::emoji_tables::RGI_EMOJI_ALL {
                let cs: Vec<u32> = s.chars().map(u32::from).collect();
                if cs.len() == 1 {
                    set.ranges.push((cs[0], cs[0]));
                } else {
                    set.strings.push(cs);
                }
            }
            set.normalize();
            Some(set)
        }
        "RGI_Emoji_Tag_Sequence" => {
            // The three RGI tag sequences: england, scotland, wales.
            let mk = |tags: &str| {
                let mut v = vec![0x1F3F4];
                for c in tags.chars() {
                    v.push(0xE0000 + c as u32);
                }
                v.push(0xE007F);
                v
            };
            Some(ClassSet {
                ranges: Vec::new(),
                strings: vec![mk("gbeng"), mk("gbsct"), mk("gbwls")],
            })
        }
        _ => None,
    }
}

/// A `\q{...}` alternative: a single char joins the ranges; longer sequences join the strings.
pub(crate) fn push_q_alternative(set: &mut ClassSet, alt: Vec<u32>) {
    match alt.len() {
        0 => set.strings.push(Vec::new()),
        1 => set.ranges.push((alt[0], alt[0])),
        _ => set.strings.push(alt),
    }
}

/// Compile a computed class set: an alternation of its strings (longest first, so the greedy
/// match prefers the longest sequence) plus a plain range class. Both operate on the same u32
/// code points as ReText, including unmatched UTF-16 surrogates.
pub(crate) fn class_set_to_node(mut set: ClassSet) -> Node {
    set.normalize();
    let class = Node::Class(CharClass {
        ascii: [0; 2],
        negate: false,
        ranges: set.ranges,
        builtins: Vec::new(),
        props: Vec::new(),
    });
    if set.strings.is_empty() {
        return class;
    }
    let mut strings = set.strings;
    strings.sort_by_key(|b| std::cmp::Reverse(b.len()));
    let mut alts: Vec<Node> = strings
        .into_iter()
        .map(|cs| {
            if cs.is_empty() {
                Node::Empty
            } else {
                Node::Concat(cs.into_iter().map(Node::Char).collect())
            }
        })
        .collect();
    alts.push(class);
    Node::Group(None, Box::new(Node::Alt(alts)))
}
