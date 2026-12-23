//! Tests for docs/DESIGN_V79.md: Python's `re` in built programs, matched as the interpreter
//! matches it (pyre.rs), with the same match maps and the same errors.

use crate::aot_dyn_tests::{assert_same_run, native_toolchain_ready};

fn python(src: &str) -> String {
    format!("{src}{}\n", crate::lexer::PYTHON_RULES_LINE)
}

const BUILT: &[&str] = &[
    // A log parser: a compiled pattern, its groups, a count by user.
    "import re\npat = re.compile(r\"(\\d+)-(\\d+)-(\\d+) (\\w+) user=(\\w+) ms=(\\d+)\")\ntotal = {}\nfor i in range(300):\n    line = f\"2024-01-{i % 28 + 1:02d} {['INFO', 'WARN', 'ERROR'][i % 3]} user=u{i % 7} ms={i % 97}\"\n    m = pat.match(line)\n    if m and m.group(4) != \"INFO\":\n        total[m.group(5)] = total.get(m.group(5), 0) + int(m.group(6))\nprint(total, re.findall(r\"[a-z]+\", \"two words, é and x1\"))\n",
    // Named groups, groupdict, m[1], spans, sub with names and with a function, split, subn.
    "import re\np = re.compile(r\"(?P<y>\\d{4})-(?P<m>\\d\\d)(-(?P<d>\\d\\d))?\")\nfor t in [\"on 2024-05-06 and 2023-01\", \"none\"]:\n    m = p.search(t)\n    if m:\n        print(m.groupdict(), m[\"y\"], m[1], m.group(\"m\", \"d\"), m.groups(\"-\"), m.span(3), m.start(\"y\"), m.end())\n    print([x.groupdict() for x in p.finditer(t)], p.sub(r\"\\g<d>/\\g<m>/\\g<y>\", t), p.findall(t))\nprint(re.sub(r\"(a)(b)?\", lambda m: m.group(1).upper() + (m.group(2) or \"-\"), \"ab a ab\"))\nprint(re.split(r\"(,)|;\", \"a,b;c\"), re.subn(r\"\\d\", \"#\", \"a1b22\", count=2), re.escape(\"a.b*c?\"))\n",
    // Look-arounds, back references, flags, anchors, empty matches, text that is not ASCII.
    "import re\nprint(re.findall(r\"(?<=\\$)\\d+\", \"cost $12 and $3\"), re.findall(r\"\\b\\w+(?!ing)\\b\", \"sing go\"), re.findall(r\"(\\w)\\1\", \"aabbcd\"))\nprint(re.findall(r\"(?i)héllo\", \"HÉLLO héllo\"), re.findall(r\"^\\w\", \"a\\nb\", re.M), re.findall(r\"a.b\", \"a\\nb\", re.S), re.findall(r\"x*\", \"ab\"))\nprint(re.fullmatch(r\"a|ab\", \"ab\"), bool(re.match(r\"\\Aa\\Z\", \"a\")), [m.span() for m in re.finditer(r\"\\b\\w\", \"hi thére, you\")])\n",
    // Errors, each taken by `try`: a bad pattern, a bad replacement, a missing group, a pattern
    // that backtracks without end.
    "import re\nfor p in [\"(\", \"a**\", \"[b-a]\", \"\\\\q\", \"(?P<x>a)(?P=y)\", \"\\\\x4\"]:\n    try:\n        re.compile(p)\n    except Exception as e:\n        print(\"E\", e)\nfor r in [r\"\\9\", r\"\\g<nope>\", r\"\\q\"]:\n    try:\n        print(re.sub(r\"(a)\", r, \"ab\"), re.sub(r\"(a)\", r, \"zz\"))\n    except Exception as e:\n        print(\"E\", e)\nm = re.search(r\"(\\w+)=(\\d+)?\", \"k=\")\nfor g in [2, 3, \"nope\"]:\n    try:\n        print(m[g])\n    except Exception as e:\n        print(\"E\", e)\ntry:\n    re.match(r\"(a|aa)+$\", \"a\" * 30 + \"b\")\nexcept Exception as e:\n    print(\"E\", e)\n",
];

#[test]
fn built_programs_match_as_the_interpreter_does() {
    if !native_toolchain_ready() {
        return;
    }
    for src in BUILT {
        assert_same_run(&python(src));
    }
}

#[test]
fn the_interpreter_prints_what_python_prints() {
    let out = crate::run_source(&python(BUILT[1])).stdout;
    assert_eq!(
        out[0],
        "{'y': '2024', 'm': '05', 'd': '06'} 2024 2024 ('05', '06') ('2024', '05', '-06', '06') (10, 13) 3 13"
    );
    assert_eq!(out[3], "Ab A- Ab");
    assert_eq!(
        out[4],
        "['a', ',', 'b', None, 'c'] ('a#b#2', 2) a\\.b\\*c\\?"
    );
}
