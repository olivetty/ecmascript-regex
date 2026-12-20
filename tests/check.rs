//! The cases whose answers the language fixes, the hostile patterns, and the long subjects (see `src/check.rs`).

#[test]
fn cases_bounds_and_long_subjects() {
    assert!(ecmascript_regex::check::all_pass());
}
