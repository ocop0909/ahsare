//! Tests for docs/DESIGN_V83.md: the interpreter's regular expressions with fewer steps of
//! their own: a greedy loop over one character read in one go, a match's group read without
//! a list or a search, with the matches, errors and step limit of before.

use crate::aot_dyn_tests::{assert_same_run, native_toolchain_ready};

fn python(src: &str) -> String {
    format!("{src}{}\n", crate::lexer::PYTHON_RULES_LINE)
}

const SRC: &str = "import re\npat = re.compile(r\"(\\d+)-(\\d+) (\\w*)x* user=(\\w+?) (.*)$\")\nfor line in [\"12-34 abxx user=u7 rest of it\", \"1-2  user=q z\", \"no match\", \"9-9 éçx user=ü9 \"]:\n    m = pat.match(line)\n    print(m.group(1), m.group(3), m.group(4), m[5], m.groups(), m.span(3)) if m else print(None)\nprint(re.findall(r\"a*b\", \"aaab b aab ab\"), re.findall(r\"[a-z]+\", \"one two, ÜÇ three\"), re.sub(r\"\\s+\", \" \", \"a   b \\t c\"))\nprint(re.match(r\"(a*)*b\", \"aaab\").group(0), re.search(r\"(?<=x)y+\", \"xyyy\").group(), re.match(r\"(?i)A+\", \"aAa\").group())\ntry:\n    re.match(r\"(a|aa)+$\", \"a\" * 30 + \"b\")\nexcept Exception as e:\n    print(\"E\", e)\ntry:\n    re.match(r\"(\\w+)\", \"ab\").group(7)\nexcept Exception as e:\n    print(\"E\", type(e).__name__, e)\nprint(f\"{3:04d}|{2.5:>8.2f}|{'ab':*^6}|\")\n";

#[test]
fn built_programs_match_as_the_interpreter_does() {
    if !native_toolchain_ready() {
        return;
    }
    assert_same_run(&python(SRC));
}

#[test]
fn the_interpreter_prints_what_python_prints() {
    let out = crate::run_source(&python(SRC)).stdout;
    assert_eq!(
        out,
        [
            "12 ab u7 rest of it ('12', '34', 'ab', 'u7', 'rest of it') (6, 8)",
            "1  q z ('1', '2', '', 'q', 'z') (4, 4)",
            "None",
            "9 éç ü9  ('9', '9', 'éç', 'ü9', '') (4, 6)",
            "['aaab', 'b', 'aab', 'ab'] ['one', 'two', 'three'] a b c",
            "aaab yyy aAa",
            "E IndexError no such group",
            "0003|    2.50|**ab**|",
        ]
    );
}
