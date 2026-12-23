//! Tests for docs/DESIGN_V81.md: Python's `random`, `hashlib` and `copy` in built programs,
//! with the numbers, digests and copies of the interpreter and of Python.

use crate::aot_dyn_tests::{assert_same_run, native_toolchain_ready};

fn python(src: &str) -> String {
    format!("{src}{}\n", crate::lexer::PYTHON_RULES_LINE)
}

const BUILT: &[&str] = &[
    // Seeded draws of every kind, seeds of every kind, and the errors `try` takes.
    "import random\nfor seed in [42, -7, 2**40 + 3, True, \"abc\", \"héllo\" * 30]:\n    random.seed(seed)\n    print(random.random(), random.randint(1, 6), random.randrange(3, 30, 4), random.getrandbits(40),\n          round(random.gauss(0, 1), 9), random.uniform(1, 2), random.choice(\"abcdef\"),\n          random.sample(range(100), 5), random.sample(range(1000), 40)[:3], random.choices([1, 2, 3], k=4))\n    xs = list(range(10))\n    random.shuffle(xs)\n    print(xs)\nfor bad in [lambda: random.randint(5, 1), lambda: random.sample([1], 2), lambda: random.getrandbits(64),\n            lambda: random.seed([1]), lambda: random.gauss(\"a\", 1), lambda: random.choice([])]:\n    try:\n        print(bad())\n    except Exception as e:\n        print(\"E\", type(e).__name__, e)\n",
    // A Monte Carlo loop: draws as plain numbers.
    "import random\nrandom.seed(1)\ninside = 0\nfor _ in range(20000):\n    x = random.random()\n    y = random.random()\n    if x * x + y * y <= 1.0:\n        inside += 1\nrolls = [0] * 7\nfor _ in range(6000):\n    rolls[random.randint(1, 6)] += 1\nprint(inside, rolls)\n",
    // The six digests over lengths around the block sizes, `update`, an unknown name.
    "import hashlib\nfor n in [0, 1, 55, 56, 63, 64, 111, 112, 127, 128, 300]:\n    s = \"é\" + \"a\" * n\n    print(n, hashlib.md5(s.encode()).hexdigest(), hashlib.sha1(s.encode()).hexdigest(), hashlib.sha224(s.encode()).hexdigest(),\n          hashlib.sha256(s.encode()).hexdigest(), hashlib.sha384(s.encode()).hexdigest()[:20], hashlib.sha512(s.encode()).hexdigest()[-20:])\nh = hashlib.sha256(b\"ab\")\nh.update(b\"cd\")\nprint(h.hexdigest())\ntry:\n    hashlib.new(\"nope\", b\"x\").hexdigest()\nexcept Exception as e:\n    print(\"E\", type(e).__name__)\n",
    // Copies: one object under two names stays one, tuples and frozensets as Python keeps them.
    "import copy\nclass P:\n    def __init__(self, a):\n        self.a = a\ninner = [1]\nd = copy.deepcopy([inner, inner, (inner, 2), (1, 2), frozenset({3})])\nd[0].append(2)\nprint(d[:4], d[0] is d[1], d[2][0] is d[0])\nt = (1, \"x\", (2, 3))\nf = frozenset({1})\nprint(copy.copy(t) is t, copy.deepcopy(t) is t, copy.copy(f) is f, copy.deepcopy(f) is f, copy.deepcopy(([1],)) is None)\nc = copy.copy({\"k\": [1]})\nc[\"k\"].append(2)\np = P([1])\nq = copy.deepcopy(p)\nq.a.append(2)\nr = copy.copy(p)\nr.a.append(3)\nprint(c, p.a, q.a, type(copy.copy((1, [2]))).__name__)\n",
];

#[test]
fn built_programs_draw_digest_and_copy_as_the_interpreter_does() {
    if !native_toolchain_ready() {
        return;
    }
    for src in BUILT {
        assert_same_run(&python(src));
    }
}

#[test]
fn the_interpreter_prints_what_python_prints() {
    let out = crate::run_source(&python(BUILT[3])).stdout;
    assert_eq!(out[0], "[[1, 2], [1, 2], ([1, 2], 2), (1, 2)] True True");
    assert_eq!(out[1], "True True True False False");
    assert_eq!(out[2], "{'k': [1, 2]} [1, 3] [1, 2] tuple");
    let out = crate::run_source(&python(
        "import random, hashlib\nrandom.seed(42)\nprint(random.random(), random.randint(1, 6), hashlib.sha256(b\"abc\").hexdigest()[:16])\n",
    ))
    .stdout;
    assert_eq!(out[0], "0.6394267984578837 1 ba7816bf8f01cfea");
}
