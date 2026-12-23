//! Differential tests for the dynamic native backend: every program is run by the
//! interpreter and compiled to a native binary with clang, and the two outputs must match
//! line for line. On Linux the binaries are built with AddressSanitizer and
//! UndefinedBehaviorSanitizer, so reference-counting mistakes fail the test as well.

use crate::{emit_general_c99, AhsareInterpreter, Value};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

/// Output of `ahsare run` (entry-function rules included), or `None` on a runtime error.
fn interpreter_output(src: &str) -> Option<Vec<String>> {
    let mut interp = AhsareInterpreter::from_source(src).ok()?;
    let module = interp.lower_to_binary_ast("diff");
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
    if let Some(name) = entry {
        let _: Value = interp.eval_fn(&name, &[]).ok()?;
    }
    Some(interp.logs().to_vec())
}

/// Whether the native tests can run here: wherever clang is, Linux, macOS and Windows alike.
/// With `AHSARE_REQUIRE_CLANG=1` (set by the CI test jobs) a missing toolchain is a failure,
/// never a silent skip. Any other value, including the empty string, does not require it.
pub(crate) fn native_toolchain_ready() -> bool {
    let ready = clang_available();
    if !ready && clang_required(std::env::var("AHSARE_REQUIRE_CLANG").ok().as_deref()) {
        panic!("AHSARE_REQUIRE_CLANG is set but clang is not available on this host");
    }
    if !ready {
        eprintln!("SKIPPED: native tests need clang");
    }
    ready
}

fn clang_required(value: Option<&str>) -> bool {
    value == Some("1")
}

#[test]
fn only_the_value_1_requires_clang() {
    assert!(clang_required(Some("1")));
    assert!(!clang_required(Some("")));
    assert!(!clang_required(Some("0")));
    assert!(!clang_required(None));
}

fn clang_available() -> bool {
    Command::new("clang")
        .arg("--version")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

fn scratch_dir() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ahsare_dyn_tests_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Compiles `src` natively; returns (succeeded, stdout lines, stderr).
fn native_output(src: &str) -> (bool, Vec<String>, String) {
    let c =
        emit_general_c99(src, "diff.ahs").unwrap_or_else(|e| panic!("emit failed: {e:?}\n{src}"));
    native_output_of(src, &c)
}

/// Compiles the C translation unit `c` (emitted for `src`); returns (succeeded, stdout lines,
/// stderr).
fn native_output_of(src: &str, c: &str) -> (bool, Vec<String>, String) {
    native_output_with(src, c, false)
}

/// [`native_output_of`]; with `show_return` the binary is run as `ahsare run` runs it, asked
/// for the entry function's result line.
fn native_output_with(src: &str, c: &str, show_return: bool) -> (bool, Vec<String>, String) {
    native_output_env(src, c, show_return, &[])
}

/// [`native_output_with`], the binary run with `envs` set besides.
fn native_output_env(
    src: &str,
    c: &str,
    show_return: bool,
    envs: &[(&str, &str)],
) -> (bool, Vec<String>, String) {
    let bin = compile_native(src, c);
    let result = run_binary_env(&bin, show_return, envs);
    // Sanitizer binaries are large; nothing is left behind in the temporary directory.
    let _ = std::fs::remove_file(&bin);
    result
}

/// Compiles the C translation unit `c` (emitted for `src`) with the checks of these tests; the
/// binary's path (the caller removes it).
pub(crate) fn compile_native(src: &str, c: &str) -> std::path::PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = scratch_dir();
    let c_path = dir.join(format!("p{n}.c"));
    let bin = dir.join(format!("p{n}{}", std::env::consts::EXE_SUFFIX));
    std::fs::write(&c_path, c).unwrap();
    let mut cmd = Command::new("clang");
    cmd.args(["-std=c99", "-O1", "-g", "-Wall", "-Wextra", "-Werror"]);
    if cfg!(target_os = "linux") {
        cmd.args([
            "-fsanitize=address,undefined",
            "-fno-sanitize-recover=undefined",
            "-fno-omit-frame-pointer",
        ]);
    }
    let out = platform_args(&mut cmd)
        .arg(&c_path)
        .arg("-o")
        .arg(&bin)
        .output()
        .unwrap();
    let _ = std::fs::remove_file(&c_path);
    assert!(
        out.status.success(),
        "clang failed:\n{}\n{src}",
        String::from_utf8_lossy(&out.stderr)
    );
    bin
}

/// What clang needs beyond the common flags on this platform.
fn platform_args(cmd: &mut Command) -> &mut Command {
    if cfg!(windows) {
        // The Microsoft C library marks standard functions (snprintf, strtod) as deprecated,
        // and its maths functions need no separate library.
        cmd.arg("-D_CRT_SECURE_NO_WARNINGS")
    } else {
        cmd.args(["-lm", "-pthread"])
    }
}

fn run_binary(bin: &Path, show_return: bool) -> (bool, Vec<String>, String) {
    run_binary_env(bin, show_return, &[])
}

fn run_binary_env(
    bin: &Path,
    show_return: bool,
    envs: &[(&str, &str)],
) -> (bool, Vec<String>, String) {
    let out = Command::new(bin)
        .envs(envs.iter().copied())
        .env("ASAN_OPTIONS", "detect_leaks=1")
        .env(crate::SHOW_RETURN_ENV, if show_return { "1" } else { "" })
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr).to_string();
    // Split on `\n` only: a `\r` the C library added (Windows text mode) stays in the line and
    // fails the comparison, so the bytes must match the interpreter's, not just the lines.
    let lines = match stdout.strip_suffix('\n') {
        Some(body) => body.split('\n').map(str::to_string).collect(),
        None if stdout.is_empty() => Vec::new(),
        None => panic!("native stdout does not end with a newline: {stdout:?}"),
    };
    (out.status.success(), lines, stderr)
}

/// Asserts the native binary behaves like the interpreter: same lines on success, and a
/// clean `error:` exit (no sanitizer report) when the interpreter fails.
fn assert_same(src: &str) {
    assert_same_as(src, native_output(src));
}

/// A program compiled by the dynamic backend (also where the typed backend would take it)
/// against `ahsare run`: the same lines, also before an error, and the same first line of the
/// error. No sanitizer report on the way.
pub(crate) fn assert_same_run(src: &str) {
    assert_same_run_env(src, &[]);
}

/// [`assert_same_run`], the binary run with `envs` set besides.
pub(crate) fn assert_same_run_env(src: &str, envs: &[(&str, &str)]) {
    let tokens = crate::lexer::lex(src).unwrap_or_else(|e| panic!("lex failed: {e:?}\n{src}"));
    let program =
        crate::parser::parse(&tokens).unwrap_or_else(|e| panic!("parse failed: {e:?}\n{src}"));
    crate::checker::check_program(&program)
        .unwrap_or_else(|e| panic!("check failed: {e:?}\n{src}"));
    let c = crate::aot_dyn::emit_dynamic_c99(&program, "diff.ahs")
        .unwrap_or_else(|e| panic!("emit failed: {e:?}\n{src}"));
    let (ok, lines, stderr) = native_output_env(src, &c, false, envs);
    assert!(
        !stderr.contains("Sanitizer") && !stderr.contains("runtime error"),
        "sanitizer report:\n{stderr}\n{src}"
    );
    let run = crate::run_source(src);
    assert_eq!(lines, run.stdout, "\n{src}");
    match run.error {
        None => assert!(ok, "native run failed: {stderr}\n{src}"),
        Some(e) => {
            assert!(
                !ok,
                "native run succeeded but the interpreter failed: {e:?}\n{src}"
            );
            let text = e.format_diagnostic("diff.ahs", src);
            assert_eq!(
                stderr.lines().next(),
                text.lines().next(),
                "the two engines stop with different errors\n{src}"
            );
        }
    }
}

fn assert_same_as(src: &str, native: (bool, Vec<String>, String)) {
    let (ok, lines, stderr) = native;
    assert!(
        !stderr.contains("Sanitizer") && !stderr.contains("runtime error"),
        "sanitizer report:\n{stderr}\n{src}"
    );
    match interpreter_output(src) {
        Some(expected) => {
            assert!(ok, "native run failed: {stderr}\n{src}");
            assert_eq!(lines, expected, "\n{src}");
        }
        None => {
            assert!(
                !ok,
                "native run succeeded but the interpreter failed:\n{src}"
            );
            assert!(stderr.starts_with("error: "), "{stderr}");
        }
    }
}

const PROGRAMS: &[&str] = &[
    // Value semantics: copies never alias, nested mutation goes through places.
    r#"var a = [[1, 2], [3]]
var b = a
b[0].push(9)
a[1][0] = 7
print(a, b)
var m = {"x": [1], "y": []}
var n = m
n["x"].append(5)
m["z"] = [0]
print(m, n, len(m))
var s = a[0]
s.pop()
print(s, a[0])
"#,
    // Models, defaults, positional and named construction, field updates.
    r#"model Point:
    x: Int
    y: Int = 0
    tag: String = "p"

fn shift(p: Point, dx: Int) -> Point:
    p.x += dx
    return p

let a = Point(1, 2)
let b = shift(a, 10)
var c = Point(x: 5)
c.tag = "moved"
c.y -= 3
print(a, b, c)
print([p.x for p in [a, b, c] if p.x > 1])
var grid = [Point(0), Point(1)]
grid[1].x = 42
print(grid[1].x, grid[0] == Point(0), grid[0] != grid[1])
"#,
    // Strings: methods, slicing, indexing, case mapping, interpolation.
    r#"let s = "  Merhaba Dünya, İstanbul  "
let t = s.trim()
print(t.upper(), t.lower())
print(t.split(", "), t.split(), t.chars()[0:3], t[-1], t[0])
print(t.replace("a", "4"), t.find("Dünya"), t.find("yok"), t.contains("ist"))
print(t.starts_with("Mer"), t.endswith("bul"), "ab" * 3, "-".join(["x", "y"]))
print("{t[0:7]}|{len(t)}|{1.5}|{true}|{[1, "a"]}|{{"k": 2.0}}")
print("line1\nline2\n".lines(), "a\tb".split())
"#,
    // Numbers: checked arithmetic, division and remainder signs, float rendering.
    r#"print(7 / 2, -7 / 2, 7 % -3, -7 % 3, 7.5 % 2, -0.0, 1000000000000.0 * 1000000000.0, 0.1 + 0.2, 2.0 if false else 3.0)
print(1 / 3.0, 100.0, 0.00000015, int(3.9), int(-3.9), float(2), str(12) + "!", int("42"), float("2.5"))
print(abs(-4), abs(-2.5), min(3, 1.5), max(2, 2.0), gcd(12, 18), lcm(4, 6), 2 < 2.5, 3 == 3.0)
print(sum([1, 2.5]), sum([]), sorted([3, 1.5, 2]), reversed([1, 2, 3]), 9223372036854775807)
"#,
    // Control flow, recursion, early returns from nested loops, while.
    r#"fn find(grid, target):
    for row in grid:
        for v in row:
            if v == target:
                return "found {v}"
    return "missing"

fn fib(n):
    return n if n < 2 else fib(n - 1) + fib(n - 2)

fn collatz(n):
    var steps = 0
    while n != 1:
        n = n / 2 if n % 2 == 0 else 3 * n + 1
        steps += 1
    steps

print(find([[1, 2], [3, 4]], 3), find([[1]], 9), fib(20), collatz(27))
var i = 0
var acc = []
while i < 5:
    if i % 2 == 0 and i != 4 or i == 1:
        acc.push(i)
    i += 1
print(acc, not true, true and false, false or true)
"#,
    // Stdlib collection functions and comprehension unpacking.
    r#"let words = "the cat and the hat and the bat".split()
let c = counts(words)
print(c, c.keys(), c.values(), c.items()[0])
for w, n in c.items():
    if n > 1:
        print(w, n)
print(zip([1, 2, 3], ["a", "b"]), enumerate(["x", "y"]), any([]), all([]))
print([a * b for a, b in zip([1, 2], [3, 4])], [i for i, w in enumerate(words) if w == "the"])
let pairs = {"b": 2, "a": 1}
print(pairs.get("a", 0), pairs.get("z", -1), "a" in pairs, 3 not in [1, 2])
print([1, 2] + [3], [0] * 3, [5, 1, 4].index(4), [1, 3, 5, 7].binary_search(5), [1, 3].binary_search(2))
let a, b = 1, 2
var x, y = [10, 20]
x, y = y, x
print(a, b, x, y)
"#,
    // Sorting in place, slices with open bounds, negative indexes, map iteration.
    r#"var xs = [5, 3, 9, 1]
xs.sort()
let ys = xs
xs.reverse()
print(xs, ys, xs[1:], xs[:2], xs[-2:], xs[-1], xs.pop(), xs)
var total = 0
for k in {"b": 2, "a": 1}:
    total += len(k)
for ch in "abc":
    total += 1
print(total, [k for k in {"z": 1, "y": 2}], sorted(["b", "a", "C"]))
"#,
    // JSON round trips and nested structures.
    r#"let data = json_decode("\{\"n\": [1, 2.5, true, null], \"s\": \"a\\\"b\", \"o\": \{}}")
print(data, data["n"][1], json_encode(data))
print(json_encode([1, "x", {"k": [false]}]), json_encode("é\n"))
"#,
    // Turkish identifiers and keywords compile to valid C names.
    r#"işlev kare(sayı):
    döndür sayı * sayı

değişken toplam = 0
için i içinde 1..4:
    toplam += kare(i)
yaz("toplam: {toplam}")
tanım kareler = [kare(ö) for ö in 1..4]
yaz(kareler, "ğüşıöç".upper())
"#,
    // Runtime errors exit cleanly with a message.
    "let xs = [1, 2]\nprint(xs[0])\nprint(xs[5])\n",
    "print(1)\nprint(10 / (2 - 2))\n",
    "let m = {\"a\": 1}\nprint(m[\"b\"])\n",
    "print(9223372036854775807 + 1)\n",
    "fn f(n):\n    return f(n + 1)\nprint(f(0))\n",
    // Integer-only programs (typed backend): one-expression functions, case lists, recursion,
    // checked math.
    "fn sq(n) = n * n\nfn pick(n) =\n    n if n > 2\n    0 - n\nprint(sq(9), pick(5), pick(1), -sq(3) % 4)\n",
    // v3: functions without `fn`, dot calls, `else` fallbacks, truthy conditions,
    // elementwise list arithmetic.
    "factorial(n) = 1 if n <= 1 else n * factorial(n - 1)\nhanoi(n, a, b):\n    if n:\n        hanoi(n - 1, a, b)\n        \"{n}: {a}->{b}\"\nmodel Item(price, qty):\n    total() = price * qty\nfor a, b in [[10,2],[5,0]]: \"{a} / {b} = {a / b else \"error\"}\"\n5.factorial\n12.gcd(18)\nhanoi(2, \"A\", \"C\")\ncart = [Item(50,3), Item(225,1)]\n(cart.price * cart.qty).sum\ncart[0].total\n[10, 20] - [1, 2]\n[7.5, 9] / [2, 3]\nn = 3\nwhile n:\n    n -= 1\n\"{n} {\"y\" if [1] else \"n\"} {\"y\" if \"\" else \"n\"} {not 0} {any([0, \"\", 3])}\"\n2..20 where all(it % d for d in 2..it if d * d <= it)\n[1, 2] * [3] else \"length\"\n",
    "if [1, 2] * [3]: 1\n",
    "model M(a)\nwhile M(1): 1\n",
    // Branches of different types (once compiled by the typed backend into a crash).
    "print(\"F\" if 1 == 0 else 7)\nfor i in 1 to 4: \"Fizz\" if i % 3 == 0 else i\n",
    // v2 data: paren-less calls, map and column access, csv, matmul, digits, type, map pairs.
    "rows = csv(\"name,qty,price\\napple,3,1.5\\n\\\"pear, ripe\\\",5,-2\\n\")\nfor rows: \"{it.name}: {it.qty}\"\nrows.qty.sum\nrows.price\n[[1, 2], [3, 4]] @ [[5, 6], [7, 8]]\n12345.digits.sum\n(1..10 where it.even).len\nfor k, v in \"b a b\".split.counts: \"{k}={v}\"\njson_decode('{\"u\": [{\"n\": 1}, {\"n\": 2}]}').u.n\n\"Hi\".upper\ntype(rows)\n",
    "csv(\"a,b\\n1\\n\")\n",
    "[[1, 2]] @ [[1, 2]]\n",
    // v2 records: one-line models, block methods that update the record, value methods,
    // dispatch on the model when two models declare the same method.
    "model Account(owner, balance):\n    fn deposit(amount):\n        balance += amount\n        \"{owner}: {balance}\"\n    fn rich() = balance > 120\nmodel Box(w, h):\n    fn area() = w * h\nmodel Sq(s):\n    fn area() = s * s\nacc = Account(\"Ayse\", 100)\nacc.deposit(50)\nacc.rich\nfor [Box(2, 3), Sq(4)]: it.area()\ntype(acc)\n",
    // v2 value lines, nameless loops, inclusive ranges, `repeat` and `where`.
    "\"Hello\"\n2 * 21\nfor 1 to 3: it * it\nrepeat 2: \"tick\"\nfn tri(n):\n    \"tri {n}\"\n    return n * (n + 1) / 2\nprint(tri(4))\n1..10 where it % 3 == 0\n",
    "fn fact(n):\n    return 1 if n < 2 else n * fact(n - 1)\nprint(fact(20))\nprint(fact(21))\n",
    // Full Unicode case mapping from the shared tables, including final sigma.
    "print(\"ą\".upper(), \"ﬃ\".upper(), \"ΟΣ\".lower(), \"Ա\".lower(), \"ışık\".upper(), \"ΟΔΟΣ ΣΑ.\".lower())\nprint(\"İSTANBUL\".lower(), \"straße\".upper(), \"ǅ\".lower(), \"ΑΣ\u{301}\".lower())\n",
    // JSON numbers follow RFC 8259 in both paths.
    "print(json_decode(\"[0, -0, 1.5e2, 1E-2, -12.5, 9223372036854775807, 9223372036854775808]\"))\n",
    "print(json_decode(\"1e400\"))\n",
    "print(json_decode(\"01\"))\n",
    "print(json_decode(\"1e\"))\n",
    "print(json_decode(\"1+2\"))\n",
    "print(json_decode(\"1.\"))\n",
    "print(json_decode(\"-\"))\n",
    "print(json_decode(\".5\"))\n",
    "print(json_decode(\"[1,]\"))\n",
    // Text to number conversion: Rust's grammar, Unicode trimming, whole length checked.
    "print(float(\" 2.5 \"), float(\"1.\"), float(\".5\"), float(\"+.5e1\"), float(\"-0\"), float(\"1e-400\"), float(\"\u{a0}7\u{2003}\"), int(\" -12 \"), int(\"+3\"))\n",
    "print(float(\"1e400\"))\n",
    "print(float(\"inf\"))\n",
    "print(float(\"nan\"))\n",
    "print(float(\"0x10\"))\n",
    "print(float(\"1_0\"))\n",
    "print(float(\"1e\"))\n",
    "print(float(\"\"))\n",
    "print(float(json_decode(\"\\\"1\\\\u0000\\\"\")))\n",
    "print(float(json_decode(\"\\\"1.5\\\\u00002\\\"\")))\n",
    "print(int(json_decode(\"\\\"1\\\\u0000\\\"\")))\n",
    "print(int(\"9223372036854775808\"))\n",
    // Long strings and integer limits through both C backends.
    "let s = \"x\" * 600\nlet t = s + s + s\nprint(len(t), t[599:601], len(\"{t}{t}\"))\n",
    "fn big(n):\n    return n * 3037000499\nprint(big(3037000499))\nprint(big(3037000500))\n",
    "fn neg(n):\n    return 0 - n - 1\nprint(neg(9223372036854775807))\nprint(neg(neg(9223372036854775807)))\n",
    // Units of measure keep their dimensions and labels.
    r#"let d = 100.0 Meter
let t = 8.0 Second
let v = d / t
print(v, v * t, d + 5.0 Meter, -d, abs(-d), 3 * d, d / 4, 2 / t, d * d)
print(d > 50.0 Meter, d == 100.0 Meter, [d, 2.0 Meter], sorted([d, 1.0 Meter]), max(d, 3.0 Meter))
print(sum([1.0 USD, 2.5 USD]) if false else 12.5 USD * 3, "{v}", json_encode([d, 0.0 USD]), d / d)
"#,
    "let xs = [1.0 Meter, 2.0 Second]\nprint(xs[0])\nprint(xs[0] + xs[1])\n",
    "let xs = [1.0 Meter, 2]\nprint(xs[0] < xs[1])\n",
    "print(sorted([1.0 Meter, 2.0 Second]))\n",
    // try / except / raise: messages, unwinding through calls and loops, nesting, returns.
    r#"fn bol(a, b):
    let xs = [a, b, "{a}/{b}"]
    return a / b
fn guvenli(a, b):
    try:
        return bol(a, b)
    except e:
        print("yakalandı: " + e)
        return 0
print(guvenli(7, 2), guvenli(1, 0))
var toplam = 0
for i in 0..5:
    try:
        let m = {"k": [i, i]}
        if i % 2 == 1:
            raise "tek {i}"
        toplam += m["k"][0]
    except hata:
        print(hata, toplam)
print("toplam", toplam)
"#,
    r#"fn derin(n):
    let tampon = [n, "x" * n]
    if n == 0:
        fırlat ([1, "iki", {"a": 3.5}])
    return derin(n - 1)
dene:
    derin(50)
yakala h:
    yaz("derin:", h)
try:
    try:
        let ys = [1, 2]
        print(ys[9])
    except inner:
        print("iç")
        raise "yeniden: " + inner
except dis:
    print(len(dis) > 0)
try:
    print(int("abc"))
except:
    print("int hatası")
try:
    let d = {"a": 1}
    print(d["b"])
except e:
    print("anahtar yok")
try:
    print("ara {1 / 0} son")
except e:
    print("interp")
var x = 1
try:
    x = 5
    raise x
except e:
    print(x, e)
"#,
    r#"fn f():
    try:
        return "gövde"
    except e:
        return "yakala"
fn g():
    try:
        raise "r"
    except e:
        return "yakala " + e
print(f(), g(), f())
try:
    print(f())
    raise 1
except:
    print(g())
"#,
    r#"fn sonsuz(n):
    if n < 0:
        return 0
    return sonsuz(n + 1)
try:
    sonsuz(0)
except e:
    print("derinlik")
print("devam")
"#,
    "raise \"yakalanmadı\"\n",
    // `else` falls back on value errors only; overflow and limits propagate.
    "print(1 / 0 else \"zero\")\nxs = [1]\nprint(xs[3] else -1)\nm = {\"a\": 1}\nprint(m[\"b\"] else 0)\n",
    "big = 9223372036854775807\nprint(\"before\")\nprint(big + 1 else 0)\n",
    "f(n) = n if n < 0 else f(n + 1)\nprint(f(0) else 0)\n",
    // The decision follows the error's kind, not its text: raised errors always fall back,
    // whatever they say; a key named like a limit is still a missing key; a nested fallback
    // does not recover an overflow the inner one let through.
    "rule(n):\n    if n > 3:\n        raise \"too many items (limit 3): Integer overflow\"\n    return n\nprint(rule(5) else \"refused\")\nm = {\"a\": 1}\nprint(m[\"Integer overflow\"] else \"no key\")\nprint(rule(2) else 0)\n",
    "big = 9223372036854775807\nprint((big + 1 else 0) else 5)\n",
    r#"fn f():
    raise {"kod": 7}
print(1)
f()
"#,
];

#[test]
fn native_programs_match_the_interpreter() {
    if !native_toolchain_ready() {
        return;
    }
    for src in PROGRAMS {
        assert_same(src);
    }
    eprintln!(
        "native differential: {} programs compiled and run (ASan/UBSan: {})",
        PROGRAMS.len(),
        cfg!(target_os = "linux")
    );
}

#[test]
fn native_v4_programs_match_the_interpreter() {
    if !native_toolchain_ready() {
        return;
    }
    for src in crate::v4_tests::NATIVE_PROGRAMS {
        assert_same(src);
    }
}

#[test]
fn native_v5_programs_match_the_interpreter() {
    if !native_toolchain_ready() {
        return;
    }
    for (src, expected) in crate::v5_tests::NATIVE_PROGRAMS {
        let (ok, lines, stderr) = native_output(src);
        assert!(ok && !stderr.contains("Sanitizer"), "{stderr}\n{src}");
        assert_eq!(lines, *expected, "{src}");
    }
    let (ok, lines, stderr) = native_output(crate::v5_tests::LATER_ARGUMENT);
    assert!(ok && !stderr.contains("Sanitizer"), "{stderr}");
    assert_eq!(lines, crate::v5_tests::LATER_ARGUMENT_LINES);
    for (src, message) in crate::v5_tests::FORMAT_ERRORS {
        let (_, first) = native_result(src);
        assert_eq!(first, format!("error: {message}"), "{src}");
    }
    for (src, root, callee) in crate::v5_tests::TWO_WAYS {
        let (_, first) = native_result(src);
        let message = crate::v5_tests::two_ways_message(root, callee);
        assert_eq!(first, format!("error: {message}"), "{src}");
    }
}

#[test]
fn native_v10_programs_match_the_interpreter() {
    if !native_toolchain_ready() {
        return;
    }
    for (src, expected) in crate::v10_tests::NATIVE_PROGRAMS {
        let (ok, lines, stderr) = native_output(src);
        assert!(ok && !stderr.contains("Sanitizer"), "{stderr}\n{src}");
        assert_eq!(lines, *expected, "{src}");
    }
    for (src, printed, message) in crate::v10_tests::NATIVE_ERRORS {
        let (lines, first) = native_result(src);
        assert_eq!(lines, *printed, "{src}");
        assert_eq!(first, format!("error: {message}"), "{src}");
    }
}

/// Loop lines (docs/DESIGN_V15.md) built into a native program: the lines that hold change
/// nothing, a broken one stops the program with the interpreter's message.
#[test]
fn native_loop_lines_match_the_interpreter() {
    if !native_toolchain_ready() {
        return;
    }
    for (src, expected) in crate::v15_tests::NATIVE_PROGRAMS {
        let (ok, lines, stderr) = native_output(src);
        assert!(ok && !stderr.contains("Sanitizer"), "{stderr}\n{src}");
        assert_eq!(lines, *expected, "{src}");
    }
    for (src, printed, message) in crate::v15_tests::NATIVE_ERRORS {
        let (lines, first) = native_result(src);
        assert_eq!(lines, *printed, "{src}");
        assert_eq!(first, format!("error: {message}"), "{src}");
    }
}

#[test]
fn native_v21_programs_match_the_interpreter() {
    if !native_toolchain_ready() {
        return;
    }
    for (src, expected) in crate::v21_tests::NATIVE_PROGRAMS {
        let (ok, lines, stderr) = native_output(src);
        assert!(ok && !stderr.contains("Sanitizer"), "{stderr}\n{src}");
        assert_eq!(lines, *expected, "{src}");
    }
}

#[test]
fn native_v22_programs_match_the_interpreter() {
    if !native_toolchain_ready() {
        return;
    }
    for (src, expected) in crate::v22_tests::NATIVE_PROGRAMS {
        let (ok, lines, stderr) = native_output(src);
        assert!(ok && !stderr.contains("Sanitizer"), "{stderr}\n{src}");
        assert_eq!(lines, *expected, "{src}");
    }
}

#[test]
fn native_v24_programs_match_the_interpreter() {
    if !native_toolchain_ready() {
        return;
    }
    for (src, expected) in crate::v24_tests::NATIVE_PROGRAMS {
        let (ok, lines, stderr) = native_output(src);
        assert!(ok && !stderr.contains("Sanitizer"), "{stderr}\n{src}");
        assert_eq!(lines, *expected, "{src}");
    }
}

#[test]
fn native_benchmark_tasks_match_expected_output() {
    if !native_toolchain_ready() {
        return;
    }
    let tasks = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../bench/tokens/tasks");
    let mut checked = 0;
    let mut entries: Vec<_> = std::fs::read_dir(&tasks).unwrap().flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let src = std::fs::read_to_string(entry.path().join("main.ahs")).unwrap();
        let expected = std::fs::read_to_string(entry.path().join("expected.txt")).unwrap();
        let c = emit_general_c99(&src, "task.ahs").unwrap();
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = scratch_dir();
        let (c_path, bin) = (
            dir.join(format!("b{n}.c")),
            dir.join(format!("b{n}{}", std::env::consts::EXE_SUFFIX)),
        );
        std::fs::write(&c_path, &c).unwrap();
        let out = platform_args(Command::new("clang").args(["-std=c99", "-O1", "-w"]))
            .arg(&c_path)
            .arg("-o")
            .arg(&bin)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let (ok, lines, stderr) = run_binary(&bin, false);
        let _ = std::fs::remove_file(&c_path);
        let _ = std::fs::remove_file(&bin);
        assert!(ok, "{:?}: {stderr}", entry.path());
        let want: Vec<&str> = expected.lines().collect();
        assert_eq!(lines, want, "{:?}", entry.path());
        checked += 1;
    }
    assert!(checked >= 28, "only {checked} tasks compiled");
    eprintln!("native benchmark tasks: {checked} compiled (-O1) and matched expected.txt");
}

#[test]
fn dynamic_output_embeds_the_case_tables_on_every_platform() {
    let c = emit_general_c99("print(\"a\".upper())\n", "t.ahs").unwrap();
    assert!(c.contains("static const uint32_t ahs_upper_tab[][4]"));
    assert!(c.contains("static const uint32_t ahs_ignorable_tab[][2]"));
    assert!(!c.contains("AHSARE_CASE_TABLES"));
}

/// What `ahsare run` relies on when it lets a built program answer (docs/DESIGN_V14.md): the
/// entry function is the one the interpreter picks (`ana`, then `main`, then the first
/// function when it takes no argument and nothing was printed), its result is printed as
/// `Return value: ...` when the command asks for it, and a declared name read through a
/// function before its line is the interpreter's `unknown symbol`.
const RUN_PROGRAMS: &[&str] = &[
    "fn main() -> Int:\n    print(\"hi\")\n    return 41 + 1\n",
    "fn main() -> Bool:\n    return 3 > 2\n",
    "fn main():\n    return 2.5 * 2\n",
    "fn main():\n    return \"plain text\"\n",
    "model P:\n    x: Int\n    name: Str\nfn main():\n    return [1, \"a\", 2.5, true, {\"k\": P(x: 1, name: \"n\")}]\n",
    "fn f():\n    return ()\nfn main():\n    return f()\n",
    "fn main():\n    print(1)\n",
    "fn ana() -> Int:\n    print(\"ana\")\n    return 3\nfn main() -> Int:\n    print(\"main\")\n    return 4\n",
    "fn first() -> Int:\n    print(7)\n    return 3\n",
    "fn first() -> Bool:\n    return 3 > 2\nx = 1\n",
    "fn first():\n    return [1, 2]\nfn second():\n    return 1\n",
    "fn first() -> Int:\n    return 3\nprint(\"printed, so no entry call\")\n",
    "fn takes(n):\n    return n\nfn second() -> Int:\n    return 5\nx = takes(second())\n",
    "x = 5\nprint(x)\nx * 2\n",
    "fn main() -> Int:\n    xs = [1]\n    return xs[3]\n",
    "fn peek():\n    return later\nvar first = peek()\nvar later = 5\nprint(first)\n",
    "fn peek():\n    return later\nvar first = peek()\nvar later = 5.5\nprint(first)\n",
    "fn peek():\n    return later\nfn safe():\n    try:\n        return peek()\n    except e:\n        print(\"caught:\", e)\n        return -1\nvar first = safe()\nvar later = \"text\"\nvar third = peek()\nprint(first, later, third)\n",
    "fn show():\n    return 3\nvar a = show()\nvar b = a + 1\nfn main():\n    return a + b\n",
    // A sort that fails leaves the list as it was, in a function and at the top level.
    "fn s(v):\n    r = v.sort()\n    return [r, v]\nxs = [1.5, true]\nfor i in 0..2:\n    try:\n        print(s(xs))\n    except e:\n        print(\"caught:\", e)\n    print(xs)\ntry:\n    xs.sort()\nexcept e:\n    print(\"caught:\", e)\nprint(xs)\n",
    // A power whose intermediate product is not a number ends, with the same answer.
    "for e in [1e308, 0.0 - 1e308, 1e300]:\n    for b in [1, 1.0, 2, 0.5]:\n        try:\n            print(b, e, pow(b, e), b ** e)\n        except err:\n            print(b, e, \"caught:\", err)\n",
    // A Float that fits no Int is named in the error, as `print` writes it.
    "big = 1e308\nfor v in [big, 0.0 - big, big * 10, 9300000000000000000.0, 9223372036854775807.0, 0.0 - 9223372036854775809.0, 1.5]:\n    try:\n        print(int(v))\n    except e:\n        print(\"caught:\", e)\nprint(int(big))\n",
    // The limits on `join` and `.replace()` are the interpreter's, in its words.
    "s = \"a\".repeat(6000000)\ntry:\n    print(len(s.replace(\"a\", \"bb\")))\nexcept e:\n    print(\"caught:\", e)\nxs = [s, s]\ntry:\n    print(len(xs.join(\",\")))\nexcept e:\n    print(\"caught:\", e)\nprint(len([s, \"b\"].join(\"\")))\nprint(len(xs.join(\"\")))\n",
];

#[test]
fn built_programs_answer_as_ahsare_run_does() {
    if !native_toolchain_ready() {
        return;
    }
    for src in RUN_PROGRAMS {
        let c = emit_general_c99(src, "diff.ahs").unwrap_or_else(|e| panic!("{e:?}\n{src}"));
        let (ok, lines, stderr) = native_output_with(src, &c, true);
        assert!(
            !stderr.contains("Sanitizer") && !stderr.contains("runtime error"),
            "sanitizer report:\n{stderr}\n{src}"
        );
        let run = crate::run_source(src);
        let mut expected = run.stdout.clone();
        if run.error.is_none() && run.return_value != Value::Unit {
            expected.push(format!("Return value: {}", run.return_value));
        }
        assert_eq!(lines, expected, "\n{src}");
        match run.error {
            None => assert!(ok, "native run failed: {stderr}\n{src}"),
            Some(e) => {
                assert!(!ok, "only the interpreter failed: {e:?}\n{src}");
                let text = e.format_diagnostic("diff.ahs", src);
                assert_eq!(stderr.lines().next(), text.lines().next(), "\n{src}");
            }
        }
        // Run by its own name, a built program prints what it always printed.
        let (_, quiet, _) = native_output_with(src, &c, false);
        assert_eq!(quiet, run.stdout, "\n{src}");
    }
}

/// The interpreter has no limit on the length of a text; a built program has one. No handler
/// takes that error, so a built program never goes on where the interpreter would have gone
/// another way: it ends, and `ahsare run` gives the program to the interpreter.
#[test]
fn the_text_length_limit_of_a_built_program_is_taken_by_no_handler() {
    if !native_toolchain_ready() {
        return;
    }
    let src = "s = \"ab\"\ntry:\n    for i in 0..40:\n        s = s + s\nexcept e:\n    print(\"caught\", e)\nprint(\"went on\")\n";
    let (ok, lines, stderr) = native_output(src);
    assert!(!ok, "{lines:?}");
    assert!(lines.is_empty(), "{lines:?}");
    assert!(stderr.starts_with("error: String too long ("), "{stderr}");
}

#[test]
fn only_main_is_an_entry_of_the_typed_backend() {
    let dynamic = |src: &str| {
        emit_general_c99(src, "t.ahs")
            .unwrap()
            .contains("dynamic runtime")
    };
    assert!(!dynamic("fn main() -> Int:\n    return 4\n"));
    assert!(!dynamic("fn sq(n):\n    return n * n\nprint(sq(3))\n"));
    assert!(dynamic(
        "fn ana() -> Int:\n    return 3\nfn main() -> Int:\n    return 4\n"
    ));
    assert!(dynamic("fn first() -> Int:\n    print(7)\n    return 3\n"));
}

#[test]
fn integer_programs_keep_the_typed_backend() {
    let c = emit_general_c99(
        "fn sq(n):\n    return n * n\nfn main():\n    print(sq(7))\n    return 0\n",
        "t.ahs",
    )
    .unwrap();
    assert!(!c.contains("dynamic runtime"), "{c}");
    let c = emit_general_c99("print(1.5 * 2)\n", "t.ahs").unwrap();
    assert!(c.contains("dynamic runtime"));
}

#[test]
fn unsupported_features_are_reported() {
    for (src, line, what) in [
        (
            "let s = secret(\"pw\")\nlet t = \"x\"\nprint(t)\n",
            1,
            "`secret` values",
        ),
        (
            "fn main():\n    print(\"a\")\n    return [table_count(\"t\")]\n",
            3,
            "`table_count`",
        ),
        (
            "model M:\n    x: Int = 1\nlet a = [M()]\nview Main:\n    Text(\"hi\")\n",
            4,
            "`view` or `route`",
        ),
    ] {
        match emit_general_c99(src, "t.ahs") {
            Err(crate::LangError::RuntimeError(msg)) => {
                assert!(msg.starts_with(&format!("line {line}:")), "{msg}");
                assert!(msg.contains(what) && msg.contains("ahsare run"), "{msg}");
            }
            other => panic!("expected an unsupported-feature error, got {other:?}\n{src}"),
        }
    }
}

/// Native output and first `error:` line for `src` (either backend `emit_general_c99` picks).
fn native_result(src: &str) -> (Vec<String>, String) {
    let (_, lines, stderr) = native_output(src);
    assert!(!stderr.contains("Sanitizer"), "{stderr}\n{src}");
    (lines, stderr.lines().next().unwrap_or("").to_string())
}

/// The shared execution profile (`limits.rs`): both C backends stop at the same boundaries
/// as the interpreter, with the same messages.
#[test]
fn resource_limits_match_the_interpreter_at_the_boundaries() {
    if !native_toolchain_ready() {
        return;
    }
    let depth = "error: Maximum call depth (64) exceeded calling `f`";
    let looped = "error: Loop iteration limit (1000000) exceeded";
    let rec = "fn f(n):\n    if n == 0:\n        return 0\n    return f(n - 1)\n";
    // The typed backend takes the integer programs, the dynamic runtime the ones with text.
    for tag in ["", "t = \"x\"\n"] {
        for (n, err) in [(62, ""), (63, depth), (64, depth)] {
            for src in [
                format!("{tag}{rec}print(f({n}))\n"),
                format!("{tag}{rec}fn main():\n    print(f({n}))\n"),
            ] {
                let (lines, first) = native_result(&src);
                assert_eq!(first, err, "{src}");
                assert_eq!(lines.is_empty(), !err.is_empty(), "{src}");
                assert_same(&src);
            }
        }
        for (n, err) in [(999_999, ""), (1_000_000, ""), (1_000_001, looped)] {
            for src in [
                format!("{tag}var i = 0\nwhile i < {n}:\n    i += 1\nprint(i)\n"),
                format!("{tag}var c = 0\nfor k in 0..{n}:\n    c += 1\nprint(c)\n"),
            ] {
                let (lines, first) = native_result(&src);
                assert_eq!(first, err, "{src}");
                if err.is_empty() {
                    assert_eq!(lines, vec![n.to_string()], "{src}");
                }
                assert_same(&src);
            }
        }
    }
    for (src, err) in [
        (
            "xs = 0..10000001\nprint(len(xs))\n",
            "error: Range size exceeds limit (10000000)",
        ),
        ("xs = [1] * 1000001\nys = [x for x in xs]\n", looped),
        ("xs = [1] * 1000001\nfor x in xs:\n    t = x\n", looped),
    ] {
        assert_eq!(native_result(src).1, err, "{src}");
        assert_same(src);
    }
}

#[test]
fn the_c_backends_compile_with_the_shared_limits() {
    let defines = crate::limits::c_defines();
    for src in ["print(1)\n", "print(\"a\")\n"] {
        let c = emit_general_c99(src, "t.ahs").unwrap();
        assert!(c.contains(&defines), "{c}");
    }
    let runtime = include_str!("aot_runtime.c");
    assert!(runtime.contains(&format!(
        "#define AHS_MAX_CALL_DEPTH {}",
        crate::limits::NATIVE_PROFILE.0
    )));
    assert!(runtime.contains(&format!(
        "#define AHS_MAX_LOOP_ITERATIONS {}",
        crate::limits::NATIVE_PROFILE.1
    )));
}

/// Audit 7, P0-01/P0-02: numbers keep their type and value through JSON in every engine.
/// The float spellings come from bit patterns (edge values, every power of two, random bits);
/// the interpreter's spelling is checked against Rust's own parser in `json_numbers.rs`, so
/// two engines agreeing on a wrong spelling would still fail there.
#[test]
fn json_numbers_cross_both_engines_unchanged() {
    if !native_toolchain_ready() {
        return;
    }
    let mut floats: Vec<f64> = vec![
        0.0,
        -0.0,
        1e-8,
        1e15,
        1e16,
        1e17,
        1e18,
        9.223372036854776e18,
        -9.223372036854776e18,
        1.8446744073709552e19,
        5e-324,
        2.225073858507201e-308,
        2.2250738585072014e-308,
        f64::MAX,
        0.1,
        0.30000000000000004,
        1e21,
        1e23,
        123456789012345680.0,
    ];
    floats.extend((0..2046u64).step_by(7).map(|e| f64::from_bits(e << 52)));
    let mut state = 0x2545_f491_4f6c_dd1d_u64;
    while floats.len() < 900 {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        let x = f64::from_bits(state);
        if x.is_finite() {
            floats.push(x);
        }
    }
    let list: Vec<String> = floats.iter().map(|x| format!("{x:?}")).collect();
    let src = format!(
        "xs = json_decode('[{}]')\nfor xs:\n    t = json_encode(it)\n    back = json_decode(t)\n    \"{{t}} {{type(back)}} {{back == it}} {{json_encode(back) == t}}\"\n",
        list.join(",")
    );
    assert_same(&src);
    let lines = interpreter_output(&src).unwrap();
    assert_eq!(lines.len(), floats.len());
    for (line, x) in lines.iter().zip(&floats) {
        let text = line.split(' ').next().unwrap();
        assert_eq!(
            text.parse::<f64>().unwrap().to_bits(),
            x.to_bits(),
            "{line}"
        );
        assert!(line.ends_with(" Float true true"), "{line}");
    }
    // The audit's program: 1e16 written and read back must still divide as a Float.
    assert_same(
        "x = json_decode(\"1e16\")\ny = json_decode(json_encode(x))\nprint(type(x), type(y), json_encode(x))\nprint(x / 6000000000000000)\nprint(y / 6000000000000000)\n",
    );
    // Exact reading refuses the same documents with the same messages in both engines.
    assert_same(
        "for s in ['[1, 2.5, -0, 9223372036854775807, -9223372036854775808, 1e16]', '9223372036854775808', '[-9223372036854775809]', '[0.0e9, 1e-400]', '{\"a\": 1, \"a\": 2}', '{\"a\": 1, \"\\u0061\": 2}', '{\"a\": {\"b\": 1}, \"b\": {\"b\": 2}}']:\n    try:\n        print(json_decode_exact(s))\n    except e:\n        print(\"refused: \" + e)\nprint(json_decode_exact(\"[1e-400]\") else \"fallback\")\nprint(json_decode(\"[1e-400, 9223372036854775808]\"))\n",
    );
}

/// Documents that are valid, invalid in one place, or damaged at random positions, as a
/// list of single-quoted Ahsare strings (no backslash or quote, so no escaping is needed).
pub(crate) fn json_documents() -> Vec<String> {
    let mut docs: Vec<String> = [
        "01",
        "1e",
        "1+2",
        "1.",
        "-",
        ".5",
        "[1,]",
        "{\"a\"}",
        "{\"a\":}",
        "[",
        "]",
        "nul",
        "tru",
        "1e400",
        "-1e400",
        "1 2",
        "{\"a\":1,}",
        "{,}",
        "[1 2]",
        "\"abc",
        "{\"a\":1}x",
        "  ",
        "",
        "-0",
        "[-0, 0.0, 1E+2, 2e-3]",
        "{\"b\":[{\"c\":null}],\"a\":true}",
        "9223372036854775807",
        "-9223372036854775808",
        "9223372036854775808",
        "1e-400",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    docs.push(format!("{}1{}", "[".repeat(127), "]".repeat(127)));
    docs.push(format!("{}1{}", "[".repeat(129), "]".repeat(129)));
    let base = "{\"items\": [1, 2.5, -3e2, true, false, null, \"x y\"], \"n\": {\"k\": [0]}}";
    let alphabet = b"[]{}:,\"0123456789-+.eE tfnalsru";
    let mut state = 0x0123_4567_89ab_cdef_u64;
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    for _ in 0..300 {
        let mut b = base.as_bytes().to_vec();
        for _ in 0..1 + next() % 2 {
            let at = (next() % b.len() as u64) as usize;
            match next() % 3 {
                0 => b[at] = alphabet[(next() % alphabet.len() as u64) as usize],
                1 => {
                    b.remove(at);
                }
                _ => b.insert(at, alphabet[(next() % alphabet.len() as u64) as usize]),
            }
        }
        docs.push(String::from_utf8(b).unwrap());
    }
    docs
}

/// Every engine accepts the same JSON, builds the same value and fails with the same message
/// at the same byte (`JSON decoding failed at byte N`).
#[test]
fn invalid_json_fails_the_same_way_in_both_engines() {
    if !native_toolchain_ready() {
        return;
    }
    let list: Vec<String> = json_documents().iter().map(|d| format!("'{d}'")).collect();
    let src = format!(
        "for d in [{}]:\n    try:\n        print(json_encode(json_decode(d)))\n    except e:\n        print(\"E \" + e)\n",
        list.join(", ")
    );
    assert_same(&src);
    let lines = interpreter_output(&src).unwrap();
    assert!(
        lines
            .iter()
            .filter(|l| l.starts_with("E JSON decoding failed at byte"))
            .count()
            > 100
    );
}
