//! Match a pattern against a subject and print the groups. The offsets are in UTF-16 code units, as `RegExp` gives them.

use ecmascript_regex::{Outcome, Regex};

fn main() {
    let pattern: Vec<u16> = r"(?<year>\d{4})-(?<month>\d\d)".encode_utf16().collect();
    let re = Regex::new(&pattern, "").expect("a valid pattern");

    let subject: Vec<u16> = "released on 2026-12-20".encode_utf16().collect();
    let text = re.text(&subject);

    match re.exec(&text, text.elem_at_unit(0)) {
        Outcome::Match(groups) => {
            for (i, g) in groups.iter().enumerate() {
                match g {
                    Some((a, b)) => println!("group {}: units {}..{}", i, text.unit_index(*a), text.unit_index(*b)),
                    None => println!("group {}: did not take part", i),
                }
            }
            for (name, index) in &re.names {
                println!("{} is group {}", name, index);
            }
        }
        Outcome::NoMatch => println!("no match"),
        Outcome::Exhausted => println!("gave up: the step budget ran out"),
    }

    // A pattern that backtracks without end gives up instead of hanging.
    let bad: Vec<u16> = "(a+)+$".encode_utf16().collect();
    let re = Regex::new(&bad, "").unwrap();
    let subject: Vec<u16> = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa!".encode_utf16().collect();
    let text = re.text(&subject);
    match re.exec(&text, 0) {
        Outcome::Exhausted => println!("(a+)+$ on 40 a's and a '!': gave up"),
        Outcome::Match(_) => println!("matched"),
        Outcome::NoMatch => println!("no match"),
    }

    // A pattern that the language refuses is an error, with a message.
    println!("{:?}", Regex::validate("a**", ""));
}
