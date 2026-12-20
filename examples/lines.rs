//! Answers cases from standard input, one per line: `FLAGS<TAB>PATTERN<TAB>SUBJECT<TAB>START`, the pattern and the
//! subject as UTF-16 code units in decimal, separated by commas. See `tools/compare_with_node.py`.

fn main() {
    ecmascript_regex::check::run_lines();
}
