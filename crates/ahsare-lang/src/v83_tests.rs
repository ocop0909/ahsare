//! Tests for docs/DESIGN_V83.md: the interpreter's regular expressions with fewer steps of
//! their own: a greedy loop over one character read in one go, a match's group read without
//! a list or a search, with the matches, errors and step limit of before; patterns that
//! never go back, matched in one pass.

use crate::aot_dyn_tests::{assert_same_run, native_toolchain_ready};

fn python(src: &str) -> String {
    format!("{src}{}\n", crate::lexer::PYTHON_RULES_LINE)
}

const SRC: &str = "import re\npat = re.compile(r\"(\\d+)-(\\d+) (\\w*)x* user=(\\w+?) (.*)$\")\nfor line in [\"12-34 abxx user=u7 rest of it\", \"1-2  user=q z\", \"no match\", \"9-9 éçx user=ü9 \"]:\n    m = pat.match(line)\n    if m:\n        print(m.group(1), m.group(3), m.group(4), m[5], m.groups(), m.span(3))\n    else:\n        print(None)\nprint(re.findall(r\"a*b\", \"aaab b aab ab\"), re.findall(r\"[a-z]+\", \"one two, ÜÇ three\"), re.sub(r\"\\s+\", \" \", \"a   b \\t c\"))\nprint(re.match(r\"(a*)*b\", \"aaab\").group(0), re.search(r\"(?<=x)y+\", \"xyyy\").group(), re.match(r\"(?i)A+\", \"aAa\").group())\ntry:\n    re.match(r\"(\\w+)\", \"ab\").group(7)\nexcept Exception as e:\n    print(\"E\", type(e).__name__, e)\nprint(f\"{3:04d}|{2.5:>8.2f}|{'ab':*^6}|\")\n";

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
            "12 abxx u7 rest of it ('12', '34', 'abxx', 'u7', 'rest of it') (6, 10)",
            "1  q z ('1', '2', '', 'q', 'z') (4, 4)",
            "None",
            "9 éçx ü9  ('9', '9', 'éçx', 'ü9', '') (4, 7)",
            "['aaab', 'b', 'aab', 'ab'] ['one', 'two', 'three'] a b c",
            "aaab yyy aAa",
            "E IndexError no such group",
            "0003|    2.50|**ab**|",
        ]
    );
}

#[test]
fn a_whole_number_in_a_width_reads_as_the_format_does() {
    let specs = [
        "1", "2", "02", "5", "05", "007", "12", "012", "99", "099", "120", "0120", "5d", "05d",
        "00", "000",
    ];
    let numbers = [0, 1, -1, 7, -7, 42, -42, 12345, -12345, i64::MAX, i64::MIN];
    for spec in specs {
        for n in numbers {
            let fast = crate::stdlib::whole_in_width(n, spec).map(|t| t.as_str().to_string());
            let slow = crate::stdlib::format_value(&crate::Value::Int(n), spec).ok();
            assert_eq!(fast, slow, "{n} in {spec}");
        }
    }
    for spec in ["", "0", "1000", ">5", "5x", ".2f"] {
        assert!(crate::stdlib::whole_in_width(3, spec).is_none(), "{spec}");
    }
}

#[test]
fn groups_and_helpers_called_without_the_search_by_name_answer_as_before() {
    let src = format!(
        "import re\nm = re.match(r\"(?P<y>\\d+)-(\\d+)\", \"12-34\")\nprint(m.group(1), m.group(\"y\"), m.group(0), m.group(2), str(True), 5 | 2)\ntry:\n    print(m.group(9))\nexcept Exception as e:\n    print(type(e).__name__, e)\n{}\n",
        crate::lexer::PYTHON_RULES_LINE
    );
    let out = crate::run_source(&src).stdout;
    assert_eq!(out, ["12 12 12-34 34 True 7", "IndexError no such group"]);
}

#[test]
fn patterns_matched_in_one_pass_answer_as_python() {
    // The first patterns never need to go back; the last ones do, and keep the old way.
    let src = format!(
        "import re\nfor p, t in [(r\"(\\d+)-(\\d+) (\\w+)=(\\w*)\", \"12-34 ab=\"), (r\"[a-c]+x{{2}}\\b\", \"abcxx y\"), (r\"\\d{{2,3}}-\", \"1234-\"), (r\"\\w+\\d\", \"ab12\"), (r\"a*a\", \"aaa\"), (r\".*-\", \"a-b-c\"), (r\"\\d+$\", \"12\\n\")]:\n    m = re.match(p, t)\n    s = re.search(p, t)\n    print(m and (m.group(0), m.groups(), m.span()), s and s.span(), re.fullmatch(p, t) is not None, re.findall(p, t))\n{}\n",
        crate::lexer::PYTHON_RULES_LINE
    );
    let out = crate::run_source(&src).stdout;
    assert_eq!(
        out,
        [
            "('12-34 ab=', ('12', '34', 'ab', ''), (0, 9)) (0, 9) True [('12', '34', 'ab', '')]",
            "('abcxx', (), (0, 5)) (0, 5) False ['abcxx']",
            "None (1, 5) False ['234-']",
            "('ab12', (), (0, 4)) (0, 4) True ['ab12']",
            "('aaa', (), (0, 3)) (0, 3) True ['aaa']",
            "('a-b-', (), (0, 4)) (0, 4) False ['a-b-']",
            "('12', (), (0, 2)) (0, 2) False ['12']",
        ]
    );
}

#[test]
fn a_match_no_name_holds_is_filled_again_and_one_held_is_not() {
    let src = format!(
        "import re\np = re.compile(r\"(\\w)(\\d)\")\nkept = []\nfor t in [\"a1\", \"b2\", \"c3\", \"d4\"]:\n    m = p.match(t)\n    if t in (\"a1\", \"c3\"):\n        kept.append(m)\nprint([k.group(1) for k in kept], m.group(0), m.groups())\nx = p.match(\"e5\")\ny = p.match(\"f6\")\nz = p.match(\"g7\")\nprint(x.group(0), y.group(0), z.group(0), x is y, y is z)\n{}\n",
        crate::lexer::PYTHON_RULES_LINE
    );
    let out = crate::run_source(&src).stdout;
    assert_eq!(out, ["['a', 'c'] d4 ('d', '4')", "e5 f6 g7 False False"]);
}
