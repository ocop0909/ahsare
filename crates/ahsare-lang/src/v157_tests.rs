//! Tests for docs/DESIGN_V157.md: built programs hand threads records of plain values too
//! (a Python object whose fields are numbers and texts, a call on `self`), where nothing
//! between the work ahead and its use changes one in place, and print what one core prints.

use crate::aot_dyn_tests::{assert_same_run_env, native_toolchain_ready};

fn python(src: &str) -> String {
    format!("{src}{}\n", crate::lexer::PYTHON_RULES_LINE)
}

/// Every parallel site spread over four threads at once, whatever its size.
const EAGER: &[(&str, &str)] = &[("AHSARE_PAR_EAGER", "1"), ("AHSARE_THREADS", "4")];

const CLASSES: &str = "class P:\n    def __init__(self, name, age):\n        self.name = name\n        self.age = age\n    def score(self, k):\n        h = 0\n        for j in range(20):\n            h = (h * 31 + self.age + len(self.name) + j + k) % 1000003\n        return h\n    def bad(self):\n        return 100 // (self.age % 7)\nclass Box:\n    def __init__(self, p, items):\n        self.p = p\n        self.items = items\ndef score(p):\n    return p.score(1) + p.age\ndef inner(b):\n    return b.p.score(2) + len(b.items)\npeople = [P(\"n\" + str(i), (i * 7) % 90) for i in range(300)]\ncfg = P(\"cfg\", 5)\n";

const PROGRAMS: &[&str] = &[
    // A comprehension, a sum, a loop that adds up, a call on a record the loop does not walk.
    "print(sum([score(p) for p in people]))\nprint(sum(p.score(3) for p in people))\nt = 0\nfor p in people:\n    t += score(p)\nprint(t, sum([cfg.score(x) for x in range(300)]))\n",
    // A body that changes the records in place: only plain values go to threads.
    "t = 0\nfor p in people:\n    t += score(p)\n    people[(p.age + 1) % 300].age += 1\nprint(t, sum(p.age for p in people))\nout = []\nfor p in people:\n    out.append(score(p))\n    p.name = p.name + \"x\"\nprint(sum(out))\n",
    // A record that holds a list, and errors in order.
    "boxes = [Box(p, [1, 2]) for p in people]\nprint(sum([inner(b) for b in boxes]))\ntry:\n    print(sum([p.bad() for p in people]))\nexcept ZeroDivisionError:\n    print(\"stopped\")\n",
];

#[test]
fn records_on_every_core_print_what_one_core_prints() {
    if !native_toolchain_ready() {
        return;
    }
    for p in PROGRAMS {
        let src = python(&format!("{CLASSES}{p}"));
        assert_same_run_env(&src, EAGER);
        assert_same_run_env(&src, &[("AHSARE_THREADS", "1")]);
    }
}
