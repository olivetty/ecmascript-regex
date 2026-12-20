// Copyright 2026 olivetty (https://github.com/olivetty)
// SPDX-License-Identifier: MIT

//! The checks of the engine, and a driver for comparing it with Node: cases whose answers the language fixes (each was
//! also run in Node when written), and `run_lines`, which answers lines from standard input in the format of
//! tools/compare_with_node.py, which compares the engine with Node on thousands of them.

use super::*;

/// The answer to one case: `E` when the pattern or the flags are refused, `N` for no match, `X` when the step budget
/// or the stack budget ran out, else `M<TAB>a,b;a,b;-`: the groups as offsets in UTF-16 units, `-` for a group that did
/// not take part.
pub fn answer(flags: &str, pattern: &[u16], subject: &[u16], start: usize) -> String {
    let re = match Regex::new(pattern, flags) {
        Ok(re) => re,
        Err(_) => return "E".to_string(),
    };
    let text = ReText::new(re.unicode, subject);
    match re.exec(&text, text.elem_at_unit(start)) {
        Outcome::NoMatch => "N".to_string(),
        Outcome::Exhausted => "X".to_string(),
        Outcome::Match(groups) => {
            let mut out = String::from("M\t");
            for (i, g) in groups.iter().enumerate() {
                if i > 0 {
                    out.push(';');
                }
                match g {
                    Some((a, b)) => out.push_str(&format!("{},{}", text.unit_index(*a), text.unit_index(*b))),
                    None => out.push('-'),
                }
            }
            out
        }
    }
}

fn units_of(csv: &str) -> Vec<u16> {
    csv.split(',').filter(|x| !x.is_empty()).filter_map(|x| x.parse().ok()).collect()
}

/// Each line of standard input is `FLAGS<TAB>PATTERN<TAB>SUBJECT<TAB>START`, the pattern and the
/// subject as UTF-16 units in decimal, separated by commas; the answer is one line, as `answer` says.
pub fn run_lines() {
    let mut line = String::new();
    loop {
        line.clear();
        match std::io::stdin().read_line(&mut line) {
            Ok(0) | Err(_) => return,
            Ok(_) => {}
        }
        let mut fields = line.trim_end_matches('\n').split('\t');
        let flags = fields.next().unwrap_or("");
        let pattern = units_of(fields.next().unwrap_or(""));
        let subject = units_of(fields.next().unwrap_or(""));
        let start: usize = fields.next().unwrap_or("0").parse().unwrap_or(0);
        println!("{}", answer(flags, &pattern, &subject, start));
    }
}

fn run(pattern: &str, flags: &str, subject: &str, start: usize) -> String {
    let p: Vec<u16> = pattern.encode_utf16().collect();
    let s: Vec<u16> = subject.encode_utf16().collect();
    answer(flags, &p, &s, start)
}

/// (pattern, flags, subject, start, answer)
const CASES: &[(&str, &str, &str, usize, &str)] = &[
    ("a(b)?c", "", "xabcx", 0, "M\t1,4;2,3"),
    ("a(b)?c", "", "xacx", 0, "M\t1,3;-"),
    ("ab+", "i", "xABBx", 0, "M\t1,4"),
    ("ab+", "", "xABBx", 0, "N"),
    ("a.c", "", "a\nc", 0, "N"),
    ("a.c", "s", "a\nc", 0, "M\t0,3"),
    ("^b", "", "a\nb", 0, "N"),
    ("^b", "m", "a\nb", 0, "M\t2,3"),
    ("a+?", "", "aaa", 0, "M\t0,1"),
    ("a*", "", "baa", 0, "M\t0,0"),
    ("(a)|b", "", "b", 0, "M\t0,1;-"),
    ("(?<year>\\d{4})-(?<m>\\d\\d)", "", "on 2026-12-20", 0, "M\t3,10;3,7;8,10"),
    ("(\\w)\\1", "", "abccd", 0, "M\t2,4;2,3"),
    ("(?<x>a)\\k<x>", "", "aa", 0, "M\t0,2;0,1"),
    ("a(?=b)", "", "acab", 0, "M\t2,3"),
    ("a(?!b)", "", "abac", 0, "M\t2,3"),
    ("(?<=\\$)\\d+", "", "cost $42", 0, "M\t6,8"),
    ("(?<!\\$)\\b\\d+", "", "$42 17", 0, "M\t4,6"),
    ("\\bfoo\\b", "", "a foo b", 0, "M\t2,5"),
    ("a", "y", "ba", 0, "N"),
    ("a", "y", "ba", 1, "M\t1,2"),
    ("a", "g", "aba", 1, "M\t2,3"),
    // an element is a code unit without `u`, a code point with it
    ("^.$", "", "\u{1F600}", 0, "N"),
    ("^.$", "u", "\u{1F600}", 0, "M\t0,2"),
    ("^..$", "", "\u{1F600}", 0, "M\t0,2"),
    ("\\u{1F600}", "u", "x\u{1F600}", 0, "M\t1,3"),
    ("\\p{Lu}+", "u", "abCDe", 0, "M\t2,4"),
    ("\\P{L}", "u", "ab1", 0, "M\t2,3"),
    ("\\u212a", "i", "k", 0, "N"),
    ("\\u212a", "iu", "k", 0, "M\t0,1"),
    ("^\\p{RGI_Emoji}+$", "v", "\u{1F600}\u{1F3E2}", 0, "M\t0,4"),
    ("[\\p{L}--[a-z]]+", "v", "abCDe", 0, "M\t2,4"),
    // the captures of a lookahead go with it when what follows fails (Lumen kept them)
    ("(?=(a))b|a", "", "a", 0, "M\t0,1;-"),
    // errors that the language reports before a script runs
    ("(", "", "", 0, "E"),
    ("a**", "", "", 0, "E"),
    ("a{2,1}", "", "", 0, "E"),
    ("[b-a]", "", "", 0, "E"),
    ("(?<n>a)(?<n>b)", "", "", 0, "E"),
    ("\\k<x>(?<y>a)", "", "", 0, "E"),
    ("\\p{Nope}", "u", "", 0, "E"),
    ("a", "gg", "", 0, "E"),
    ("a", "uv", "", 0, "E"),
    ("a", "x", "", 0, "E"),
    // a decimal escape of forty digits: no overflow (Lumen added to a saturated number, which wraps)
    ("\\8888888888888888888888888888888888888888", "", "8888888888888888888888888888888888888888", 0, "M\t0,40"),
    // a count too big for a number is as good as infinite
    ("^a{99999999999999999999}$", "", "aaa", 0, "N"),
    ("^a{2,99999999999999999999}$", "", "aaa", 0, "M\t0,3"),
    ("\\1(a)", "u", "aa", 0, "M\t0,1;0,1"),
    ("\\2(a)", "u", "", 0, "E"),
    ("{", "", "{", 0, "M\t0,1"),
    ("{", "u", "", 0, "E"),
    // an assertion cannot be repeated (Lumen allowed `^*`, `$+`, `\b{2}` and `\B?`); a lookahead can, outside `u`
    ("^*", "", "", 0, "E"),
    ("$+", "", "", 0, "E"),
    ("\\b{2}", "", "", 0, "E"),
    ("\\B?", "", "", 0, "E"),
    ("(?<=a)*", "", "", 0, "E"),
    ("(?=a)*", "", "a", 0, "M\t0,0"),
    ("(?=a)*", "u", "a", 0, "E"),
    // inline modifiers
    ("a(?i:b)c", "", "aBc", 0, "M\t0,3"),
    ("a(?i:b)c", "", "aBC", 0, "N"),
    ("(?-i:a)b", "i", "aB", 0, "M\t0,2"),
    // a pattern that backtracks without end gives up
    ("(a+)+$", "", "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa!", 0, "X"),
];

/// The cases above, and the bounds: nesting and size far past what a real pattern has are refused (never a stack
/// overflow or an allocation that does not end), and what real patterns do is matched.
pub fn all_pass() -> bool {
    let mut ok = true;
    for (pattern, flags, subject, start, want) in CASES {
        let got = run(pattern, flags, subject, *start);
        if got != *want {
            eprintln!("regex /{}/{} on {:?} at {}: wanted {:?}, got {:?}", pattern, flags, subject, start, want, got);
            ok = false;
        }
    }
    let n = 100_000;
    let refused = [
        ("(".repeat(n) + "a" + &")".repeat(n), ""),
        ("(?:".repeat(n) + "a" + &")".repeat(n), ""),
        ("(?=".repeat(n) + "a" + &")".repeat(n), ""),
        ("(?<=".repeat(n) + "a" + &")".repeat(n), ""),
        ("[".repeat(n) + "a" + &"]".repeat(n), "v"),
        ("(".repeat(n) + "a" + &")*".repeat(n), ""),
        ("(?:".repeat(100) + "a" + &")+?".repeat(100), ""),
        ("(?:(?:ab){1000}){1000}".to_string(), ""),
    ];
    for (pattern, flags) in &refused {
        if run(pattern, flags, "a", 0) != "E" {
            eprintln!("regex of {} bytes with flags {:?} was not refused", pattern.len(), flags);
            ok = false;
        }
    }
    // A repeated group needs no Rust frame for an iteration (the choices are on the heap, backtrack.rs): a subject of
    // 100,000 elements is answered; past the stack's own bound (2^21 entries, 64 MiB) the answer is "exhausted",
    // never a wrong one and never an overflow.
    let long = "a".repeat(100_000) + "c";
    let deep = [
        ("^(a|b)*c$", long.as_str(), "M\t0,100001;99999,100000"),
        ("^(?:a|b)+c$", long.as_str(), "M\t0,100001"),
        ("^(?:a|b)*?c$", long.as_str(), "M\t0,100001"),
        ("^(?:(?=a)a)*c$", long.as_str(), "M\t0,100001"),
    ];
    for (pattern, subject, want) in &deep {
        let got = run(pattern, "", subject, 0);
        if got != *want {
            eprintln!("regex /{}/ on {} elements: wanted {:?}, got {:?}", pattern, subject.len(), want, got);
            ok = false;
        }
    }
    let too_long = "a".repeat(5_000_000) + "c";
    if run("^(a|b)*c$", "", &too_long, 0) != "X" {
        eprintln!("regex /^(a|b)*c$/ on 5,000,000 elements was not exhausted");
        ok = false;
    }
    // The parse's stack budget is in bytes, so an unoptimized build, whose frames are larger, nests fewer levels (105
    // measured) than an optimized one (the limit of 500).
    let depth = if cfg!(debug_assertions) { 60 } else { 200 };
    let matched = [("(?:".repeat(depth) + "a" + &")".repeat(depth), "M\t0,1"), ("(".repeat(depth) + "a" + &")".repeat(depth), "")];
    for (pattern, want) in &matched {
        let got = run(pattern, "", "a", 0);
        if !want.is_empty() && got != *want || got.starts_with('E') {
            eprintln!("regex nested {} deep gave {:?}", depth, got);
            ok = false;
        }
    }
    ok
}
