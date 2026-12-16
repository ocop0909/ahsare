//! Differential tests for the Cranelift JIT: every program is run by the interpreter (with the
//! entry-function rules of `ahsare run`) and by the JIT, and printed output, runtime error and
//! returned value must be identical.

use crate::{jit_run, AhsareInterpreter, JitOutcome, JitRun, LangError, Value};
use std::path::{Path, PathBuf};

/// What `ahsare run` produces for a program, as data.
#[derive(Debug, PartialEq)]
struct Reference {
    output: String,
    error: Option<LangError>,
    error_line: Option<usize>,
    return_value: Option<String>,
}

/// Runs the interpreter on a thread with a generous stack: its nesting limit is sized for the
/// main thread, and unoptimised test builds use far larger frames than release builds.
fn interpret(src: &str) -> Result<Reference, LangError> {
    std::thread::scope(|scope| {
        std::thread::Builder::new()
            .stack_size(512 << 20)
            .spawn_scoped(scope, || {
                crate::stack::declare_stack(512 << 20);
                interpret_here(src)
            })
            .expect("spawn interpreter thread")
            .join()
            .expect("interpreter thread")
    })
}

fn interpret_here(src: &str) -> Result<Reference, LangError> {
    let mut interp = match AhsareInterpreter::from_source_keeping_output(src) {
        Ok(interp) => interp,
        Err((e @ (LangError::RuntimeError(_) | LangError::UnknownSymbol(_)), printed)) => {
            return Ok(Reference {
                output: printed.iter().map(|l| format!("{l}\n")).collect(),
                error: Some(e),
                error_line: crate::last_error_line(),
                return_value: None,
            })
        }
        Err((e, _)) => return Err(e),
    };
    let module = interp.lower_to_binary_ast("run_mod");
    let entry = if module.functions.iter().any(|f| f.name == "ana") {
        Some("ana".to_string())
    } else if module.functions.iter().any(|f| f.name == "main") {
        Some("main".to_string())
    } else if interp.logs().is_empty() {
        module
            .functions
            .first()
            .filter(|f| f.params.is_empty())
            .map(|f| f.name.clone())
    } else {
        None
    };
    let mut error = None;
    let mut ret = Value::Unit;
    if let Some(name) = entry {
        match interp.eval_fn(&name, &[]) {
            Ok(v) => ret = v,
            Err(e) => error = Some(e),
        }
    }
    let return_value = (error.is_none() && ret != Value::Unit).then(|| ret.to_string());
    Ok(Reference {
        output: interp.logs().iter().map(|l| format!("{l}\n")).collect(),
        error_line: error.as_ref().and_then(|_| crate::last_error_line()),
        error,
        return_value,
    })
}

fn executed(src: &str) -> JitRun {
    match jit_run(src, "test.ahs").expect("front end accepts the program") {
        JitOutcome::Executed(run) => run,
        JitOutcome::Unsupported(why) => {
            panic!("expected the JIT to run this program: {why}\n{src}")
        }
    }
}

/// Runs `src` on both engines, asserts identical behaviour and returns the JIT run.
fn assert_same(src: &str) -> JitRun {
    let reference = interpret(src).expect("interpreter front end accepts the program");
    let run = executed(src);
    assert_eq!(run.output, reference.output, "stdout differs for:\n{src}");
    assert_eq!(run.error, reference.error, "error differs for:\n{src}");
    assert_eq!(
        run.error_line, reference.error_line,
        "the line the error is reported at differs for:\n{src}"
    );
    assert_eq!(
        run.return_value, reference.return_value,
        "return value differs for:\n{src}"
    );
    run
}

fn unsupported(src: &str) -> String {
    match jit_run(src, "test.ahs").expect("front end accepts the program") {
        JitOutcome::Unsupported(why) => why,
        JitOutcome::Executed(_) => panic!("expected the JIT to refuse this program:\n{src}"),
    }
}

fn error_text(run: &JitRun) -> String {
    match &run.error {
        Some(LangError::RuntimeError(msg)) => msg.clone(),
        other => panic!("expected a runtime error, got {other:?}"),
    }
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

// ---------------------------------------------------------------------------------------------
// Corpus: benchmark tasks and examples (same discovery as scripts/native_equivalence.py)
// ---------------------------------------------------------------------------------------------

fn corpus() -> Vec<PathBuf> {
    let mut tasks: Vec<PathBuf> = std::fs::read_dir(root().join("bench/tokens/tasks"))
        .expect("benchmark tasks exist")
        .filter_map(|e| e.ok())
        .map(|e| e.path().join("main.ahs"))
        .filter(|p| p.exists())
        .collect();
    tasks.sort();
    for name in ["word_freq.ahs", "finance_units.ahs", "fib_native.ahs"] {
        tasks.push(root().join("examples").join(name));
    }
    tasks
}

#[test]
fn corpus_programs_match_the_interpreter() {
    let mut compared = 0;
    let mut typed = 0;
    for path in corpus() {
        let bundle = crate::load_bundle(&path).expect("corpus program loads");
        let src = bundle.source.as_str();
        let must_run = crate::aot::typed_backend_accepts(src);
        if must_run {
            typed += 1;
        }
        match jit_run(src, &path.display().to_string()) {
            Ok(JitOutcome::Executed(run)) => {
                let reference = interpret(src).expect("interpreter accepts corpus program");
                assert_eq!(run.output, reference.output, "{}", path.display());
                assert_eq!(run.error, reference.error, "{}", path.display());
                assert_eq!(
                    run.return_value,
                    reference.return_value,
                    "{}",
                    path.display()
                );
                compared += 1;
            }
            Ok(JitOutcome::Unsupported(why)) => {
                assert!(
                    !must_run,
                    "{} is accepted by the typed C backend but not by the JIT: {why}",
                    path.display()
                );
            }
            Err(e) => panic!("{}: {e}", path.display()),
        }
    }
    eprintln!("corpus: {compared} compared, {typed} typed-backend programs");
    assert!(typed >= 2, "expected typed-backend programs in the corpus");
    assert!(compared >= typed, "compared {compared}, typed {typed}");
}

#[test]
fn fib_native_example_matches() {
    let src = std::fs::read_to_string(root().join("examples/fib_native.ahs")).unwrap();
    let run = assert_same(&src);
    assert_eq!(run.output, "fib(10) = 55, primes(<50) = 15\n");
    assert_eq!(run.return_value.as_deref(), Some("70"));
}

// ---------------------------------------------------------------------------------------------
// Overflow, division, negation
// ---------------------------------------------------------------------------------------------

#[test]
fn addition_overflow_reports_after_earlier_output() {
    let run = assert_same(
        "fn main():\n    let x = 9223372036854775807\n    print(\"before\")\n    print(x + 1)\n    print(\"after\")\n",
    );
    assert_eq!(run.output, "before\n");
    assert_eq!(error_text(&run), "Integer overflow");
}

#[test]
fn subtraction_and_multiplication_overflow() {
    let run = assert_same("fn main():\n    let m = -9223372036854775807\n    print(m - 2)\n");
    assert_eq!(error_text(&run), "Integer overflow");
    let run = assert_same("fn main():\n    let a = 4611686018427387904\n    print(a * 2)\n");
    assert_eq!(error_text(&run), "Integer overflow");
    let run = assert_same(
        "fn main():\n    let a = 4611686018427387904\n    print(a * -2)\n    print(a * 1)\n",
    );
    assert_eq!(run.output, "-9223372036854775808\n4611686018427387904\n");
    assert!(run.error.is_none());
}

#[test]
fn int_min_edge_cases() {
    let min = "(-9223372036854775807 - 1)";
    for body in [
        format!("let m = {min}\n    print(m / -1)"),
        format!("let m = {min}\n    print(m % -1)"),
        format!("let m = {min}\n    print(-m)"),
        format!("let m = {min}\n    print(abs(m))"),
        format!("let m = {min}\n    let d = -1\n    print(m / d)"),
    ] {
        let run = assert_same(&format!("fn main():\n    {body}\n"));
        assert!(error_text(&run).starts_with("Integer overflow"), "{body}");
    }
    let run = assert_same(&format!(
        "fn main():\n    let m = {min}\n    print(m)\n    print(m / 1)\n    print(m % 7)\n    print(7 % -1)\n    print(abs(m + 1))\n"
    ));
    assert!(run.error.is_none());
}

#[test]
fn division_and_modulo_by_zero() {
    let run = assert_same(
        "fn main():\n    let x = 5\n    let y = 0\n    print(\"a\")\n    print(x / y)\n",
    );
    assert_eq!(run.output, "a\n");
    assert_eq!(error_text(&run), "Division by zero");
    let run = assert_same("fn main():\n    print(7 % 0)\n");
    assert_eq!(error_text(&run), "Modulo by zero");
    let run = assert_same("fn f(d):\n    return 10 / d\nfn main():\n    print(f(2))\n    print(f(0))\n    print(f(5))\n");
    assert_eq!(run.output, "5\n");
    assert_eq!(error_text(&run), "Division by zero");
}

#[test]
fn division_truncates_toward_zero() {
    let run = assert_same(
        "fn main():\n    print(7 / 2)\n    print(-7 / 2)\n    print(7 / -2)\n    print(-7 % 3)\n    print(7 % -3)\n    let a = -9\n    let b = 4\n    print(a / b)\n    print(a % b)\n",
    );
    assert_eq!(run.output, "3\n-3\n-3\n-1\n1\n-2\n-1\n");
}

#[test]
fn operands_with_side_effects_run_before_the_error() {
    let src = "var hits = 0\nfn bump():\n    hits += 1\n    print(\"bump\")\n    return 0\nfn main():\n    print(bump() + 1 / bump())\n";
    let run = assert_same(src);
    assert_eq!(run.output, "bump\nbump\n");
    assert_eq!(error_text(&run), "Division by zero");
}

// ---------------------------------------------------------------------------------------------
// Recursion depth, loop limits, evaluation nesting
// ---------------------------------------------------------------------------------------------

fn countdown(n: i64) -> String {
    format!(
        "fn f(n):\n    if n == 0:\n        return 0\n    return 1 + f(n - 1)\n\nfn main():\n    print(f({n}))\n"
    )
}

#[test]
fn recursion_depth_limit_is_the_interpreters() {
    let run = assert_same(&countdown(62));
    assert_eq!(run.output, "62\n");
    let run = assert_same(&countdown(63));
    assert!(run.output.is_empty());
    assert_eq!(
        error_text(&run),
        "Maximum call depth (64) exceeded calling `f`"
    );
    let run = assert_same(&countdown(1000));
    assert_eq!(
        error_text(&run),
        "Maximum call depth (64) exceeded calling `f`"
    );
}

#[test]
fn mutual_recursion_names_the_failing_callee() {
    let src = "fn ping(n):\n    if n == 0:\n        return 0\n    return pong(n - 1)\nfn pong(n):\n    return ping(n + 1)\nfn main():\n    print(ping(5))\n";
    let run = assert_same(src);
    assert_eq!(
        error_text(&run),
        "Maximum call depth (64) exceeded calling `pong`"
    );
}

#[test]
fn deep_but_allowed_recursion_with_output_between_calls() {
    let src = "fn down(n):\n    if n > 0:\n        print(n)\n        down(n - 1)\n        print(n)\n    return 0\nfn main():\n    down(30)\n";
    let run = assert_same(src);
    assert_eq!(run.output.lines().count(), 60);
}

#[test]
fn loop_iteration_limit_counts_like_the_interpreter() {
    // `while`: like `for`, 1000000 body runs are fine and one more fails.
    for (n, fails) in [(999_999, false), (1_000_000, false), (1_000_001, true)] {
        let src = format!(
            "fn main():\n    var i = 0\n    while i < {n}:\n        i += 1\n    print(i)\n"
        );
        let run = assert_same(&src);
        assert_eq!(run.error.is_some(), fails, "while {n}");
        if fails {
            assert_eq!(error_text(&run), "Loop iteration limit (1000000) exceeded");
        }
    }
    // `for` over a range: 1000000 iterations are fine, one more is not.
    for (n, fails) in [(1_000_000, false), (1_000_001, true)] {
        let src = format!(
            "fn main():\n    var s = 0\n    for i in 0..{n}:\n        s += 1\n    print(s)\n"
        );
        let run = assert_same(&src);
        assert_eq!(run.error.is_some(), fails, "for {n}");
    }
}

#[test]
fn loop_counters_are_per_loop_execution() {
    let src = "fn main():\n    var total = 0\n    for outer in 0..5:\n        for inner in 0..90000:\n            total += 1\n        var k = 0\n        while k < 3:\n            k += 1\n    print(total)\n";
    let run = assert_same(src);
    assert!(run.error.is_none());
    assert_eq!(run.output, "450000\n");
}

/// Recursive function whose call sits `wrap` expression levels deep, so every call level adds
/// many active evaluations.
fn nested_call_program(wrap: usize, depth: i64) -> String {
    let open = "(0 + ".repeat(wrap);
    let close = ")".repeat(wrap);
    format!(
        "fn f(n):\n    if n == 0:\n        return 0\n    return 1 + {open}f(n - 1){close}\n\nfn main():\n    print(f({depth}))\n"
    )
}

#[test]
fn evaluation_nesting_limit_defers_to_the_interpreter() {
    // About 10 active evaluations per level: the interpreter stops with its nesting error
    // long before the call-depth limit, so the JIT must hand the program over.
    let src = nested_call_program(7, 50);
    let reference = interpret(&src).unwrap();
    assert_eq!(
        reference.error,
        Some(LangError::RuntimeError(
            "Evaluation nesting too deep (limit is 400)".into()
        ))
    );
    let why = unsupported(&src);
    assert!(why.contains("400"), "{why}");
}

#[test]
fn shallow_evaluation_nesting_still_runs_in_the_jit() {
    // Same shape, far enough from the limit: compiled and identical to the interpreter.
    let run = assert_same(&nested_call_program(7, 20));
    assert_eq!(run.output, "20\n");
    // Many levels but a cheap call site: the call-depth limit is what stops it.
    let run = assert_same(&nested_call_program(0, 100));
    assert_eq!(
        error_text(&run),
        "Maximum call depth (64) exceeded calling `f`"
    );
}

#[test]
fn nesting_limit_sweep_never_diverges_from_the_interpreter() {
    let nesting = LangError::RuntimeError("Evaluation nesting too deep (limit is 400)".into());
    let (mut ran, mut deferred, mut needless) = (0, 0, 0);
    for wrap in [0, 1, 3, 5, 7, 9, 12] {
        for depth in (1..=70).step_by(3) {
            let src = nested_call_program(wrap, depth);
            let reference = interpret(&src).unwrap();
            match jit_run(&src, "sweep.ahs").unwrap() {
                JitOutcome::Executed(run) => {
                    assert_eq!(run.output, reference.output, "wrap {wrap} depth {depth}");
                    assert_eq!(run.error, reference.error, "wrap {wrap} depth {depth}");
                    ran += 1;
                }
                JitOutcome::Unsupported(_) => {
                    deferred += 1;
                    // A deferral is only allowed to be conservative by the depth of one body.
                    if reference.error != Some(nesting.clone()) {
                        needless += 1;
                    }
                }
            }
        }
    }
    eprintln!("sweep: {ran} ran, {deferred} deferred, {needless} deferred needlessly");
    assert!(ran > 40 && deferred > 5, "ran {ran}, deferred {deferred}");
    assert!(
        needless <= 6,
        "{needless} programs were deferred without need"
    );
}

// ---------------------------------------------------------------------------------------------
// Control flow, functions, booleans
// ---------------------------------------------------------------------------------------------

#[test]
fn nested_loops_and_early_return() {
    let src = "fn find(limit):\n    for a in 1..limit:\n        for b in a..limit:\n            if a * b == 42 and a + b == 13:\n                return a * 100 + b\n    return -1\n\nfn main():\n    print(find(30))\n    print(find(5))\n";
    let run = assert_same(src);
    assert_eq!(run.output, "607\n-1\n");
}

#[test]
fn return_from_inside_while_and_if_chains() {
    let src = "fn classify(n):\n    var i = 0\n    while true:\n        if i * i > n:\n            return i - 1\n        elif i * i == n:\n            return i\n        i += 1\n    return -1\n\nfn main():\n    for n in 0..12:\n        print(n, classify(n))\n";
    assert_same(src);
}

#[test]
fn break_and_continue_in_every_loop_kind() {
    let src = "fn collatz(n):\n    var steps = 0\n    var x = n\n    while true:\n        if x == 1:\n            break\n        if x % 2 == 0:\n            x = x / 2\n            steps += 1\n            continue\n        x = 3 * x + 1\n        steps += 1\n    return steps\n\nfn odd_pairs(limit, stop):\n    var c = 0\n    for i in 0..limit:\n        if i >= stop:\n            break\n        if i % 2 == 0:\n            continue\n        for j in 0..i:\n            if j > 3:\n                break\n            c += 1\n    return c\n\nfn main():\n    print(collatz(27))\n    print(odd_pairs(100, 20))\n    repeat 4:\n        print(1)\n        break\n";
    let run = assert_same(src);
    assert_eq!(run.output, "111\n36\n1\n");
}

#[test]
fn continue_still_counts_towards_the_loop_limit() {
    // `continue` must not skip the iteration counter in any engine.
    let src = "fn main():\n    var i = 0\n    while true:\n        i += 1\n        continue\n";
    let run = assert_same(src);
    assert!(error_text(&run).contains("Loop iteration limit"));
}

#[test]
fn every_compound_operator_checks_like_its_binary_form() {
    let src = "fn mix(n):\n    var r = 1\n    for i in 1..n:\n        r *= i\n        r %= 1000003\n    r /= 7\n    return r\n\nfn main():\n    print(mix(30))\n    var x = 9223372036854775807\n    x /= 2\n    x *= 3\n";
    let run = assert_same(src);
    assert!(error_text(&run).contains("Integer overflow"));
    let by_zero = "fn main():\n    var x = 5\n    var z = 0\n    x %= z\n";
    assert!(error_text(&assert_same(by_zero)).contains("Modulo by zero"));
}

#[test]
fn the_word_not_covers_a_comparison_in_compiled_code() {
    let run = assert_same(
        "fn f(n):\n    if not n > 20 and not n == 3:\n        return 1\n    return 0\nprint(f(17), f(30), f(3))\n",
    );
    assert_eq!(run.output, "1 0 0\n");
}

#[test]
fn pass_compiles_to_nothing() {
    let src = "fn sign(n):\n    if n > 0:\n        pass\n    else:\n        return -1\n    return 1\n\nfn main():\n    for i in 0..3:\n        pass\n    print(sign(4), sign(-4))\n";
    let run = assert_same(src);
    assert_eq!(run.output, "1 -1\n");
}

#[test]
fn function_with_many_arguments() {
    let src = "fn mix(a, b, c, d, e, f, g, h, i, j):\n    return a - b + c * d - e + f * g - h + i * j\n\nfn main():\n    print(mix(1, 2, 3, 4, 5, 6, 7, 8, 9, 10))\n    print(mix(10, 9, 8, 7, 6, 5, 4, 3, 2, 1))\n    return mix(0, 0, 0, 0, 0, 0, 0, 0, 0, 1)\n";
    let run = assert_same(src);
    assert_eq!(run.return_value.as_deref(), Some("0"));
}

#[test]
fn booleans_values_and_short_circuit() {
    let src = "var calls = 0\nfn noisy(v: Bool) -> Bool:\n    calls += 1\n    print(\"noisy\", v)\n    return v\n\nfn main():\n    let t = true\n    let f = false\n    print(t and f, t or f, not t, not f)\n    print(noisy(false) and noisy(true))\n    print(noisy(true) or noisy(false))\n    print(noisy(true) and noisy(false))\n    print(noisy(false) or noisy(true))\n    print(t == f, t != f, t == true)\n    print(1 < 2 and 2 < 3, 1 > 2 or 3 >= 3)\n    let flag = 3 == 3\n    if flag:\n        print(\"yes\")\n    else:\n        print(\"no\")\n    print(calls)\n    return t and not f\n";
    let run = assert_same(src);
    assert_eq!(run.return_value.as_deref(), Some("true"));
}

#[test]
fn bool_parameters_returns_and_globals() {
    let src = "var armed = false\nfn flip(b: Bool) -> Bool:\n    armed = not b\n    return armed\n\nfn is_even(n: Int) -> Bool:\n    return n % 2 == 0\n\nfn main():\n    print(flip(true), armed)\n    print(flip(armed), armed)\n    for i in 0..5:\n        print(i, is_even(i))\n";
    assert_same(src);
}

#[test]
fn conditional_expressions_and_min_max_abs() {
    let src = "fn main():\n    for i in -3..4:\n        let a = i if i > 0 else -i\n        print(i, a, abs(i), min(i, 1), max(i, -1), min(2, 2), max(5, i * 2))\n";
    assert_same(src);
}

#[test]
fn shadowing_and_scopes() {
    let src = "var x = 100\nfn f(x):\n    if x > 5:\n        let x = x * 2\n        print(x)\n    print(x)\n    for x in 0..2:\n        print(x)\n    print(x)\n    return x\n\nfn main():\n    print(x)\n    print(f(10))\n    print(f(3))\n    print(x)\n";
    assert_same(src);
}

#[test]
fn compound_assignment_evaluates_rhs_first() {
    let src = "var g = 1\nfn bump():\n    g += 10\n    return g\n\nfn main():\n    g += bump()\n    print(g)\n    g -= bump()\n    print(g)\n";
    assert_same(src);
}

#[test]
fn even_and_odd_run_on_the_jit() {
    let run = assert_same(
        "fn main():\n    for n in -3..4:\n        print(n, even(n), n.odd)\n    n = 27\n    steps = 0\n    while n != 1:\n        n = n / 2 if n.even else 3 * n + 1\n        steps += 1\n    print(steps)\n",
    );
    assert!(run.output.ends_with("111\n"), "{}", run.output);
    assert!(run.output.starts_with("-3 false true\n"), "{}", run.output);
}

#[test]
fn value_lines_case_lists_and_return_value_trailer() {
    let src = "fn side():\n    print(\"side\")\n    6 + 1\n    return 7\n\nfn pick(n) =\n    n * 2 if n > 0\n    0 - n\n\nfn main():\n    print(side())\n    print(pick(4), pick(-4))\n    for 1 to 3: it * 10\n    pick(5)\n    return pick(21)\n";
    let run = assert_same(src);
    assert_eq!(run.return_value.as_deref(), Some("42"));
}

#[test]
fn unit_results_print_as_unit_and_entry_without_value() {
    let src = "fn quiet():\n    let x = 1\n\nfn main():\n    print(quiet())\n    quiet()\n";
    let run = assert_same(src);
    assert_eq!(run.output, "()\n");
    assert_eq!(run.return_value, None);
}

#[test]
fn print_formatting_of_literals_interpolation_and_separators() {
    let src = "fn main():\n    let a = 3\n    let ok = a > 2\n    print()\n    print(\"a\", a, ok, -a)\n    print(\"sum={a + 4} ok={ok} neg={-a}\")\n    print(\"{a}{a}\", \"tab\\there\", \"quote\\\"d\")\n    print(\"unicode: caf\u{e9} \u{2713}\")\n";
    assert_same(src);
}

// ---------------------------------------------------------------------------------------------
// Program structure: globals, top-level statements, entry selection
// ---------------------------------------------------------------------------------------------

#[test]
fn top_level_statements_and_global_initializers() {
    let src = "let base = 10\nvar total = base * 2\nvar n, steps = 27, 0\nwhile n != 1:\n    n = n / 2 if n % 2 == 0 else 3 * n + 1\n    steps += 1\nprint(\"{steps} steps, total {total}\")\nfor i in 0..3:\n    total += i\nprint(total)\n";
    assert_same(src);
}

#[test]
fn entry_is_main_ana_or_first_function() {
    // `main` runs after the top-level statements.
    assert_same("print(\"top\")\nfn main():\n    print(\"main\")\n");
    // `ana` wins over `main`.
    assert_same("fn main():\n    print(\"main\")\nfn ana():\n    print(\"ana\")\n");
    // No `main`: the first function runs only when nothing was printed before.
    assert_same("fn first():\n    print(\"first\")\nfn second():\n    print(\"second\")\n");
    assert_same("print(\"top\")\nfn first():\n    print(\"first\")\n");
    // The first function takes parameters: nothing runs.
    assert_same("fn first(a):\n    print(a)\nfn second():\n    print(\"second\")\n");
    // Output with an empty line still counts as output.
    assert_same("print()\nfn first():\n    print(\"first\")\n");
}

#[test]
fn error_in_top_level_code_stops_before_main() {
    let src = "print(\"top\")\nprint(1 / 0)\nfn main():\n    print(\"never\")\n";
    let run = assert_same(src);
    assert_eq!(run.output, "top\n");
    assert_eq!(error_text(&run), "Division by zero");
}

#[test]
fn top_level_return_ends_the_top_level_code_only() {
    let src = "print(\"a\")\nreturn 1\nprint(\"b\")\nfn main():\n    print(\"main\")\n";
    if let Ok(reference) = interpret(src) {
        let run = executed(src);
        assert_eq!(run.output, reference.output);
        assert_eq!(run.error, reference.error);
    }
}

#[test]
fn globals_are_shared_between_functions() {
    let src = "var counter = 0\nvar flag = true\nfn inc():\n    counter += 1\n    flag = not flag\n    return counter\n\nfn main():\n    inc()\n    inc()\n    print(inc(), counter, flag)\n";
    assert_same(src);
}

#[test]
fn runtime_error_inside_nested_calls_unwinds_everything() {
    let src = "fn a(x):\n    print(\"a\", x)\n    return b(x - 1) + 1\nfn b(x):\n    print(\"b\", x)\n    return 100 / x\nfn main():\n    print(a(5))\n    print(a(1))\n    print(\"unreachable\")\n";
    let run = assert_same(src);
    assert_eq!(run.output, "a 5\nb 4\n26\na 1\nb 0\n");
}

// ---------------------------------------------------------------------------------------------
// Front-end errors and unsupported programs
// ---------------------------------------------------------------------------------------------

#[test]
fn front_end_errors_are_the_interpreters() {
    for src in [
        "fn main(:\n    print(1)\n",
        "fn main():\n    print(nothing_here)\n",
    ] {
        let theirs = AhsareInterpreter::from_source(src).err();
        let ours = jit_run(src, "t.ahs").err();
        assert_eq!(theirs, ours, "{src}");
    }
}

#[test]
fn unsupported_programs_are_reported_with_a_reason() {
    let cases = [
        ("fn main():\n    print(1.5 + 2.0)\n", "floating"),
        ("fn main():\n    let s = \"text\"\n    print(s)\n", "string"),
        (
            "fn main():\n    let xs = [1, 2, 3]\n    print(len(xs))\n",
            "list",
        ),
        (
            "fn main():\n    try:\n        print(1 / 0)\n    except e:\n        print(e)\n",
            "try",
        ),
        (
            "model P:\n    x: Int = 1\nfn main():\n    print(1)\n",
            "model",
        ),
        ("fn main():\n    print(gcd(4, 6))\n", "gcd"),
        ("fn main():\n    print(1 + true)\n", "mixed"),
        ("fn main():\n    print(true < false)\n", "mixed"),
        (
            "fn f(x):\n    return x\nfn main():\n    print(f(1), f(true))\n",
            "mixed",
        ),
    ];
    for (src, needle) in cases {
        let why = unsupported(src);
        assert!(
            why.to_lowercase().contains(needle),
            "reason `{why}` should mention `{needle}` for:\n{src}"
        );
    }
}

#[test]
fn unsupported_program_with_a_runtime_error_is_left_to_the_interpreter() {
    // Mixed Int/Bool arithmetic is an interpreter runtime error; the JIT must not run it.
    let src = "fn main():\n    print(\"x\")\n    print(1 + true)\n";
    unsupported(src);
    assert!(interpret(src).unwrap().error.is_some());
}

// ---------------------------------------------------------------------------------------------
// Randomised differential testing
// ---------------------------------------------------------------------------------------------

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }

    fn pick<'a>(&mut self, items: &'a [String]) -> &'a str {
        &items[self.below(items.len() as u64) as usize]
    }
}

struct Gen {
    rng: Rng,
    /// Number of functions already defined (callable, with their arities).
    arities: Vec<usize>,
    /// Boolean variables currently in scope (the global `gb` is always there).
    bvars: Vec<String>,
    out: String,
    next_local: usize,
}

impl Gen {
    fn constant(&mut self) -> String {
        match self.rng.below(12) {
            0 => "9223372036854775807".into(),
            1 => "-9223372036854775807".into(),
            2 => "4611686018427387904".into(),
            3 => "0".into(),
            4 => "-1".into(),
            5 => format!("{}", self.rng.below(2_000_000_000_000)),
            _ => format!("{}", self.rng.below(20)),
        }
    }

    fn int_expr(&mut self, vars: &[String], depth: u32) -> String {
        if depth == 0 || self.rng.below(5) == 0 {
            return if !vars.is_empty() && self.rng.below(3) != 0 {
                self.rng.pick(vars).to_string()
            } else {
                self.constant()
            };
        }
        match self.rng.below(12) {
            0..=3 => {
                let op = ["+", "-", "*"][self.rng.below(3) as usize];
                format!(
                    "({} {op} {})",
                    self.int_expr(vars, depth - 1),
                    self.int_expr(vars, depth - 1)
                )
            }
            4 => format!(
                "({} / {})",
                self.int_expr(vars, depth - 1),
                self.int_expr(vars, depth - 1)
            ),
            5 => format!(
                "({} % {})",
                self.int_expr(vars, depth - 1),
                self.int_expr(vars, depth - 1)
            ),
            6 => format!("(-{})", self.int_expr(vars, depth - 1)),
            7 => format!("abs({})", self.int_expr(vars, depth - 1)),
            8 => {
                let f = if self.rng.below(2) == 0 { "min" } else { "max" };
                format!(
                    "{f}({}, {})",
                    self.int_expr(vars, depth - 1),
                    self.int_expr(vars, depth - 1)
                )
            }
            9 => format!(
                "({} if {} else {})",
                self.int_expr(vars, depth - 1),
                self.bool_expr(vars, depth - 1),
                self.int_expr(vars, depth - 1)
            ),
            10 if !self.arities.is_empty() => {
                let f = self.rng.below(self.arities.len() as u64) as usize;
                let args: Vec<String> = (0..self.arities[f])
                    .map(|_| self.int_expr(vars, depth - 1))
                    .collect();
                format!("f{f}({})", args.join(", "))
            }
            _ => self.int_expr(vars, depth - 1),
        }
    }

    fn bool_expr(&mut self, vars: &[String], depth: u32) -> String {
        if !self.bvars.is_empty() && self.rng.below(4) == 0 {
            let i = self.rng.below(self.bvars.len() as u64) as usize;
            return self.bvars[i].clone();
        }
        if depth == 0 {
            return if self.rng.below(2) == 0 {
                "true"
            } else {
                "false"
            }
            .into();
        }
        match self.rng.below(8) {
            0..=3 => {
                let op = ["<", "<=", ">", ">=", "==", "!="][self.rng.below(6) as usize];
                format!(
                    "({} {op} {})",
                    self.int_expr(vars, depth - 1),
                    self.int_expr(vars, depth - 1)
                )
            }
            4 => format!(
                "({} and {})",
                self.bool_expr(vars, depth - 1),
                self.bool_expr(vars, depth - 1)
            ),
            5 => format!(
                "({} or {})",
                self.bool_expr(vars, depth - 1),
                self.bool_expr(vars, depth - 1)
            ),
            6 => format!("(not {})", self.bool_expr(vars, depth - 1)),
            _ => format!(
                "({} == {})",
                self.bool_expr(vars, depth - 1),
                self.bool_expr(vars, depth - 1)
            ),
        }
    }

    fn line(&mut self, indent: usize, text: String) {
        for _ in 0..indent {
            self.out.push_str("    ");
        }
        self.out.push_str(&text);
        self.out.push('\n');
    }

    fn block(&mut self, vars: &mut Vec<String>, indent: usize, depth: u32, may_return: bool) {
        let count = 1 + self.rng.below(4);
        let scope_start = vars.len();
        let bool_start = self.bvars.len();
        for _ in 0..count {
            self.stmt(vars, indent, depth, may_return);
        }
        vars.truncate(scope_start);
        self.bvars.truncate(bool_start);
    }

    fn stmt(&mut self, vars: &mut Vec<String>, indent: usize, depth: u32, may_return: bool) {
        match self.rng.below(14) {
            0 | 1 => {
                let name = format!("v{}", self.next_local);
                self.next_local += 1;
                let e = self.int_expr(vars, 3);
                self.line(indent, format!("let {name} = {e}"));
                vars.push(name);
            }
            2 if !vars.is_empty() => {
                let v = self.rng.pick(vars).to_string();
                let e = self.int_expr(vars, 3);
                self.line(indent, format!("{v} = {e}"));
            }
            3 if !vars.is_empty() => {
                let v = self.rng.pick(vars).to_string();
                let op = if self.rng.below(2) == 0 { "+=" } else { "-=" };
                let e = self.int_expr(vars, 2);
                self.line(indent, format!("{v} {op} {e}"));
            }
            4 => {
                let e = self.int_expr(vars, 3);
                let b = self.bool_expr(vars, 2);
                self.line(indent, format!("print({e}, {b})"));
            }
            5 if depth > 0 => {
                let c = self.bool_expr(vars, 2);
                self.line(indent, format!("if {c}:"));
                self.block(vars, indent + 1, depth - 1, may_return);
                if self.rng.below(2) == 0 {
                    self.line(indent, "else:".into());
                    self.block(vars, indent + 1, depth - 1, may_return);
                }
            }
            6 if depth > 0 => {
                let i = format!("i{}", self.next_local);
                self.next_local += 1;
                let lo = self.rng.below(5);
                let hi = lo + self.rng.below(8);
                self.line(indent, format!("for {i} in {lo}..{hi}:"));
                vars.push(i);
                self.block(vars, indent + 1, depth - 1, may_return);
                vars.pop();
            }
            7 if depth > 0 => {
                let k = format!("k{}", self.next_local);
                self.next_local += 1;
                let bound = self.rng.below(9);
                self.line(indent, format!("var {k} = 0"));
                self.line(indent, format!("while {k} < {bound}:"));
                self.line(indent + 1, format!("{k} += 1"));
                vars.push(k);
                self.block(vars, indent + 1, depth - 1, may_return);
                vars.pop();
            }
            8 if may_return => {
                let c = self.bool_expr(vars, 2);
                let e = self.int_expr(vars, 3);
                self.line(indent, format!("if {c}:"));
                self.line(indent + 1, format!("return {e}"));
            }
            9 if !self.arities.is_empty() => {
                let f = self.rng.below(self.arities.len() as u64) as usize;
                let args: Vec<String> = (0..self.arities[f])
                    .map(|_| self.int_expr(vars, 2))
                    .collect();
                self.line(indent, format!("print(f{f}({}))", args.join(", ")));
            }
            11 => {
                let name = format!("b{}", self.next_local);
                self.next_local += 1;
                let e = self.bool_expr(vars, 3);
                self.line(indent, format!("let {name} = {e}"));
                self.bvars.push(name);
            }
            12 if !self.bvars.is_empty() => {
                let i = self.rng.below(self.bvars.len() as u64) as usize;
                let v = self.bvars[i].clone();
                let e = self.bool_expr(vars, 3);
                self.line(indent, format!("{v} = {e}"));
            }
            13 if !self.bvars.is_empty() => {
                let i = self.rng.below(self.bvars.len() as u64) as usize;
                let v = self.bvars[i].clone();
                self.line(indent, format!("print({v}, not {v})"));
            }
            _ => {
                let e = self.int_expr(vars, 3);
                self.line(indent, format!("print({e})"));
            }
        }
    }
}

fn random_program(seed: u64) -> String {
    let mut g = Gen {
        rng: Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1),
        arities: Vec::new(),
        bvars: vec!["gb".to_string()],
        out: String::new(),
        next_local: 0,
    };
    let initial = if g.rng.below(2) == 0 { "true" } else { "false" };
    g.line(0, format!("var gb = {initial}"));
    let globals = 1 + g.rng.below(3);
    let mut global_names = Vec::new();
    for i in 0..globals {
        let c = g.constant();
        g.line(0, format!("var g{i} = {c}"));
        global_names.push(format!("g{i}"));
    }
    let nfns = 1 + g.rng.below(4);
    for f in 0..nfns {
        let arity = g.rng.below(4) as usize;
        let params: Vec<String> = (0..arity).map(|i| format!("p{i}")).collect();
        g.line(0, format!("fn f{f}({}):", params.join(", ")));
        let mut vars = params.clone();
        vars.extend(global_names.iter().cloned());
        g.block(&mut vars, 1, 3, true);
        let r = g.int_expr(&vars, 3);
        g.line(1, format!("return {r}"));
        g.arities.push(arity);
    }
    let recursive = g.rng.below(2) == 0;
    if recursive {
        let step = g.constant();
        g.line(0, "fn rec0(n, x):".into());
        g.line(1, "if n <= 0:".into());
        g.line(2, "return x".into());
        g.line(1, format!("return rec0(n - 1, x + {step})"));
    }
    g.line(0, "fn main():".into());
    let mut vars = global_names.clone();
    g.block(&mut vars, 1, 3, false);
    if recursive {
        let n = g.rng.below(75);
        let x = g.int_expr(&vars, 2);
        g.line(1, format!("print(rec0({n}, {x}))"));
    }
    let r = g.int_expr(&vars, 3);
    g.line(1, format!("print({r})"));
    if g.rng.below(2) == 0 {
        g.line(0, "print(\"top\", g0, gb)".into());
        g.line(0, "for t in 0..3:".into());
        g.line(1, "g0 += t".into());
    }
    g.out
}

#[test]
fn random_programs_match_the_interpreter() {
    let mut with_errors = 0;
    // `AHSARE_JIT_FUZZ_CASES=50000` runs a longer campaign.
    let total: u64 = std::env::var("AHSARE_JIT_FUZZ_CASES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(1500);
    for seed in 1..=total {
        let src = random_program(seed);
        let reference = match interpret(&src) {
            Ok(r) => r,
            // The front end rejected the generated program: the JIT must agree.
            Err(e) => {
                assert_eq!(jit_run(&src, "t.ahs").err(), Some(e), "seed {seed}\n{src}");
                continue;
            }
        };
        match jit_run(&src, "random.ahs").expect("front end agrees") {
            JitOutcome::Executed(run) => {
                assert_eq!(run.output, reference.output, "seed {seed}\n{src}");
                assert_eq!(run.error, reference.error, "seed {seed}\n{src}");
                assert_eq!(
                    run.return_value, reference.return_value,
                    "seed {seed}\n{src}"
                );
            }
            JitOutcome::Unsupported(why) => {
                // Only the evaluation-nesting guard may defer a generated program.
                assert!(why.contains("400"), "seed {seed}: {why}\n{src}");
            }
        }
        if reference.error.is_some() {
            with_errors += 1;
        }
    }
    // The generator must exercise both successful and failing programs.
    assert!(with_errors > 20, "only {with_errors} programs hit an error");
    assert!(with_errors < total - 100, "too many programs fail early");
}

#[test]
fn repeated_runs_are_independent() {
    let src = "var n = 0\nfn main():\n    n += 1\n    print(n)\n";
    for _ in 0..3 {
        let run = assert_same(src);
        assert_eq!(run.output, "1\n");
    }
}

/// The shared profile (`limits.rs`) at its boundaries: 63/64/65 frames counting the root, and
/// 99 999 / 100 000 / 100 001 loop iterations, for scripts and entry functions.
#[test]
fn resource_limits_match_the_interpreter_at_the_boundaries() {
    for n in [62, 63, 64] {
        let rec = "fn f(n):\n    if n == 0:\n        return 0\n    return f(n - 1)\n";
        assert_same(&format!("{rec}print(f({n}))\n"));
        assert_same(&format!("{rec}fn main():\n    print(f({n}))\n"));
    }
    for n in [999_999, 1_000_000, 1_000_001] {
        assert_same(&format!(
            "var i = 0\nwhile i < {n}:\n    i += 1\nprint(i)\n"
        ));
        assert_same(&format!(
            "fn main():\n    var c = 0\n    for k in 0..{n}:\n        c += 1\n    print(c)\n"
        ));
    }
}
