#!/usr/bin/env python3
# Copyright 2026 olivetty (https://github.com/olivetty)
# SPDX-License-Identifier: MIT
"""Compare this engine with Node's RegExp, case by case.

    cargo build --release --example lines
    python3 -I tools/compare_with_node.py target/release/examples/lines NODE fuzz [--seed N] [--patterns N] [--subjects N]
    python3 -I tools/compare_with_node.py target/release/examples/lines NODE cases FILE

A case is (flags, pattern, subject, start). `fuzz` makes random patterns (groups, named groups, backreferences, the four
lookarounds, lazy and bounded repeats, classes, `\\p{..}`, flags `imsuyv`) and random subjects with astral characters; `cases`
reads a file of cases, one per line, in the format of `examples/lines.rs`. Both give the engine and Node the same cases
and compare the answers: `E` the pattern or flags are refused, `N` no match, `M` the groups, `X` the engine's budget
ran out (this engine only: Node has no such answer). A difference is printed once for each pattern.

Two kinds of difference are left out, because Node (V8) is the one that departs from the specification there: a match
that starts or ends inside a surrogate pair with `u` or `v` (the specification matches whole code points), and the
cases below under KNOWN, which test262 settles the other way (`built-ins/RegExp/unicodeSets/` and `regexp-modifiers/`).
Work files go to the folder given by `--work`.
"""
import argparse
import collections
import os
import random
import re
import resource
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))

PROBES = ["", "a", "abc", "ABC", "aBc", "abcabc", "foo bar", "  x  ", "line1\nline2", "a\r\nb", "0123456789",
          "\u00e9", "\u017f", "\u212a", "k", "K", "s", "S", "\U0001F600", "a\U0001F600b", "\ud83d", "\ude00",
          "\ud83d\ude00x", "x\u2028y", "\u01c5", "\u00df", "\u0130", "\u0131", "\u0345", "_", "a_b-c d", "<a>b</a>",
          "aaaaaaaaaaaaaaaaaaaaaaaa!"]

# Where Node is known to differ from the specification, by what the pattern holds (see the docstring).
KNOWN = [
    (re.compile(r"\\[pPq]\{|\[\^|--|&&"), "v"),  # `v` with `i`: sets fold before they are combined and matched
    (re.compile(r"\(\?-?[ims]+(-[ims]+)?:"), ""),    # an inline modifier inside an alternation under `i`
]


def dec(csv):
    return [int(x) for x in csv.split(",")] if csv else []


def enc(units):
    return ",".join(str(u) for u in units)


def show(units):
    return "".join(chr(u) if 32 <= u < 127 else "\\u%04x" % u for u in units)


def u16(text):
    raw = text.encode("utf-16-le", "surrogatepass")
    return [raw[i] | (raw[i + 1] << 8) for i in range(0, len(raw), 2)]


def no_core():
    resource.setrlimit(resource.RLIMIT_CORE, (0, 0))


ALPHA = "abcABC01 _-\n\u00e9\u017f\u212a\U0001F600"
LITS = list("abcABC01 _-é.") + ["\\.", "\\*", "\\n", "\\u0061", "\\x41", "\\u{1F600}", "\\ud83d", "\\u212a", "ſ"]
CLASSES = ["\\d", "\\D", "\\w", "\\W", "\\s", "\\S", ".", "[abc]", "[^abc]", "[a-c]", "[^a-c0-1]", "[\\d\\s]", "[\\w-]",
           "[a\\-c]", "[\\b]", "[]", "[^]", "[A-Z]", "[\\u0061-\\u0063]", "[\\p{L}]", "\\p{Lu}", "\\P{L}"]


def atom(r, depth, groups):
    k = r.random()
    if depth <= 0 or k < 0.35:
        return r.choice(LITS)
    if k < 0.55:
        return r.choice(CLASSES)
    if k < 0.62:
        return r.choice(["^", "$", "\\b", "\\B"])
    if k < 0.68 and groups[0] > 0:
        return "\\%d" % r.randint(1, groups[0])
    if k < 0.72 and groups[1]:
        return "\\k<%s>" % r.choice(groups[1])
    inner = alternation(r, depth - 1, groups)
    k2 = r.random()
    if k2 < 0.40:
        groups[0] += 1
        return "(" + inner + ")"
    if k2 < 0.50:
        name = "n%d" % (len(groups[1]) + 1)
        groups[0] += 1
        groups[1].append(name)
        return "(?<%s>%s)" % (name, inner)
    if k2 < 0.70:
        return "(?:" + inner + ")"
    if k2 < 0.80:
        return "(?=" + inner + ")"
    if k2 < 0.88:
        return "(?!" + inner + ")"
    if k2 < 0.94:
        return "(?<=" + inner + ")"
    return "(?<!" + inner + ")"


def quantifier(r):
    if r.random() < 0.55:
        return ""
    return r.choice(["*", "+", "?", "{2}", "{1,3}", "{0,2}", "{2,}"]) + ("?" if r.random() < 0.3 else "")


def sequence(r, depth, groups):
    return "".join(atom(r, depth, groups) + quantifier(r) for _ in range(r.randint(1, 4)))


def alternation(r, depth, groups):
    n = 1 if r.random() < 0.7 else r.randint(2, 3)
    return "|".join(sequence(r, depth, groups) for _ in range(n))


def fuzz_cases(r, patterns, subjects):
    cases = []
    for _ in range(patterns):
        pat = alternation(r, 3, [0, []])
        flags = "".join(f for f in "imsuy" if r.random() < 0.25)
        if r.random() < 0.08:
            flags = flags.replace("u", "") + "v"
        for _ in range(subjects):
            s = "".join(r.choice(ALPHA) for _ in range(r.randint(0, 12)))
            cases.append((flags, u16(pat), u16(s), r.choice([0, 0, 1, 2])))
    return cases


def mid_pair(s, i):
    return 0 < i < len(s) and 0xD800 <= s[i - 1] < 0xDC00 and 0xDC00 <= s[i] < 0xE000


def run_engines(engine, node, cases, work, tag):
    os.makedirs(work, exist_ok=True)
    path = os.path.join(work, tag + ".cases")
    with open(path, "w") as out:
        for flags, pat, subj, start in cases:
            out.write("%s\t%s\t%s\t%d\n" % (flags, enc(pat), enc(subj), start))
    r = subprocess.run([engine], stdin=open(path), capture_output=True, text=True, preexec_fn=no_core)
    if r.returncode != 0:
        print("engine died with status", r.returncode, r.stderr[-300:])
    ours = r.stdout.split("\n")
    answers = os.path.join(work, tag + ".node")
    subprocess.run([node, os.path.join(HERE, "node_side.js"), path, answers], check=True)
    return ours, open(answers).read().split("\n")


def inside_a_pair(case, answer):
    flags, _, subj, _ = case
    if not ("u" in flags or "v" in flags) or not answer.startswith("M\t"):
        return False
    for group in answer[2:].split(";"):
        if group != "-" and any(mid_pair(subj, int(x)) for x in group.split(",")):
            return True
    return False


def known(case):
    flags, pat, _, _ = case
    text = "".join(chr(u) if u < 0x110000 else "?" for u in pat)
    for rx, needs in KNOWN:
        if rx.search(text) and (needs == "" or needs in flags) and ("i" in flags):
            return True
    return False


def compare(cases, ours, node):
    kinds = collections.Counter()
    bad = []
    for i, case in enumerate(cases):
        a, b = ours[i], node[i]
        if a == b:
            kinds["same " + a[:1]] += 1
        elif inside_a_pair(case, b):
            kinds["left out: Node answers inside a surrogate pair"] += 1
        elif known(case):
            kinds["left out: Node departs from test262 (KNOWN)"] += 1
        else:
            kinds["DIFFER engine %s, node %s" % (a[:1], b[:1])] += 1
            bad.append((case, a, b))
    print("%d cases" % len(cases))
    for k, v in sorted(kinds.items()):
        print("  %-52s %d" % (k, v))
    seen = set()
    for (flags, pat, subj, start), a, b in bad:
        key = (show(pat), flags)
        if key in seen:
            continue
        seen.add(key)
        if len(seen) > 40:
            break
        print("-- /%s/%s  subject %r  start %d\n   engine: %s | node: %s" % (
            show(pat), flags, show(subj), start, a.replace("\t", " "), b.replace("\t", " ")))
    return not bad


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("engine")
    ap.add_argument("node")
    ap.add_argument("mode", choices=["cases", "fuzz"])
    ap.add_argument("files", nargs="*")
    ap.add_argument("--seed", type=int, default=1)
    ap.add_argument("--patterns", type=int, default=20000)
    ap.add_argument("--subjects", type=int, default=12)
    ap.add_argument("--work", default="out")
    args = ap.parse_args()
    rnd = random.Random(args.seed)
    if args.mode == "cases":
        cases = []
        for path in args.files:
            for line in open(path):
                flags, pat, subj, start = line.rstrip("\n").split("\t")
                cases.append((flags, dec(pat), dec(subj), int(start)))
    else:
        cases = fuzz_cases(rnd, args.patterns, args.subjects)
        cases = [c for c in cases if c[3] <= len(c[2]) and not (("u" in c[0] or "v" in c[0]) and mid_pair(c[2], c[3]))]
    ours, node = run_engines(args.engine, args.node, cases, args.work, args.mode + str(args.seed))
    sys.exit(0 if compare(cases, ours, node) else 1)


if __name__ == "__main__":
    main()
