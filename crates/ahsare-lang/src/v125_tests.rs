//! Tests for docs/DESIGN_V125.md: a built loop over a list held in a name whose body changes
//! lists in place (`out.append(f(x))`) works its call out ahead, and takes a value worked
//! out ahead only while the element the loop reads is the one it was worked out from.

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

const WORK: &str = "def work(n):\n    s = 0\n    for k in range(50):\n        s = (s * 31 + n + k) % 1000003\n    return s\ndef tw(t):\n    return work(len(t)) + ord(t[0])\n";

const PROGRAMS: &[&str] = &[
    // The usual map written as a loop: a list in a name, results appended.
    "xs = [i * 3 for i in range(300)]\nout = []\nfor x in xs:\n    out.append(work(x))\nwords = [str(i) * (1 + i % 5) for i in range(200)]\nlens = []\nfor w in words:\n    lens.append(tw(w))\nprint(sum(out), out[:3], sum(lens))\n",
    // The body puts other values in slots the loop reaches later, and pops and inserts.
    "nums = list(range(400))\nres = []\nk = 0\nfor x in nums:\n    res.append(work(x))\n    k += 1\n    if k < 400 and k % 3 == 0:\n        nums[k] = 7\nprint(sum(res))\nys = list(range(300))\nr2 = []\nfor y in ys:\n    r2.append(work(y))\n    if len(ys) > 200:\n        ys.pop()\n    if y == 5:\n        ys.insert(10, 99)\nprint(len(r2), sum(r2))\n",
    // The loop's own list grows while it runs.
    "zs = [1, 2, 3]\nacc = []\nfor z in zs:\n    acc.append(work(z))\n    if len(zs) < 200:\n        zs.append(z + 3)\nprint(len(acc), sum(acc))\n",
    // An error in the middle stops where one core stops.
    "def half(x):\n    return 100 // (x % 7)\nvals = [i + 1 for i in range(200)]\ngot = []\ntry:\n    for v in vals:\n        got.append(half(v))\nexcept ZeroDivisionError:\n    print(\"stopped after\", len(got))\n",
];

#[test]
fn append_loops_on_every_core_print_what_one_core_prints() {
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
fn append_loops_are_taken_and_check_their_element() {
    let c = dynamic_c(&python(&format!("{WORK}{}", PROGRAMS[0])));
    assert_eq!(c.matches("ahs_par_window(it").count(), 2, "two loops");
    assert!(c.contains("ahs_par_same("), "the element is checked before a value is taken");
}

#[test]
fn a_call_reading_a_list_the_body_changes_is_not_taken() {
    // `f` reads the list the body appends to.
    let src = python(&format!(
        "{WORK}seen = []\ndef f(x):\n    return work(x) + len(seen)\nxs = list(range(50))\nfor x in xs:\n    seen.append(f(x))\nprint(sum(seen))\n"
    ));
    assert!(!dynamic_c(&src).contains("ahs_par_window(it"));
}
