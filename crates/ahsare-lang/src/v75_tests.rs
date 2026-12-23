//! Tests for docs/DESIGN_V75.md: built programs spread comprehensions, `map`, generators and
//! `for` loops (also a call under an `if`) over every core with one core's output; a counter
//! `i += 1` in a function stays a plain number; Python's `a % b` takes one division; a
//! function that gives a script name a value is not taken as changing nothing.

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
    // A comprehension, a filter, map, a generator in sum and max.
    "xs = [work(i) for i in range(300) if i % 3 != 1]\nprint(len(xs), xs[:3], sum(xs))\nprint(sum(map(work, range(200))), max(work(i) for i in range(100)))\n",
    // A comprehension inside another, and one over a list of texts read from a script name.
    "WORDS = [\"ab\", \"cde\", \"f\"]\nLETTERS = \"xyz\"\ndef tag(w, i):\n    return w + LETTERS[i % 3] + str(len(w))\ngrid = [[work(i * j) for j in range(20)] for i in range(20)]\nprint(sum(sum(r) for r in grid))\nprint([tag(w, i) for i in range(3) for w in WORDS][:4], [tag(w, 1) for w in WORDS])\n",
    // A loop whose call is worked out ahead, and one whose call is under an `if`.
    "t = 0\nfor i in range(400):\n    t += work(i)\nu = []\nfor i in range(400):\n    if i % 7 == 2:\n        u.append(work(i))\nprint(t, len(u), u[-2:])\n",
    // Errors: caught in the middle of a comprehension and of a loop, the first one in order.
    "def bad(n):\n    return 100 // (n % 9)\ntry:\n    print([bad(i) for i in range(1, 300)])\nexcept ZeroDivisionError as e:\n    print(\"caught\", e)\nv = 0\ntry:\n    for i in range(1, 300):\n        if i > 3:\n            v += bad(i)\nexcept ZeroDivisionError:\n    print(\"loop stopped at\", v)\nprint([bad(i) for i in range(10, 17)])\n",
    // A function that counts its calls in a script name stays on one core.
    "counter = 0\ndef bump(x):\n    global counter\n    counter += 1\n    return counter + x\nprint([bump(i) for i in range(100)][-3:], counter)\n",
    // An error nobody catches: the same first line and the lines before it.
    "def bad(n):\n    return 100 // (n % 50)\nprint(\"before\")\nprint(sum(bad(i) for i in range(1, 200)))\n",
];

#[test]
fn built_programs_on_every_core_print_what_one_core_prints() {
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
fn the_forms_are_taken() {
    let c = dynamic_c(&python(&format!("{WORK}{}", PROGRAMS[0])));
    assert_eq!(
        c.matches("= ahs_par_list(").count(),
        3,
        "comprehension, map, generator"
    );
    let c = dynamic_c(&python(&format!("{WORK}{}", PROGRAMS[2])));
    assert_eq!(c.matches("ahs_par_window((size_t)").count(), 2, "two loops");
    assert!(
        c.contains("f_____par__lcond__"),
        "the `if` worked out ahead"
    );
}

#[test]
fn a_function_that_gives_a_script_name_a_value_is_not_taken() {
    let c = dynamic_c(&python(&format!("{WORK}{}", PROGRAMS[4])));
    assert!(!c.contains("= ahs_par_list("));
}

#[test]
fn a_counter_in_a_function_is_a_plain_number() {
    let src = python("def f(n):\n    i = 2\n    while i * i <= n:\n        if n % i == 0:\n            return False\n        i += 1\n    return True\nprint(f(97), f(91))\n");
    let c = dynamic_c(&src);
    assert!(
        c.contains("int64_t v_i_"),
        "the counter is held as a C number"
    );
    assert!(
        c.contains("ahs_i_floormod("),
        "Python's `%` in one division"
    );
}

#[test]
fn python_remainders_on_edge_values_match() {
    if !native_toolchain_ready() {
        return;
    }
    let vals = [
        "0",
        "1",
        "-1",
        "7",
        "-7",
        "9223372036854775807",
        "(-9223372036854775807 - 1)",
        "5000000000000000000",
        "(-5000000000000000000)",
    ];
    let mut src = String::from("def m(a, b):\n    return a % b\n");
    for a in vals {
        for b in vals {
            src.push_str(&format!(
                "try:\n    print(m({a}, {b}))\nexcept Exception as e:\n    print(\"E\", e)\n"
            ));
        }
    }
    let src = python(&src);
    assert!(dynamic_c(&src).contains("ahs_i_floormod("));
    assert_same_run_env(&src, &[]);
}

#[test]
fn a_whole_number_program_with_parallel_work_takes_the_threaded_backend() {
    let src = "fn work(n):\n    let s = 0\n    for k in 0..50:\n        s = (s * 31 + n + k) % 1000003\n    return s\nlet t = 0\nfor i in 0..1000:\n    t += work(i)\nprint(t)\n";
    let tokens = crate::lexer::lex(src).unwrap();
    let program = crate::parser::parse(&tokens).unwrap();
    crate::checker::check_program(&program).unwrap();
    let backend = crate::aot::native_backend(&program, "t.ahs").unwrap();
    let want = if cfg!(target_os = "macos") {
        crate::aot::NativeBackend::Typed
    } else {
        crate::aot::NativeBackend::Runtime
    };
    assert_eq!(backend, want);
    if native_toolchain_ready() {
        assert_same_run_env(src, EAGER);
    }
}
