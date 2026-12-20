// Copyright 2026 olivetty (https://github.com/olivetty)
// SPDX-License-Identifier: MIT
//
// Adapted from lucid-softworks/lumen, crates/lumen/src/regex.rs at 8d5c43b5353e (MIT, Copyright (c) 2026 Lucid
// Softworks limited; the licence is LICENSE-LUMEN). ReText is new here: a subject of UTF-16 units, as elements.

//! The subject of a match, and the elements of a pattern.

/// The element sequence regular expressions operate over. In unicode (`u`/`v`) mode an element
/// is a code point; otherwise it is a UTF-16 code unit. Surrogate units/code points are carried
/// as their jstr-smuggled plane-16 scalars so every element is a valid `char` — an astral
/// character in a non-unicode pattern or subject is therefore TWO elements (its two halves).
pub fn pattern_elements(unicode: bool, units: &[u16]) -> Vec<char> {
    let mut out = Vec::with_capacity(units.len());
    let mut i = 0;
    while i < units.len() {
        let u = units[i] as u32;
        if unicode
            && (0xD800..0xDC00).contains(&u)
            && i + 1 < units.len()
            && (0xDC00..0xE000).contains(&(units[i + 1] as u32))
        {
            out.push(elem_of_cp(0x10000 + ((u - 0xD800) << 10) + (units[i + 1] as u32 - 0xDC00)));
            i += 2;
        } else {
            out.push(elem_of_cp(u));
            i += 1;
        }
    }
    out
}

/// The true code-point value of a pattern/subject element (smuggled surrogates decode).
pub(crate) fn cp_of_elem(c: char) -> u32 {
    match crate::jstr::smuggled(c) {
        Some(u) => u as u32,
        None => c as u32,
    }
}

pub(crate) fn elem_of_cp(cp: u32) -> char {
    if (0xD800..0xE000).contains(&cp) {
        crate::jstr::smuggle(cp as u16)
    } else {
        char::from_u32(cp).unwrap()
    }
}

/// A subject prepared for matching: its elements, and where each element starts in the string.
/// With the `u` or `v` flag an element is a code point and a pair of surrogates is one element; without them an element
/// is a code unit. JavaScript sees offsets in units (`lastIndex`, `index`): `unit_of` turns an element index into one.
pub struct ReText {
    pub elems: Vec<u32>,
    /// `None` when an element index is its unit offset (always without `u`, and with it for a subject with no pair);
    /// else one more entry than `elems`, the last the length in units.
    pub unit_of: Option<Vec<usize>>,
}

impl ReText {
    pub fn new(unicode: bool, units: &[u16]) -> ReText {
        if !unicode {
            return ReText {
                elems: units.iter().map(|&u| u as u32).collect(),
                unit_of: None,
            };
        }
        let mut elems = Vec::with_capacity(units.len());
        let mut unit_of = Vec::new();
        let mut paired = false;
        let mut i = 0;
        while i < units.len() {
            let u = units[i] as u32;
            unit_of.push(i);
            if (0xD800..0xDC00).contains(&u) && i + 1 < units.len() && (0xDC00..0xE000).contains(&(units[i + 1] as u32)) {
                elems.push(0x10000 + ((u - 0xD800) << 10) + (units[i + 1] as u32 - 0xDC00));
                paired = true;
                i += 2;
            } else {
                elems.push(u);
                i += 1;
            }
        }
        unit_of.push(units.len());
        ReText {
            elems,
            unit_of: if paired { Some(unit_of) } else { None },
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn len(&self) -> usize {
        self.elems.len()
    }

    /// The element that holds unit offset `u` (the length when `u` is at or past the end).
    pub fn elem_at_unit(&self, u: usize) -> usize {
        match &self.unit_of {
            None => u.min(self.elems.len()),
            Some(unit_of) => match unit_of.binary_search(&u) {
                Ok(k) => k.min(self.elems.len()),
                Err(k) => k.saturating_sub(1),
            },
        }
    }

    /// The unit offset where element `e` starts.
    pub fn unit_index(&self, e: usize) -> usize {
        match &self.unit_of {
            None => e.min(self.elems.len()),
            Some(unit_of) => unit_of[e.min(self.elems.len())],
        }
    }
}
