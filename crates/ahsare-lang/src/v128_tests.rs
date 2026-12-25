//! Tests for docs/DESIGN_V128.md: a built `for k, v in m.items()` loop whose call works on
//! `v` works the call out ahead on every core, over the map's values.

use crate::aot_dyn_tests::{assert_same_run_env, native_toolchain_ready};

fn python(src: &str) -> String {
    format!("{src}{}\n", crate::lexer::PYTHON_RULES_LINE)
}

fn dynamic_c(src: &str) -> String {
    let tokens = crate::lexer::lex(src).unwrap();
    let program = crate::parser::parse(&tokens).unwrap();
    crate::checker::check_program(&program).unwrap();
    crate::aot_dyn::emit_dynamic_c99(&program, "t.ahs").unwrap()
}

/// Every parallel site spread over four threads at once, whatever its size.
const EAGER: &[(&str, &str)] = &[("AHSARE_PAR_EAGER", "1"), ("AHSARE_THREADS", "4")];

const WORK: &str = "def work(n):\n    s = 0\n    for k in range(50):\n        s = (s * 31 + n + k) % 1000003\n    return s\n";

const PROGRAMS: &[&str] = &[
    // Values that are numbers and texts; results appended, summed, under an `if`.
    "d = {\"k\" + str(i): i * 7 for i in range(300)}\nt = 0\nout = []\nfor k, v in d.items():\n    t += work(v)\n    if v % 3 == 1:\n        out.append(work(v + 1))\nnames = {i: \"n\" * (1 + i % 9) for i in range(200)}\nu = 0\nfor k, v in names.items():\n    u += work(len(v)) + k\nprint(t, len(out), sum(out), u)\n",
    // The body sets values the loop reaches later, and takes keys out.
    "m = {i: i for i in range(300)}\nr = []\nfor k, v in m.items():\n    r.append(work(v))\n    if k + 1 in m:\n        m[k + 1] = 5\nprint(sum(r))\nq = {i: i * 2 for i in range(200)}\nr2 = []\nfor k, v in q.items():\n    r2.append(work(v))\n    if k + 3 in q:\n        q.pop(k + 3)\nprint(len(r2), sum(r2), len(q))\n",
    // A list of pairs held in a name whose pairs the body changes ahead of the loop.
    "rows = [[i, i * 3] for i in range(250)]\nres = []\nfor a, b in rows:\n    res.append(work(b))\n    if a + 2 < len(rows):\n        rows[a + 2][1] = 7\nprint(sum(res))\n",
    // Values that are lists are never worked out ahead; an error stops in order.
    "lists = {i: [i] for i in range(100)}\nz = 0\nfor k, v in lists.items():\n    z += work(len(v))\n    v.append(1)\nprint(z)\ndef half(x):\n    return 100 // (x % 7)\nh = {i: i + 1 for i in range(200)}\ngot = []\ntry:\n    for k, v in h.items():\n        got.append(half(v))\nexcept ZeroDivisionError:\n    print(\"stopped after\", len(got))\n",
];

#[test]
fn map_item_loops_on_every_core_print_what_one_core_prints() {
    if !native_toolchain_ready() {
        return;
    }
    for p in PROGRAMS {
        let src = python(&format!("{WORK}{p}"));
        assert_same_run_env(&src, EAGER);
        assert_same_run_env(&src, &[("AHSARE_THREADS", "1")]);
    }
}

#[test]
fn map_item_loops_work_over_the_values() {
    let c = dynamic_c(&python(&format!("{WORK}{}", PROGRAMS[0])));
    assert!(c.contains("ahs_par_seconds(it"), "the second of each pair `items` gives");
    assert!(c.contains("ahs_par_window(vals"), "worked out ahead over the values");
    // Ahsare's own `for k, v in m` walks the map by its keys.
    let src = "fn work(n):\n    let s = 0\n    for k in 0..50:\n        s = (s * 31 + n + k) % 1000003\n    return s\nlet m = {\"a\": 1, \"b\": 2}\nlet t = 0\nfor k, v in m:\n    t += work(v)\nprint(t)\n";
    assert!(dynamic_c(src).contains("? ahs_m_values("), "the values listed beside the keys");
}

#[test]
fn a_call_on_the_key_and_value_is_not_taken_as_a_value_loop() {
    // The call reads the key too, which changes on every pass.
    let src = python(&format!(
        "{WORK}d = {{i: i for i in range(50)}}\nt = 0\nfor k, v in d.items():\n    t += work(v + k)\nprint(t)\n"
    ));
    let c = dynamic_c(&src);
    assert!(!c.contains("? ahs_m_values(") && !c.contains("ahs_par_seconds(it"));
}
