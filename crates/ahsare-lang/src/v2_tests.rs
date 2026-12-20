//! Tests for the v2 syntax (docs/DESIGN_V2.md): value lines, one-expression functions and
//! case lists, nameless loops, `where`, paren-less calls, column access, data built-ins and
//! records with methods.

use super::*;

/// Output lines of a program run from source.
fn out(src: &str) -> Vec<String> {
    match AhsareInterpreter::from_source_keeping_output(src) {
        Ok(interp) => interp.logs().to_vec(),
        Err((e, logs)) => panic!("program failed: {e}\nafter output {logs:?}\n{src}"),
    }
}

/// The error a program stops with.
fn err(src: &str) -> String {
    match AhsareInterpreter::from_source(src) {
        Ok(interp) => panic!("expected an error, got output {:?}\n{src}", interp.logs()),
        Err(e) => e.to_string(),
    }
}

#[test]
fn value_lines_show_and_calls_of_procedures_run() {
    let src = r#"
fn shout(x):
    "{x}!"

fn double(x) = x * 2

xs = [3, 1, 2]
"Hello"
1 + 2
xs
xs.sorted
xs.len
"yes" if xs.len > 2 else "no"
shout("hi")
double(21)
xs.join("-")
xs.push(9)
xs.pop()
xs
print("printed once")
"#;
    assert_eq!(
        out(src),
        [
            "Hello",
            "3",
            "[3, 1, 2]",
            "[1, 2, 3]",
            "3",
            "yes",
            "hi!",
            "42",
            "3-1-2",
            "[3, 1, 2]",
            "printed once"
        ]
    );
}

#[test]
fn one_expression_functions_and_case_lists() {
    let src = r#"
fn square(n) = n * n

fn grade(score) =
    "A" if score >= 90
    "B" if score >= 80
    "F"

işlev not_(p) =
    "geçti" if p >= 50
    "kaldı"

for [95, 85, 10]: "{it}: {grade(it)}"
square(12)
not_(70)
"#;
    assert_eq!(out(src), ["95: A", "85: B", "10: F", "144", "geçti"]);
    assert!(
        err("fn g(x) =\n    1 if x > 0\n    2 if x < 0\ng(1)\n").contains("default line"),
        "a case list needs a default"
    );
    assert!(err("fn g(x) =\n    1\n    2 if x < 0\n    3\ng(1)\n").contains("last line"));
}

#[test]
fn nameless_loops_repeat_and_inclusive_ranges() {
    let src = r#"
for 1 to 3: it * 10
repeat 2: "tick"
için 1 ila 2: it
tekrarla 1: "tamam"
for x in 3..5: x
total = 0
for [1, 2, 3]:
    total += it
total
"#;
    assert_eq!(
        out(src),
        ["10", "20", "30", "tick", "tick", "1", "2", "tamam", "3", "4", "6"]
    );
}

#[test]
fn where_filters_with_it() {
    let src = r#"
1 to 10 where it.even
(1..20 where it % 3 == 0).len
2..30 where all(it % d != 0 for d in 2..it if d * d <= it)
["a", "bb", "ccc"] olan it.len > 1
"#;
    assert_eq!(
        out(src),
        [
            "[2, 4, 6, 8, 10]",
            "6",
            "[2, 3, 5, 7, 11, 13, 17, 19, 23, 29]",
            "[\"bb\", \"ccc\"]"
        ]
    );
}

#[test]
fn first_assignment_declares_in_its_block() {
    assert_eq!(out("x = 1\nx += 2\nx\n"), ["3"]);
    // `f` returns a value and prints nothing itself, so its call line shows the value.
    assert_eq!(out("fn f():\n    y = 5\n    return y\nf()\n"), ["5"]);
    assert_eq!(out("fn f():\n    y = 5\n    return y\nprint(f())\n"), ["5"]);
    assert!(err("if true:\n    z = 1\nz\n").contains("z"));
}

#[test]
fn paren_less_calls_resolve_to_functions_and_methods() {
    let src = r#"
xs = [4, 8, 15]
"{xs.sum} {xs.min} {xs.max} {xs.reversed}"
"Ab Cd".upper
"Ab Cd".lower
"a b\nc".lines
"a b".split
12345.digits
-7.abs
"{7.odd} {7.even} {42.str.len}"
{"b": 1, "a": 2}.keys
"#;
    assert_eq!(
        out(src),
        [
            "27 4 15 [15, 8, 4]",
            "AB CD",
            "ab cd",
            "[\"a b\", \"c\"]",
            "[\"a\", \"b\"]",
            "[1, 2, 3, 4, 5]",
            "-7",
            "true false 2",
            "[\"a\", \"b\"]"
        ]
    );
    // A model field with a property's name stays a field.
    assert_eq!(
        out("model Box(len, sum)\nb = Box(3, 4)\nb.len\nb.sum\n"),
        ["3", "4"]
    );
}

#[test]
fn map_keys_and_list_columns_read_with_a_dot() {
    let src = r#"
users = json_decode('{"users": [{"name": "Ali", "age": 30}, {"name": "Ayse", "age": 25}]}').users
users.name
users.age.sum / users.len
users[1].name
for k, v in {"b": 2, "a": 1}: "{k}={v}"
for word, n in "x y x".split.counts: "{word}:{n}"
"#;
    assert_eq!(
        out(src),
        [
            "[\"Ali\", \"Ayse\"]",
            "27",
            "Ayse",
            "a=1",
            "b=2",
            "x:2",
            "y:1"
        ]
    );
    assert!(err("m = {\"a\": 1}\nm.b\n").contains("Key `b` not found in map"));
}

#[test]
fn csv_parses_header_rows_numbers_and_quotes() {
    let src = "rows = csv(\"name,qty,price,note\\r\\napple,3,1.5,\\\"red, ripe\\\"\\n\\npear,-2,0.25,\\\"say \\\"\\\"hi\\\"\\\"\\\"\\n\")\nrows.name\nrows.qty.sum\nrows.price\nrows.note\ntype(rows[0].qty)\ncsv(\"\")\n";
    assert_eq!(
        out(src),
        [
            "[\"apple\", \"pear\"]",
            "1",
            "[1.5, 0.25]",
            "[\"red, ripe\", \"say \\\"hi\\\"\"]",
            "Int",
            "[]"
        ]
    );
    assert!(err("csv(\"a,b\\n1\\n\")\n").contains("line 2 has 1 cells, the header has 2"));
    assert!(err("csv(\"a,a\\n1,2\\n\")\n").contains("column `a` appears twice"));
    assert!(err("csv(\"a\\n\\\"x\\n\")\n").contains("unterminated quote"));
    assert!(err("csv(5)\n").contains("expects a String argument"));
}

#[test]
fn matrix_product_with_at() {
    let src = r#"
a = [[1, 2], [3, 4]]
b = [[5, 6], [7, 8]]
a @ b
a @ b @ [[1], [0]]
[[1.5, 0]] @ [[2], [4]]
matmul([[1, 2, 3]], [[1], [1], [1]])
"#;
    assert_eq!(
        out(src),
        ["[[19, 22], [43, 50]]", "[[19], [43]]", "[[3]]", "[[6]]"]
    );
    assert!(err("[[1, 2]] @ [[1, 2]]\n").contains("a left row has 2 values"));
    assert!(err("[[1]] @ [[1, 2], [3]]\n").contains("differ in length"));
    assert!(err("[1] @ [[1]]\n").contains("is a Int, not a List"));
}

#[test]
fn single_quoted_strings_and_quotes_inside_templates() {
    let src = r#"
'no {interpolation} and "quotes" kept'
xs = ["a", "b"]
"{xs.join(" + ")} = {"yes" if xs.len == 2 else "no"}"
"{'{raw}'}"
"#;
    assert_eq!(
        out(src),
        [
            "no {interpolation} and \"quotes\" kept",
            "a + b = yes",
            "{raw}"
        ]
    );
}

#[test]
fn records_on_one_line_with_methods_that_update_them() {
    let src = r#"
model Item(name, price, qty)

model Account(owner, balance):
    fn deposit(amount):
        balance += amount
        "Deposited {amount}, balance {balance}"

    fn withdraw(amount):
        if amount > balance:
            "Insufficient funds for {amount}"
            return
        balance -= amount
        log("Withdrew {amount}")

    fn log(msg):
        print("{owner}: {msg}")

    fn rich() = balance > 120

model Bank(main):
    fn bonus():
        main.deposit(5)

cart = [Item("apple", 50, 3), Item("milk", 120, 2)]
for cart: "{it.name} = {it.price * it.qty}"
acc = Account("Ayse", 100)
acc.deposit(50)
acc.withdraw(30)
acc.withdraw(500)
acc.rich
acc.rich()
acc.balance
bank = Bank(Account("Ali", 0))
bank.bonus()
bank.main.balance
accounts = [Account("A", 1), Account("B", 2)]
accounts[1].deposit(3)
accounts.balance
"#;
    assert_eq!(
        out(src),
        [
            "apple = 150",
            "milk = 240",
            "Deposited 50, balance 150",
            "Ayse: Withdrew 30",
            "Insufficient funds for 500",
            "false",
            "false",
            "120",
            "Deposited 5, balance 5",
            "5",
            "Deposited 3, balance 5",
            "[1, 5]"
        ]
    );
}

#[test]
fn methods_dispatch_on_the_record_type() {
    let src = r#"
model Box(w, h):
    fn area() = w * h
    fn grow(by):
        w += by

model Square(side):
    fn area() = side * side
    fn grow(by):
        side += by

shapes = [Box(2, 3), Square(4)]
for shapes: it.area
s = Square(1)
s.grow(2)
s.area()
type(s)
"#;
    assert_eq!(out(src), ["6", "16", "9", "Square"]);
}

#[test]
fn method_mistakes_are_reported() {
    let base = "model A(x):\n";
    assert!(
        err(&format!("{base}    fn f():\n        return 1\n")).contains("cannot return a value")
    );
    assert!(err(&format!(
        "{base}    fn bump():\n        x += 1\na = A(1)\ny = a.bump() + 1\n"
    ))
    .contains("call it on its own line"));
    assert!(
        err(&format!("{base}    fn f(n) = x + n\na = A(1)\na.f()\n")).contains("takes 1 argument")
    );
    assert!(err(&format!("{base}    fn x() = 1\n")).contains("both a field and a method"));
    assert!(err(&format!(
        "{base}    fn f() = 1\nmodel B(y):\n    fn f():\n        y += 1\n"
    ))
    .contains("same kind"));
    assert!(err(&format!(
        "{base}    fn bump():\n        x += 1\nA(1).bump()\n"
    ))
    .contains("call it on a variable"));
}

#[test]
fn routes_and_views_keep_their_trailing_value() {
    // A route's last value is its response, not a printed line.
    let src = "route GET \"/x\":\n    \"body\"\n";
    let interp = AhsareInterpreter::from_source(src).expect("route parses");
    assert!(interp.logs().is_empty());
}

#[test]
fn formatter_indents_case_lists() {
    let src = "fn grade(s) =\n  \"A\" if s >= 90\n  \"F\"\nfor [95]:\n  grade(it)\n";
    let formatted = crate::formatter::format_source(src);
    assert_eq!(
        formatted,
        "fn grade(s) =\n    \"A\" if s >= 90\n    \"F\"\nfor [95]:\n    grade(it)\n"
    );
    assert_eq!(crate::formatter::format_source(&formatted), formatted);
}

#[test]
fn functions_without_fn_read_like_math() {
    let src = r#"
square(n) = n * n

grade(score) =
    "A" if score >= 90
    "F"

hanoi(n, src, dst):
    if n:
        hanoi(n - 1, src, dst)
        "{n}: {src}->{dst}"

model Box(w, h):
    area() = w * h
    grow(by):
        w += by

square(9)
[95, 10].len
for [95, 10]: it.grade
hanoi(2, "A", "C")
b = Box(2, 3)
b.grow(1)
b.area
"#;
    assert_eq!(out(src), ["81", "2", "A", "F", "1: A->C", "2: A->C", "9"]);
}

#[test]
fn any_function_is_callable_with_a_dot() {
    let src = r#"
factorial(n) = 1 if n <= 1 else n * factorial(n - 1)
between(x, lo, hi) = lo <= x and x <= hi

5.factorial
5.factorial()
12.gcd(18)
12.lcm(18)
7.between(1, 9)
[3, 1, 2].join("-")
"#;
    assert_eq!(out(src), ["120", "120", "6", "36", "true", "3-1-2"]);
    // A model field, and a built-in method, keep their meaning.
    assert_eq!(
        out("model P(factorial)\nfactorial(n) = n\nP(4).factorial\n"),
        ["4"]
    );
    assert_eq!(out("join(a, b) = \"mine\"\n[1, 2].join(\"+\")\n"), ["1+2"]);
}

#[test]
fn else_falls_back_when_the_value_fails() {
    let src = r#"
safe(a, b) = a / b else 0

for a, b in [[10,2],[5,0]]: "{a} / {b} = {a / b else "error: division by zero"}"
safe(9, 3)
safe(9, 0)
xs = [3, 4]
xs[9] else "no ninth"
xs[1] else "unused"
int("x") else int("7") else 0
[x * x for x in xs][5] else [x * x for x in xs]
json_decode('{bad') else {"ok": false}
"#;
    assert_eq!(
        out(src),
        [
            "10 / 2 = 5",
            "5 / 0 = error: division by zero",
            "3",
            "0",
            "no ninth",
            "4",
            "7",
            "[9, 16]",
            "{\"ok\": false}"
        ]
    );
    // `else:` still closes an `if`, and `a if c else b` keeps its meaning.
    assert_eq!(
        out("if 1 > 2: \"a\"\nelse: \"b\"\n\"x\" if false else \"y\"\n"),
        ["b", "y"]
    );
    // The fallback keeps the capabilities of the function it appears in. A failed file read
    // is not a value error and propagates; a bad value read from the file falls back.
    let dir = std::env::temp_dir().join(format!("ahsare_else_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("n.txt");
    std::fs::write(&path, "abc").unwrap();
    let p = path.to_str().unwrap().replace('\\', "/");
    assert_eq!(
        out(&format!(
            "fn h(path) uses FS = int(file_read(path)) else -1\nprint(h(\"{p}\"))\n"
        )),
        ["-1"]
    );
    assert!(err(
        "fn h(path) uses FS = file_read(path) else \"none\"\nprint(h(\"/no/such/file\"))\n"
    )
    .contains("file_read failed"));
    assert!(err("fn h(path) = file_read(path) else \"none\"\nprint(h(\"x\"))\n").contains("FS"));
}

#[test]
fn numbers_text_and_collections_are_conditions() {
    let src = r#"
n = 3
while n:
    n -= 1
n
"yes" if [1] else "no"
"yes" if [] else "no"
"yes" if "" else "no"
"yes" if {"a": 1} else "no"
"yes" if 0.5 else "no"
not 0
not "x"
2..20 where all(it % d for d in 2..it if d * d <= it)
any([0, "", 3])
"#;
    assert_eq!(
        out(src),
        [
            "0",
            "yes",
            "no",
            "no",
            "yes",
            "yes",
            "true",
            "false",
            "[2, 3, 5, 7, 11, 13, 17, 19]",
            "true"
        ]
    );
    // A record is true and the empty value is false (docs/DESIGN_V24.md).
    assert_eq!(
        out("model M(a)\nif M(1): \"m\"\nall([M(1)])\nif not (): \"none\"\n"),
        ["m", "true", "none"]
    );
    assert!(err("if secret(1): \"s\"\n").contains("secret"));
}

#[test]
fn list_arithmetic_is_elementwise() {
    let src = r#"
model Item(price, qty)
cart = [Item(50,3), Item(225,1)]
(cart.price * cart.qty).sum
[10, 20] - [1, 2]
[7, 9] / [2, 3]
[7, 9] % [2, 4]
[[1, 2]] * [[3, 4]]
[1.5, 2] * [2, 2]
[1, 2] + [3]
[1, 2] * 2
"#;
    assert_eq!(
        out(src),
        [
            "375",
            "[9, 18]",
            "[3, 3]",
            "[1, 1]",
            "[[3, 8]]",
            "[3, 4]",
            "[1, 2, 3]",
            "[1, 2, 1, 2]"
        ]
    );
    assert!(err("[1, 2] * [3]\n").contains("`*` on two lists needs equal lengths, found 2 and 1"));
    assert!(err("[1] / [0]\n").contains("Division by zero"));
}

#[test]
fn formatter_drops_the_space_before_numbers() {
    let f = crate::formatter::format_source;
    assert_eq!(
        f("xs = [5, 2, -9, 1.5]\nf(a, 10, b)\n"),
        "xs = [5,2,-9,1.5]\nf(a,10, b)\n"
    );
    // Strings, raw strings and comments are left alone; interpolations are code.
    assert_eq!(
        f("\"a, 1\" + '{\"x\", 2}'  # [1, 2]\n\"{max(1, 2)}, 3\"\n"),
        "\"a, 1\" + '{\"x\", 2}'  # [1, 2]\n\"{max(1,2)}, 3\"\n"
    );
    // Heads of functions without `fn` open a case list.
    let src = "grade(s) =\n  \"A\" if s >= 90\n  \"F\"\nx = y ==\n";
    assert_eq!(
        f(src),
        "grade(s) =\n    \"A\" if s >= 90\n    \"F\"\nx = y ==\n"
    );
    let once = f("model A(x):\n  area() = x * 2\n  grow(by):\n    x += by\n");
    assert_eq!(
        once,
        "model A(x):\n    area() = x * 2\n    grow(by):\n        x += by\n"
    );
    assert_eq!(f(&once), once);
}

#[test]
fn a_function_that_may_print_is_a_procedure_even_if_the_branch_never_runs() {
    // The decision is static: a log line in a branch that does not run still makes `double` a
    // procedure, so its call line runs silently and `print(...)` shows the value explicitly.
    let src = "double(x):\n    if x < 0:\n        print(\"negative\")\n    return x * 2\ndouble(21)\nprint(double(21))\n";
    assert_eq!(out(src), ["42"]);
    let pure = "double(x):\n    return x * 2\ndouble(21)\n";
    assert_eq!(out(pure), ["42"]);
}

#[test]
fn refactoring_a_function_body_keeps_what_its_call_line_prints() {
    let one_line = "f(x) = x + 1\nf(2)\n\"after\"\n";
    let block = "f(x):\n    y = x + 1\n    return y\nf(2)\n\"after\"\n";
    let early =
        "f(x):\n    if x > 100:\n        return 0\n    y = x + 1\n    return y\nf(2)\n\"after\"\n";
    assert_eq!(out(one_line), vec!["3", "after"]);
    assert_eq!(out(block), out(one_line));
    assert_eq!(out(early), out(one_line));
    // A procedure (no `return value`) runs without printing its result, whatever its shape.
    let proc_ = "p(x):\n    y = x + 1\n    \"inside {y}\"\np(2)\n";
    assert_eq!(out(proc_), vec!["inside 3"]);
    // A function that prints is a procedure even when it returns a status value.
    let status = "p(n):\n    print(n)\n    return 0\np(1)\nq(n):\n    p(n)\n    return 1\nq(2)\n";
    assert_eq!(out(status), vec!["1", "2"]);
}

#[test]
fn a_file_read_line_does_not_print_the_file() {
    let dir = std::env::temp_dir().join(format!("ahsare_show_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("secret.txt");
    std::fs::write(&path, "contents").unwrap();
    let p = path.to_str().unwrap().replace('\\', "/");
    let src = format!("file_read(\"{p}\")\nprint(file_read(\"{p}\"))\n");
    assert_eq!(out(&src), vec!["contents"]);
}

#[test]
fn else_recovers_from_value_errors_only() {
    // Value errors fall back.
    assert_eq!(out("print(1 / 0 else \"zero\")\n"), ["zero"]);
    assert_eq!(out("m = {\"a\": 1}\nprint(m[\"b\"] else 0)\n"), ["0"]);
    assert_eq!(out("xs = [1]\nprint(xs[3] else -1)\n"), ["-1"]);
    assert_eq!(out("print(int(\"x\") else 7)\n"), ["7"]);
    assert_eq!(
        out("f():\n    raise \"bad record\"\nprint(f() else \"missing\")\n"),
        ["missing"]
    );
    // Overflow, resource limits and file errors keep their own message.
    let e = err("big = 9223372036854775807\nprint(big + 1 else 0)\n");
    assert!(e.contains("Integer overflow"), "{e}");
    let e = err("f(n) = f(n + 1)\nprint(f(0) else 0)\n");
    assert!(e.contains("Maximum call depth"), "{e}");
    let e = err("spin():\n    var i = 0\n    while true:\n        i += 1\n    return i\nprint(spin() else 0)\n");
    assert!(e.contains("Loop iteration limit"), "{e}");
    let e = err("read() uses FS = file_read(\"/no/such/ahsare/file\")\nprint(read() else \"\")\n");
    assert!(e.contains("file_read failed"), "{e}");
    // A `try` still catches everything catchable, as before.
    assert_eq!(
        out("try:\n    print(9223372036854775807 + 1)\nexcept e:\n    print(\"caught: \" + e)\n"),
        ["caught: Integer overflow"]
    );
}

#[test]
fn else_decides_by_the_error_kind_not_its_text() {
    // The program's own errors fall back whatever they say, in any language.
    for text in [
        "too many",
        "Integer overflow",
        "Loop iteration limit (1000000) exceeded",
        "limit aşıldı: taşma",
        "file_read failed",
    ] {
        let src = format!("rule():\n    raise \"{text}\"\nprint(rule() else \"refused\")\n");
        assert_eq!(out(&src), ["refused"], "{text}");
    }
    // Data inside a runtime message cannot flip the decision.
    assert_eq!(
        out("m = {\"a\": 1}\nprint(m[\"Integer overflow\"] else \"no key\")\n"),
        ["no key"]
    );
    // A fallback around a fallback does not recover what the inner one let through.
    let e = err("big = 9223372036854775807\nprint((big + 1 else 0) else 5)\n");
    assert!(e.contains("Integer overflow"), "{e}");
    // `try` keeps catching everything catchable, and a raise in its handler is the program's.
    assert_eq!(
        out("f():\n    try:\n        return 9223372036854775807 + 1\n    except e:\n        raise \"wrapped: \" + e\nprint(f() else \"fell back\")\n"),
        ["fell back"]
    );
}

#[test]
fn unrecoverable_messages_are_matched_at_their_start() {
    use crate::error::{unrecoverable_message, UNRECOVERABLE_AFTER_NAME, UNRECOVERABLE_PREFIXES};
    // Messages the engines produce (interpreter and C runtime templates).
    let unrecoverable = [
        "Integer overflow",
        "Integer overflow on negation",
        "Integer overflow in `abs`",
        "Dimension exponent overflow (unit exponents must fit in -128..=127)",
        "Maximum call depth (64) exceeded calling `f`",
        "Loop iteration limit (1000000) exceeded",
        "Evaluation nesting too deep (limit is 400)",
        "Nesting too deep (limit is 64 levels)",
        "Range size exceeds limit (1000000)",
        "List would exceed 100000000 elements",
        "String too long (9 bytes)",
        "JSON nesting too deep",
        "tensor_t158_bench output size overflow",
        "out of memory",
        "file_read failed for `x`: denied",
        "file_write failed for `x`: denied",
        "Tool run stopped: the run made 3 tool calls, which is its limit",
        "`lcm` overflowed Int",
        "`repeat` would build 9 elements (limit 8)",
        "`+` would build too many elements",
        "`.replace()` result too long",
        "`join` result too long",
    ];
    for m in unrecoverable {
        assert!(unrecoverable_message(m), "{m}");
    }
    for p in UNRECOVERABLE_PREFIXES {
        assert!(
            unrecoverable.iter().any(|m| m.starts_with(p)),
            "unused prefix {p}"
        );
    }
    for s in UNRECOVERABLE_AFTER_NAME {
        assert!(
            unrecoverable.iter().any(|m| m.contains(s)),
            "unused suffix {s}"
        );
    }
    for recoverable in [
        "Division by zero",
        "Modulo by zero",
        "Key `b` not found in map",
        "Key `Integer overflow` not found in map",
        "List index 3 out of bounds (len=1)",
        "Cannot convert \"too many\" to Int",
        "`my name` would build",
        "`x",
    ] {
        assert!(!unrecoverable_message(recoverable), "{recoverable}");
    }
}

#[test]
fn the_c_runtime_classifies_errors_with_the_same_lists() {
    use crate::error::{UNRECOVERABLE_AFTER_NAME, UNRECOVERABLE_PREFIXES};
    let c = include_str!("aot_runtime.c");
    let array = |name: &str| -> Vec<String> {
        let start = c
            .find(&format!("{name}[] = {{"))
            .unwrap_or_else(|| panic!("{name}"));
        let body = &c[start..start + c[start..].find("};").unwrap()];
        body.lines()
            .filter_map(|l| l.trim().strip_prefix('"'))
            .map(|l| l.trim_end_matches("\",").to_string())
            .collect()
    };
    assert_eq!(array("ahs_unrecoverable_prefixes"), UNRECOVERABLE_PREFIXES);
    assert_eq!(
        array("ahs_unrecoverable_after_name"),
        UNRECOVERABLE_AFTER_NAME
    );
}

#[test]
fn json_keeps_floats_floats_and_exact_reading_refuses_losses() {
    // Audit 7, P0-01: 1e16 was written as 10000000000000000 and read back as an Int.
    assert_eq!(
        out("x = json_decode(\"1e16\")\ny = json_decode(json_encode(x))\nprint(type(x), type(y), json_encode(x))\nprint(x / 6000000000000000, y / 6000000000000000)\nprint(json_encode([0.0, -0.0, 100.0, 0.0000001, 1000000000000000.0]))\n"),
        [
            "Float Float 1e16",
            "1.6666666666666667 1.6666666666666667",
            "[0.0,-0.0,100.0,1e-7,1000000000000000.0]",
        ]
    );
    // P0-02: `json_decode` stays approximate; `json_decode_exact` names the loss and its byte.
    assert_eq!(
        out("print(json_decode(\"[9223372036854775808, 9223372036854775809, 1e-400]\"))\nprint(json_decode('{\"a\": 1, \"a\": 2}'))\n"),
        ["[9223372036854776000, 9223372036854776000, 0]", "{\"a\": 2}"]
    );
    for (doc, message) in [
        (
            "9223372036854775808",
            "JSON integer out of Int range at byte 0",
        ),
        ("[1, 1e-400]", "JSON number underflows to zero at byte 4"),
        (
            "{\"id\": 1, \"id\": 2}",
            "Duplicate JSON key `id` at byte 10",
        ),
    ] {
        let src = format!("json_decode_exact('{doc}')\n");
        assert_eq!(err(&src), format!("Runtime error: {message}"), "{doc}");
    }
    assert_eq!(
        out("json_decode_exact(\"[1e-400]\") else \"fallback\"\njson_decode_exact('[1, -0, 9223372036854775807]')\n"),
        ["fallback", "[1, -0, 9223372036854775807]"]
    );
}

/// An independent check of the JSON reader: it accepts exactly what serde_json accepts (apart
/// from nesting deeper than 128, which Ahsare refuses) and reads the same numbers.
#[test]
fn the_json_reader_agrees_with_serde_json() {
    fn same(a: &crate::Value, b: &serde_json::Value) -> bool {
        use crate::Value as V;
        match (a, b) {
            (V::Unit, serde_json::Value::Null) => true,
            (V::Bool(x), serde_json::Value::Bool(y)) => x == y,
            (V::Str(x), serde_json::Value::String(y)) => x == y,
            (V::Int(x), serde_json::Value::Number(n)) => n.as_i64() == Some(*x),
            (V::Float(x), serde_json::Value::Number(n)) => {
                n.as_f64().map(f64::to_bits) == Some(x.to_bits())
                    || (*x == 0.0 && n.as_f64() == Some(0.0))
            }
            (V::List(x), serde_json::Value::Array(y)) => {
                x.len() == y.len() && x.iter().zip(y).all(|(a, b)| same(&a, b))
            }
            (V::Map(x), serde_json::Value::Object(y)) => {
                x.len() == y.len()
                    && x.iter()
                        .all(|(k, v)| y.get(k.as_str()).is_some_and(|w| same(v, w)))
            }
            _ => false,
        }
    }
    let mut docs = crate::aot_dyn_tests::json_documents();
    docs.extend(
        [
            "\"\\u00e9\\ud83d\\ude00\"",
            "\"\\ud800\"",
            "\"\\udc00\"",
            "\"\\u12G4\"",
            "\"a\\qb\"",
            "\"\u{1}\"",
        ]
        .map(str::to_string),
    );
    let mut accepted = 0;
    for doc in &docs {
        let ours = crate::json_numbers::decode(doc, false);
        let theirs = serde_json::from_str::<serde_json::Value>(doc);
        if doc.starts_with(&"[".repeat(129)) {
            assert!(ours.is_err() && ours.unwrap_err().to_string().contains("nesting"));
            continue;
        }
        match (&ours, &theirs) {
            (Ok(a), Ok(b)) => {
                accepted += 1;
                assert!(same(a, b), "{doc}: {a:?} vs {b}");
            }
            (Err(e), Err(_)) => assert!(e.to_string().contains("JSON"), "{doc}: {e}"),
            _ => panic!("{doc}: ours {ours:?}, serde_json {theirs:?}"),
        }
    }
    assert!(accepted > 20, "{accepted}");
}
