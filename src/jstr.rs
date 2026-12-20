// Copyright 2026 olivetty (https://github.com/olivetty)
// SPDX-License-Identifier: MIT
//
// Adapted from lucid-softworks/lumen, crates/lumen/src/jstr.rs at 8d5c43b5353e (MIT, Copyright (c) 2026 Lucid Softworks
// limited; the licence is LICENSE-LUMEN). Only what the pattern parser needs; changes are listed in CHANGES.md.

//! The encoding of a JavaScript string in UTF-8: a lone surrogate, which UTF-8 cannot hold, is *smuggled* as a
//! plane-16 private-use character, so that a pattern given as `&str` can hold one.

/// First smuggled scalar: encodes the lone surrogate U+D800.
pub const SMUGGLE_BASE: u32 = 0x10F800;

/// Smuggle a surrogate code unit (0xD800..=0xDFFF) into its private-use scalar.
#[inline]
pub fn smuggle(unit: u16) -> char {
    debug_assert!((0xD800..0xE000).contains(&(unit as u32)));
    char::from_u32(SMUGGLE_BASE + (unit as u32 - 0xD800)).unwrap()
}

/// The UTF-16 code unit that a smuggled scalar stands for, or None for any other character.
#[inline]
pub fn smuggled(c: char) -> Option<u16> {
    let v = c as u32;
    if (SMUGGLE_BASE..SMUGGLE_BASE + 0x800).contains(&v) {
        Some((v - SMUGGLE_BASE + 0xD800) as u16)
    } else {
        None
    }
}

/// The character that a smuggled high surrogate `a` and a smuggled low surrogate `b` make together.
pub fn paired_char(a: char, b: char) -> Option<char> {
    let hi = smuggled(a).filter(|u| (0xD800..0xDC00).contains(&(*u as u32)))?;
    let lo = smuggled(b).filter(|u| (0xDC00..0xE000).contains(&(*u as u32)))?;
    char::from_u32(0x10000 + ((hi as u32 - 0xD800) << 10) + (lo as u32 - 0xDC00))
}

/// The UTF-16 code units of `s`: a smuggled scalar is the lone surrogate that it stands for.
pub fn units(s: &str) -> Vec<u16> {
    let mut out = Vec::with_capacity(s.len());
    for c in s.chars() {
        match smuggled(c) {
            Some(u) => out.push(u),
            None => out.extend(c.encode_utf16(&mut [0; 2]).iter().copied()),
        }
    }
    out
}
