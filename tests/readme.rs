//! The example at the top of "Use" in README.md, as it is written there.

use ecmascript_regex::{Outcome, Regex};

#[test]
fn readme_example() {
    let pattern: Vec<u16> = r"(?<year>\d{4})-(?<month>\d\d)".encode_utf16().collect();
    let re = Regex::new(&pattern, "").expect("a valid pattern");

    let subject: Vec<u16> = "released on 2026-12-20".encode_utf16().collect();
    let text = re.text(&subject);

    match re.exec(&text, text.elem_at_unit(0)) {
        Outcome::Match(groups) => {
            // groups[i] is Some((start, end)) in elements; text.unit_index(e) gives a UTF-16 offset
            let (a, b) = groups[1].unwrap();
            assert_eq!((text.unit_index(a), text.unit_index(b)), (12, 16));
        }
        Outcome::NoMatch => unreachable!(),
        Outcome::Exhausted => unreachable!("the step budget or the backtrack stack ran out: the answer is not known"),
    }
}
