//! Tests for the standard library (`stdlib.rs`) and the syntax built on it: comprehensions,
//! tuple-style `for` unpacking, `in` / `not in`, slicing, negative indexes and string/map
//! iteration, including every secret-leak path they could open.

use crate::{emit_general_c99, AhsareInterpreter, LangError, Value};

fn run(src: &str) -> Vec<String> {
    match AhsareInterpreter::from_source(src) {
        Ok(interp) => interp.logs().to_vec(),
        Err(e) => panic!("program failed: {e:?}\n{src}"),
    }
}

fn run_err(src: &str) -> LangError {
    match AhsareInterpreter::from_source(src) {
        Ok(interp) => panic!("expected an error, got logs {:?}\n{src}", interp.logs()),
        Err(e) => e,
    }
}

fn is_leak(e: &LangError) -> bool {
    matches!(e, LangError::SecretLeak(_))
}

fn secret(v: Value) -> Value {
    Value::Secret(Box::new(v))
}

#[test]
fn collection_functions() {
    let logs = run(r#"let xs = [5, 3, 8, 1]
print(len(xs), sum(xs), min(xs), max(xs), min(4, 2))
print(sorted(xs), reversed(xs), xs)
print(sum([1.5, 2]), sum([]), len("çay"), len({"a": 1}))
print(sorted(["b", "a", "c"]), sorted("cab"), sorted({"y": 1, "x": 2}))
print(sorted([[2, 1], [1, 5], [1, 2]]), max(["pear", "apple"]), min([2, 1.5]))
"#);
    assert_eq!(
        logs,
        [
            "4 17 1 8 2",
            "[1, 3, 5, 8] [1, 8, 3, 5] [5, 3, 8, 1]",
            "3.5 0 3 1",
            r#"["a", "b", "c"] ["a", "b", "c"] ["x", "y"]"#,
            r#"[[1, 2], [1, 5], [2, 1]] pear 1.5"#,
        ]
    );
}

#[test]
fn conversions_and_sequence_operators() {
    let logs = run(
        r#"print(int("42") + 1, int(" -7 "), int(3.9), int(true), float("2.5"), float(3))
print(str(7) + "!", str([1, "a"]), "ab" * 3, 2 * "-", [0] * 3, [1] + [2, 3], "x" * 0)
"#,
    );
    assert_eq!(
        logs,
        [
            "43 -7 3 1 2.5 3",
            r#"7! [1, "a"] ababab -- [0, 0, 0] [1, 2, 3] "#,
        ]
    );
    for bad in [
        "int(\"4x\")",
        "float(\"nan\")",
        "int(\"\")",
        "len(5)",
        "sum([1, \"a\"])",
    ] {
        assert!(
            matches!(
                run_err(&format!("print({bad})\n")),
                LangError::RuntimeError(_)
            ),
            "{bad}"
        );
    }
}

#[test]
fn list_methods_mutate_places_in_place() {
    let logs = run(r#"var xs = [3, 1, 2]
xs.push(9)
xs.append(4)
xs.sort()
print(xs, xs.pop(), xs)
xs.reverse()
print(xs, xs.contains(2), xs.index(3), xs.index(99), xs.slice(1, -1), xs.join("+"))
var grid = [[1], [2]]
grid[1].append(5)
grid[-1].push(6)
var bag = {"k": [1]}
bag["k"].push(2)
print(grid, bag, sorted(xs).pop(), xs)
"#);
    assert_eq!(
        logs,
        [
            "[1, 2, 3, 4, 9] 9 [1, 2, 3, 4]",
            "[4, 3, 2, 1] true 1 -1 [3, 2] 4+3+2+1",
            r#"[[1], [2, 5, 6]] {"k": [1, 2]} 4 [4, 3, 2, 1]"#,
        ]
    );
    assert!(matches!(
        run_err("var e = []\nprint(e.pop())\n"),
        LangError::RuntimeError(_)
    ));
    assert!(matches!(
        run_err("var m = [1, \"a\"]\nm.sort()\n"),
        LangError::RuntimeError(_)
    ));
    assert!(matches!(
        run_err("print(min([]))\n"),
        LangError::RuntimeError(_)
    ));
    assert!(matches!(
        run_err("var s = \"ab\"\ns.reverse()\n"),
        LangError::RuntimeError(_)
    ));
}

#[test]
fn string_methods_indexes_and_slices() {
    let logs = run(r#"let s = "Merhaba"
print(s[0], s[-1], s[1:3], s[:2], s[4:], s[-3:], s[5:2], s[:100])
print(s.chars().slice(0, 2), " a  b ".split(), "a,b".split(","), "a-b".replace("-", "+"))
print(s.starts_with("Mer"), s.startswith("x"), s.ends_with("ba"), s.endswith("a"), s.find("ha"), s.find("z"))
print("-".join(["x", "y"]), ["p", 1].join(""), "ab".repeat(2), reversed("çay"))
let xs = [10, 20, 30, 40]
print(xs[-1], xs[1:], xs[:-1], xs[:])
"#);
    assert_eq!(
        logs,
        [
            "M a er Me aba aba  Merhaba",
            r#"["M", "e"] ["a", "b"] ["a", "b"] a+b"#,
            "true false true true 3 -1",
            "x-y p1 abab yaç",
            "40 [20, 30, 40] [10, 20, 30] [10, 20, 30, 40]",
        ]
    );
    assert!(matches!(
        run_err("print(\"ab\"[2])\n"),
        LangError::RuntimeError(_)
    ));
    assert!(matches!(
        run_err("print([1][-2])\n"),
        LangError::RuntimeError(_)
    ));
}

#[test]
fn comprehensions_unpacking_membership_and_iteration() {
    let logs = run(r#"let nums = [1, 2, 3, 4, 5, 6]
print([n * n for n in nums if n % 2 == 0], [c for c in "abc"], [k for k in {"b": 1, "a": 2}])
print([i for i in 0..4], [], [x + y for x, y in [[1, 2], [3, 4]] if x > 1])
for name, score in [["ali", 3], ["ayşe", 5]]:
    print("{name}:{score}")
let m = {"b": 2, "a": 1}
for key in m:
    print(key, m[key])
for k, v in m.items():
    print(k, v)
for ch in "hi":
    print(ch)
print(3 in nums, 9 in nums, 9 not in nums, "er" in "Merhaba", "a" in m, 2.0 in nums)
print(m.values(), m.get("a", 0), m.get("z", -1), [[1, 2]][0][1:])
"#);
    assert_eq!(
        logs,
        [
            r#"[4, 16, 36] ["a", "b", "c"] ["a", "b"]"#,
            "[0, 1, 2, 3] [] [7]",
            "ali:3",
            "ayşe:5",
            "a 1",
            "b 2",
            "a 1",
            "b 2",
            "h",
            "i",
            "true false true true true true",
            "[1, 2] 1 -1 [2]",
        ]
    );
    // Turkish spelling of `in`, and comprehensions nested in function bodies.
    let logs = run("işlev kareler(xs):\n    döndür [x * x for x içinde xs]\nyaz(kareler([2, 3]), 2 içinde [1, 2])\n");
    assert_eq!(logs, ["[4, 9] true"]);
    // Shape errors and syntax errors.
    assert!(matches!(
        run_err("for a, b in [[1, 2, 3]]:\n    print(a)\n"),
        LangError::RuntimeError(_)
    ));
    assert!(matches!(
        run_err("print([a for a, b in [5]])\n"),
        LangError::RuntimeError(_)
    ));
    assert!(matches!(
        run_err("print([1 2])\n"),
        LangError::ParseError { .. }
    ));
    assert!(matches!(
        run_err("for a, a in [[1, 2]]:\n    print(a)\n"),
        LangError::ParseError { .. }
    ));
    assert!(matches!(
        run_err("for n in 5:\n    print(n)\n"),
        LangError::RuntimeError(_)
    ));
}

#[test]
fn comprehension_variables_do_not_leak_into_the_enclosing_scope() {
    let err = run_err("let ys = [q for q in [1, 2]]\nprint(q)\n");
    assert!(matches!(err, LangError::UnknownSymbol(_)), "{err:?}");
    let logs = run("let x = 100\nlet ys = [x * 2 for x in [1, 2]]\nprint(x, ys)\n");
    assert_eq!(logs, ["100 [2, 4]"]);
}

#[test]
fn programs_may_redefine_library_names_but_not_core_builtins() {
    let logs = run(
        "fn len(x):\n    return 99\nfn sum(a, b):\n    return a - b\nprint(len([1]), sum(5, 2))\n",
    );
    assert_eq!(logs, ["99 3"]);
    assert!(matches!(
        run_err("fn abs(x):\n    return x\n"),
        LangError::RuntimeError(_)
    ));
}

#[test]
fn library_rejects_secrets_statically() {
    let leaks = [
        "print(len(secret(\"pw\")))",
        "let n = len([secret(1)])",
        "let s = sorted([secret(3), 1])",
        "let t = str(secret(5))",
        "let j = \", \".join([secret(\"a\")])",
        "let j = [secret(\"a\")].join(\",\")",
        "let c = [secret(1)].contains(1)",
        "let c = [1, 2].contains(secret(1))",
        "let c = secret(1) in [1, 2]",
        "let m = max([secret(9), 1])",
        "let q = [x for x in [secret(1)]]",
        "let q = [x for x in [1, 2] if secret(true)]",
        "let r = \"ab\" * secret(3)\nprint(r)",
        "let z = [1] + [secret(2)]\nprint(z)",
        "let f = secret(\"abc\").starts_with(\"a\")",
        "let sl = [1, 2, 3][secret(0):2]",
        "let g = {\"a\": 1}.get(secret(\"a\"), 0)",
        "var xs = [1]\nxs.push(secret(2))\nif xs[1] > 0:\n    print(1)",
        "var xs = [secret(2)]\nxs.sort()",
        "for c in secret(\"abc\"):\n    print(1)",
    ];
    for src in leaks {
        let err = run_err(&format!("{src}\n"));
        assert!(
            is_leak(&err),
            "expected SecretLeak for:\n{src}\ngot {err:?}"
        );
    }
    // Moving secrets around without looking at them stays allowed.
    let interp = AhsareInterpreter::from_source(
        "var keys = [secret(1)]\nkeys.push(secret(2))\nkeys.reverse()\nlet first = keys.slice(0, 1)\nlet popped = keys.pop()\n",
    )
    .unwrap();
    assert_eq!(
        interp.get_var("keys"),
        Some(&Value::List(vec![secret(Value::Int(2))]))
    );
}

#[test]
fn library_rejects_secrets_at_run_time_through_untyped_parameters() {
    let src = r#"fn size(xs):
    return len(xs)
fn order(xs):
    return sorted(xs)
fn render(xs):
    return ", ".join(xs)
fn text(v):
    return str(v)
fn has(xs, v):
    return v in xs
fn sort_in_place(xs):
    xs.sort()
    return xs
fn chars(v):
    return [c for c in v]
fn picky(xs):
    return [x for x in xs if x]
fn top(xs):
    return max(xs)
fn rep(s, n):
    return s * n
fn cut(xs, a):
    return xs[a:]
fn at(s, i):
    return s[i]
"#;
    let mut interp = AhsareInterpreter::from_source(src).unwrap();
    let secret_list = Value::List(vec![Value::Int(1), secret(Value::Int(2))]);
    let calls: Vec<(&str, Vec<Value>)> = vec![
        ("size", vec![secret_list.clone()]),
        ("order", vec![secret_list.clone()]),
        ("render", vec![secret_list.clone()]),
        ("text", vec![secret_list.clone()]),
        ("has", vec![secret_list.clone(), Value::Int(2)]),
        (
            "has",
            vec![Value::List(vec![Value::Int(1)]), secret(Value::Int(1))],
        ),
        ("sort_in_place", vec![secret_list.clone()]),
        ("chars", vec![secret(Value::Str("abc".into()))]),
        ("picky", vec![Value::List(vec![secret(Value::Bool(true))])]),
        ("top", vec![secret_list.clone()]),
        (
            "cut",
            vec![Value::List(vec![Value::Int(1)]), secret(Value::Int(0))],
        ),
        ("at", vec![Value::Str("abc".into()), secret(Value::Int(0))]),
    ];
    for (name, args) in calls {
        let err = interp.eval_fn(name, &args).unwrap_err();
        assert!(
            is_leak(&err),
            "expected SecretLeak from {name}, got {err:?}"
        );
    }
    // `"ab" * secret(3)` keeps the result secret instead of revealing the count.
    let out = interp
        .eval_fn("rep", &[Value::Str("ab".into()), secret(Value::Int(3))])
        .unwrap();
    assert!(out.is_secret(), "{out:?}");
}

#[test]
fn library_bounds_what_it_builds() {
    for src in ["let s = \"ab\" * 100000000\n", "let xs = [0] * 100000000\n"] {
        assert!(matches!(run_err(src), LangError::RuntimeError(_)), "{src}");
    }
    assert_eq!(run("print([1, 2] * -1, \"ab\" * -3)\n"), ["[] "]);
}

#[test]
fn aot_compiles_library_features_with_the_runtime() {
    for src in [
        "fn main():\n    return len([1])\n",
        "fn main():\n    return min([3])\n",
        "fn main():\n    let xs = [x for x in 0..3]\n    return 0\n",
    ] {
        let c = emit_general_c99(src, "t.ahs").unwrap();
        assert!(c.contains("dynamic runtime"), "{src}");
    }
    // A program's own function named like a library function still compiles.
    let c = emit_general_c99(
        "fn len(x):\n    return x + 1\nfn main():\n    return len(2)\n",
        "t.ahs",
    )
    .unwrap();
    assert!(c.contains("len"), "{c}");
}

#[test]
fn sorting_is_exact_across_int_and_float() {
    // 2^53 + 1 and 2^53 as Float compare unequal; sorting must not round the integer.
    let logs = run("print(sorted([9007199254740993, 9007199254740992.0, 1]), max([3, 3.5]), min([-1.5, -2]))\n");
    // (An integral Float prints without a fraction.)
    assert_eq!(logs, ["[1, 9007199254740992, 9007199254740993] 3.5 -2"]);
    let logs = run("print(int(sorted([9007199254740993, 9007199254740992.0])[1]))\n");
    assert_eq!(logs, ["9007199254740993"]);
}

#[test]
fn multiple_assignment_and_bindings() {
    let logs = run(r#"let a, b = 0, 1
var x, y = [3, 4]
fn fib(n):
    var p, q = 0, 1
    for _ in 0..n:
        p, q = q, p + q
    return p
x, y = y, x
var xs = [1, 2, 3]
xs[0], xs[2] = xs[2], xs[0]
print(a, b, x, y, fib(10), xs)
for i, pair in [[0, [1, 2]]]:
    let l, r = pair
    print(i, l + r)
"#);
    assert_eq!(logs, ["0 1 4 3 55 [3, 2, 1]", "0 3"]);
    // Statement position after other statements, and on one line with `;`.
    let logs = run("print(1)\nlet m, n = \"a\", \"b\"; let o, p = n, m\nprint(m + n + o + p)\n");
    assert_eq!(logs, ["1", "abba"]);
    for (src, parse_error) in [
        ("let a, b = 1, 2, 3\n", true),
        ("let a, a = 1, 2\n", true),
        ("var a = 1\nvar b = 2\na, b = 1\n", false),
        ("let a, b = [1]\n", false),
        ("var a = 1\na, 5 = 1, 2\n", true),
    ] {
        let err = run_err(src);
        if parse_error {
            assert!(
                matches!(err, LangError::ParseError { .. }),
                "{src}: {err:?}"
            );
        } else {
            assert!(matches!(err, LangError::RuntimeError(_)), "{src}: {err:?}");
        }
    }
}

#[test]
fn multiple_bindings_keep_secret_taint() {
    // Each value keeps its static type, so a secret stays secret through the binding.
    for src in [
        "fn f():\n    let pin, n = secret(1234), 1\n    print(pin)\n",
        "fn f():\n    var a, b = 1, secret(2)\n    a, b = b, a\n    print(a)\n",
        "fn f():\n    let p, q = [secret(1), 2]\n    print(p)\n",
        "fn f():\n    for k, v in [[secret(1), 2]]:\n        print(k)\n",
        "fn f():\n    let a, b = secret([1, 2])\n",
    ] {
        let err = run_err(src);
        assert!(is_leak(&err), "{src}: {err:?}");
    }
    // Moving secrets through a binding without revealing them is fine.
    let mut interp =
        AhsareInterpreter::from_source("fn swap(pair):\n    let a, b = pair\n    return [b, a]\n")
            .unwrap();
    let out = interp
        .eval_fn(
            "swap",
            &[Value::List(vec![secret(Value::Int(1)), Value::Int(2)])],
        )
        .unwrap();
    assert_eq!(out, Value::List(vec![Value::Int(2), secret(Value::Int(1))]));
}

#[test]
fn conditional_expressions_are_lazy_and_right_associative() {
    let logs = run(r#"fn sign(x):
    return "neg" if x < 0 else "zero" if x == 0 else "pos"
fn fact(n):
    return 1 if n <= 1 else n * fact(n - 1)
print(sign(-2), sign(0), sign(5), fact(10), 1 if true else 1 / 0)
print([x if x > 1 else 0 for x in [1, 2, 3] if x != 2], (2 if false else 3) * 2)
"#);
    assert_eq!(logs, ["neg zero pos 3628800 1", "[0, 3] 6"]);
    assert!(matches!(
        run_err("print(1 if true)\n"),
        LangError::ParseError { .. }
    ));
    assert!(is_leak(&run_err(
        "fn f():\n    return 1 if secret(true) else 2\n"
    )));
    let mut interp =
        AhsareInterpreter::from_source("fn pick(c):\n    return 1 if c else 2\n").unwrap();
    let err = interp
        .eval_fn("pick", &[secret(Value::Bool(true))])
        .unwrap_err();
    assert!(is_leak(&err), "{err:?}");
    // The branch value itself may be secret; it stays sealed.
    let out = interp.eval_fn("pick", &[Value::Bool(false)]).unwrap();
    assert_eq!(out, Value::Int(2));
}

#[test]
fn conditional_expressions_compile_to_c() {
    let c = emit_general_c99(
        "fn collatz(n):\n    var steps = 0\n    while n != 1:\n        n = n / 2 if n % 2 == 0 else 3 * n + 1\n        steps += 1\n    return steps\nfn main():\n    print(collatz(27))\n    return 0\n",
        "t.ahs",
    )
    .unwrap();
    assert!(c.contains(" ? "), "{c}");
}

#[test]
fn generator_arguments_and_positional_models() {
    let logs = run(r#"model Item:
    name: String
    price: Int
    qty: Int = 1
let cart = [Item("pen", 5), Item("cup", 3, 4), Item(name: "box", price: 2)]
print(sum(i.price * i.qty for i in cart), max(len(i.name) for i in cart), cart[1].qty)
print(any(i.qty > 1 for i in cart), all(i.price > 1 for i in cart), sorted(i.name for i in cart))
"#);
    assert_eq!(logs, ["19 3 4", r#"true true ["box", "cup", "pen"]"#]);
    assert!(matches!(
        run_err("model P:\n    x: Int\nlet p = P(1, 2)\n"),
        LangError::RuntimeError(_)
    ));
    assert!(matches!(
        run_err("model P:\n    x: Int\n    y: Int\nlet p = P(1)\n"),
        LangError::RuntimeError(_)
    ));
    // A generator argument must be the only argument.
    assert!(matches!(
        run_err("print(max(x for x in [1], 2))\n"),
        LangError::ParseError { .. }
    ));
}

#[test]
fn math_counting_and_pairing_functions() {
    let logs = run(
        r#"print(gcd(12, 18), lcm(21, 6), gcd(0, 0), lcm(0, 5), gcd(-4, 6), lcm(-4, 6))
print(counts("a b a".split()), counts([1, 1, 2]), counts("aab"))
print(zip([1, 2, 3], "ab"), enumerate(["x", "y"]), any([]), all([]))
print("a\nb\n".lines(), [1, 3, 5, 7].binary_search(5), [1, 3].binary_search(2), [].binary_search(1))
for i, c in enumerate("hi"):
    print(i, c)
for word, n in counts("b a b".split()).items():
    print(word, n)
"#,
    );
    assert_eq!(
        logs,
        [
            "6 42 0 0 2 12",
            r#"{"a": 2, "b": 1} {"1": 2, "2": 1} {"a": 2, "b": 1}"#,
            r#"[[1, "a"], [2, "b"]] [[0, "x"], [1, "y"]] false true"#,
            r#"["a", "b"] 2 -1 -1"#,
            "0 h",
            "1 i",
            "a 1",
            "b 2",
        ]
    );
    for bad in [
        "lcm(9223372036854775807, 2)",
        "gcd(-9223372036854775807 - 1, 0)",
        "gcd(1.5, 2)",
        "any([1])",
        "[1, \"a\"].binary_search(1)",
        "[1, 2].binary_search(\"a\")",
    ] {
        assert!(
            matches!(
                run_err(&format!("print({bad})\n")),
                LangError::RuntimeError(_)
            ),
            "{bad}"
        );
    }
    for leak in [
        "let g = gcd(secret(4), 2)",
        "let c = counts([secret(1)])",
        "let z = zip([secret(1)], [2])",
        "let e = enumerate([secret(1)])",
        "let a = any([secret(true)])",
        "let b = [1, 2].binary_search(secret(1))",
        "let l = secret(\"a\\nb\").lines()",
    ] {
        let err = run_err(&format!("{leak}\n"));
        assert!(is_leak(&err), "{leak}: {err:?}");
    }
}

#[test]
fn try_except_and_raise() {
    // Runtime errors are caught; the handler gets the message; execution continues.
    let out = run(
        "fn safe_div(a, b):\n    try:\n        return a / b\n    except e:\n        print(\"hata: \" + e)\n        return 0\nprint(safe_div(6, 3))\nprint(safe_div(1, 0))\nprint(\"devam\")\n",
    );
    assert_eq!(out[0], "2");
    assert!(
        out[1].starts_with("hata: ") && out[1].contains("zero"),
        "{out:?}"
    );
    assert_eq!(out[2], "0");
    assert_eq!(out[3], "devam");

    // Turkish keywords, `raise` with any value, handler without a name, nested blocks.
    let out = run(
        "fn kontrol(x):\n    eğer x < 0:\n        fırlat \"negatif: \" + str(x)\n    döndür x\ndene:\n    yaz(kontrol(5))\n    yaz(kontrol(-2))\n    yaz(\"buraya gelmez\")\nyakala hata:\n    yaz(hata)\ntry:\n    try:\n        raise 42\n    except inner:\n        raise \"yeniden \" + inner\nexcept:\n    print(\"dış yakaladı\")\n",
    );
    assert_eq!(out, vec!["5", "negatif: -2", "dış yakaladı"]);

    // Failing index / key access and output printed before the error is kept.
    let out = run(
        "let xs = [1, 2]\ntry:\n    print(\"önce\")\n    print(xs[5])\nexcept e:\n    print(\"yakalandı\")\nprint(len(xs))\n",
    );
    assert_eq!(out, vec!["önce", "yakalandı", "2"]);

    // Uncaught raise stops the program with the message.
    let err = run_err("raise \"bitti\"\n");
    assert!(err.to_string().contains("bitti"), "{err}");

    // `try`, `raise` and friends stay usable as ordinary names.
    let out = run("let raise = 3\nlet try = raise + 1\nprint(try)\n");
    assert_eq!(out, vec!["4"]);
}

#[test]
fn try_cannot_hide_security_violations_and_raise_keeps_secrets() {
    let err = run_err("fn main():\n    let s = secret(5)\n    raise s\n");
    assert!(is_leak(&err), "{err}");
    let err = run_err("try:\n    print(1)\n");
    assert!(err.to_string().contains("except"), "{err}");
    // The handler variable is scoped to the handler.
    let err = run_err("try:\n    raise 1\nexcept e:\n    print(e)\nprint(e)\n");
    assert!(err.to_string().contains('e'), "{err}");
}

#[test]
fn native_build_reports_try_with_its_line() {
    let err = emit_general_c99(
        "print(1)\ntry:\n    raise 1\nexcept:\n    print(2)\n",
        "t.ahs",
    )
    .unwrap_err()
    .to_string();
    assert!(err.contains("line 2") && err.contains("try"), "{err}");
}
