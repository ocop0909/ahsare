//! Tests for docs/DESIGN_V34.md: decorators above functions (`@cache`, `@lru_cache`,
//! `@wraps`, decorators of the program) and Python's `re`, each against what `python3`
//! prints for the same program.

use super::*;

fn out(src: &str) -> Vec<String> {
    match AhsareInterpreter::from_source_keeping_output(src) {
        Ok(interp) => interp.logs().to_vec(),
        Err((e, logs)) => panic!("program failed: {e}\nafter output {logs:?}\n{src}"),
    }
}

fn python(src: &str) -> String {
    format!("{src}{}\n", crate::lexer::PYTHON_RULES_LINE)
}

fn err(src: &str) -> String {
    match AhsareInterpreter::from_source(&python(src)) {
        Ok(interp) => panic!("expected an error, got output {:?}\n{src}", interp.logs()),
        Err(e) => e.to_string(),
    }
}

fn same_as_python(src: &str, want: &str) {
    let want: Vec<String> = want.lines().map(str::to_string).collect();
    assert_eq!(out(&python(src)), want, "{src}");
}

#[test]
fn decorators_print_what_python_prints() {
    same_as_python(
        r#"from functools import cache, lru_cache
import functools

@cache
def fib(n):
    return n if n < 2 else fib(n - 1) + fib(n - 2)
print(fib(50))

@lru_cache(maxsize=None)
def paths(r, c):
    if r == 0 or c == 0:
        return 1
    return paths(r - 1, c) + paths(r, c - 1)
print(paths(16, 16))

@functools.lru_cache(None)
def ways(n, coins):
    return 1

def logged(func):
    @functools.wraps(func)
    def wrapper(*args, **kwargs):
        print("call", list(args))
        return func(*args, **kwargs)
    return wrapper

@logged
def add(a, b=10):
    return a + b
print(add(1, 2))
print(add(5))

def repeat(times):
    def deco(func):
        def run(*args):
            out = []
            for _ in range(times):
                out.append(func(*args))
            return out
        return run
    return deco

@repeat(3)
def hello(name):
    return "hi " + name
print(hello("ann"))

def twice(f):
    def g(x):
        return f(f(x))
    return g

@twice
@twice
def inc(x):
    return x + 1
print(inc(0))

def use():
    return add(100) + inc(1)
print(use())
"#,
        r#"12586269025
601080390
call [1, 2]
3
call [5]
15
['hi ann', 'hi ann', 'hi ann']
4
call [100]
115
"#,
    );
}

#[test]
fn re_prints_what_python_prints() {
    same_as_python(
        r#"import re
text = "Order 12 shipped 2024-03-05, order 7 pending; total $1,250.50"
print(re.findall(r"\d+", text))
print([list(t) for t in re.findall(r"(\d{4})-(\d\d)-(\d\d)", text)])
m = re.search(r"order (\d+) (\w+)", text, re.I)
print(m.group(0), m.group(1), m.group(2), list(m.groups()), list(m.span()), m.start(1), m.end())
if re.match(r"Order", text):
    print("starts with Order")
print(re.match(r"order", text))
print(re.sub(r"\s+", " ", "a   b \t c"))
print(re.sub(r"(\w+)@(\w+)", r"\2 at \1", "joe@site ann@web"))
print(re.sub(r"\d", lambda m: str(int(m.group()) * 2), "a1b2c3"))
print(re.split(r"[,;]\s*", "a, b;c,  d"))
print(re.split(r"(-)", "1-2-3"))
pat = re.compile(r"(?P<key>\w+)=(?P<val>[^&]*)")
for mm in pat.finditer("a=1&bb=22&c="):
    print(mm.group("key"), mm.group("val"), mm.groupdict())
print([list(t) for t in pat.findall("x=9&y=8")])
words = re.compile(r"\b[A-Z][a-z]+\b")
print(words.findall("Alice met Bob in Paris"))
print(re.fullmatch(r"\d{3}-\d{4}", "555-1234") is not None, re.fullmatch(r"\d{3}", "1234"))
print(re.escape("a.b*c"))
print(re.sub(r"x*", "-", "abxd"))
print(list(re.subn(r"a", "A", "banana")))
def cap(m):
    return m.group(1).upper()
print(re.sub(r"_(\w)", cap, "snake_case_name"))
print(len(re.findall(r"^\w+", "one\ntwo\nthree", re.M)))
lines = "k1: v1\nk2: v2"
print(dict(re.findall(r"(\w+): (\w+)", lines)))
print(re.findall(r"(?<=@)\w+", "a@x b@yy"))
email = re.compile(r"^[\w.+-]+@[\w-]+\.[\w.]+$")
print(bool(email.match("a.b@c.org")), bool(email.match("bad@")))
"#,
        r#"['12', '2024', '03', '05', '7', '1', '250', '50']
[['2024', '03', '05']]
Order 12 shipped 12 shipped ['12', 'shipped'] [0, 16] 6 16
starts with Order
None
a b c
site at joe web at ann
a2b4c6
['a', 'b', 'c', 'd']
['1', '-', '2', '-', '3']
a 1 {'key': 'a', 'val': '1'}
bb 22 {'key': 'bb', 'val': '22'}
c  {'key': 'c', 'val': ''}
[['x', '9'], ['y', '8']]
['Alice', 'Bob', 'Paris']
True None
a\.b\*c
-a-b--d-
['bAnAnA', 3]
snakeCaseName
3
{'k1': 'v1', 'k2': 'v2'}
['x', 'yy']
True False
"#,
    );
}

/// `@cache` keeps a result once: a call tree that doubles at each level stays one call
/// per argument.
#[test]
fn a_cached_function_runs_once_per_argument() {
    assert_eq!(
        out(&python("from functools import cache\ncalls = [0]\n@cache\ndef f(n):\n    calls[0] += 1\n    return 1 if n < 2 else f(n - 1) + f(n - 2)\nprint(f(60), calls[0])\n")),
        ["2504730781961 61"]
    );
}

#[test]
fn what_is_not_there_says_so() {
    let e = err("class A:\n    @staticmethod\n    def f():\n        return 1\n");
    assert!(e.contains("A decorator inside a class"), "{e}");
    let e = err("import re\nprint(re.findall(\"(a\", \"a\"))\n");
    assert!(e.contains("missing ), unterminated subpattern"), "{e}");
    let e = err("import re\nprint(re.sub(\"a\", \"b\", \"aa\", nope=1))\n");
    assert!(e.contains("takes no argument named `nope`"), "{e}");
}
