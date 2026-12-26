//! Tests for docs/DESIGN_V38.md: comprehensions and `for` loops whose calls change nothing
//! run on every core, with the output, its order and the error report of one core.
//!
//! Every test runs with threads forced on (`PAR_FORCE`), so even small lists go to threads,
//! and compares against what the same program prints with the rewrite left out.

use super::*;
use std::sync::atomic::Ordering;

fn python(src: &str) -> String {
    format!("{src}{}\n", crate::lexer::PYTHON_RULES_LINE)
}

/// Output (or error report) and what was taken: (comprehensions, loops).
fn run(src: &str) -> (Result<Vec<String>, String>, (usize, usize)) {
    crate::interpreter::PAR_FORCE.store(true, Ordering::Relaxed);
    let r = match AhsareInterpreter::from_source_keeping_output(src) {
        Ok(interp) => Ok(interp.logs().to_vec()),
        Err((e, logs)) => Err(format!("{logs:?}\n{e}")),
    };
    let taken = crate::par::TAKEN.with(std::cell::Cell::get);
    (r, taken)
}

/// The same program run one element at a time: every call of the item functions inlined
/// back by hand is not possible, so the program is run with the parallel calls hidden
/// behind a name the analysis refuses (`print` inside a never-taken branch).
fn single(src: &str) -> Result<Vec<String>, String> {
    let marked = src.replace("#PURE", "if len([]) > 1:\n        print(\"never\")");
    match AhsareInterpreter::from_source_keeping_output(&marked) {
        Ok(interp) => Ok(interp.logs().to_vec()),
        Err((e, logs)) => Err(format!("{logs:?}\n{e}")),
    }
}

fn same_both_ways(src: &str, taken: (usize, usize)) {
    let src = python(src);
    let (got, t) = run(&src);
    assert_eq!(t, taken, "taken (comprehensions, loops)\n{src}");
    let want = single(&src);
    assert_eq!(got, want, "{src}");
}

#[test]
fn comprehension_of_pure_calls_runs_on_threads() {
    same_both_ways(
        r#"def is_prime(n):
    #PURE
    if n < 2:
        return False
    i = 2
    while i * i <= n:
        if n % i == 0:
            return False
        i += 1
    return True
ps = [n for n in range(2, 20000) if is_prime(n)]
print(len(ps), ps[:5], ps[-1], sum(ps))
sq = [is_prime(n) for n in range(50)]
print(sq.count(True))
"#,
        (2, 0),
    );
}

#[test]
fn loop_calls_are_worked_out_ahead() {
    same_both_ways(
        r#"def cost(n):
    #PURE
    s = 0
    for k in range(n % 50):
        s += k * n
    return s
total = 0
seen = []
for n in range(20000):
    total += cost(n)
    if n % 7 == 3:
        continue
    if n % 4000 == 0:
        seen.append(n)
print(total, seen)
skipped = 0
for n in range(3000):
    if n % 3 == 0:
        continue
    skipped += cost(n)
print(skipped)
"#,
        (0, 1),
    );
}

#[test]
fn first_error_is_the_one_of_one_core() {
    let src = python(
        r#"def f(x):
    #PURE
    if x == 7000:
        return 10 // (x - x)
    return x * 2
s = 0
for v in range(10000):
    s += f(v)
print(s)
"#,
    );
    let (got, t) = run(&src);
    assert_eq!(t, (0, 1));
    let want = single(&src);
    assert!(got.is_err(), "{got:?}");
    assert_eq!(got, want);
    let src2 = python(
        r#"def f(x):
    #PURE
    return 10 // (x - 7000)
r = [f(x) for x in range(10000)]
print(len(r))
"#,
    );
    let (got, _) = run(&src2);
    assert!(
        got.as_ref()
            .is_err_and(|e| e.contains("integer division or modulo by zero")),
        "{got:?}"
    );
    assert_eq!(got, single(&src2));
}

#[test]
fn errors_caught_inside_the_loop_keep_going() {
    same_both_ways(
        r#"def f(x):
    #PURE
    return 100 // (x % 5)
total = 0
fails = 0
for x in range(3000):
    try:
        total += f(x)
    except ZeroDivisionError:
        fails += 1
print(total, fails)
"#,
        (0, 1),
    );
}

#[test]
fn loops_that_change_what_the_call_reads_are_left_alone() {
    // The body changes the list the function reads through another name.
    same_both_ways(
        r#"glob = [1, 2, 3]
al = glob
def peek(x):
    #PURE
    return x + glob[0] + len(glob)
acc = []
for x in range(300):
    v = peek(x)
    al[0] = x
    acc.append(v)
print(sum(acc))
"#,
        (0, 0),
    );
    // The body changes the rows whose elements the call reads.
    same_both_ways(
        r#"rows = [[1], [2], [3], [4], [5], [6]]
def first(xs):
    #PURE
    return xs[0] * 2
acc = []
for x in range(200):
    v = first(rows[x % 6])
    rows[(x + 1) % 6][0] += 1
    acc.append(v)
print(sum(acc))
"#,
        (0, 0),
    );
    // A name the call reads is set again by the body.
    same_both_ways(
        r#"def g(x, k):
    #PURE
    return x * k
k = 1
out = []
for x in range(500):
    out.append(g(x, k))
    k += 1
print(sum(out))
"#,
        (0, 0),
    );
}

#[test]
fn loops_that_leave_early_or_print_in_the_call_are_left_alone() {
    same_both_ways(
        r#"def f(x):
    #PURE
    return x * x
t = 0
for x in range(100000):
    t += f(x)
    if t > 5000:
        break
print(t)
def noisy(x):
    print("n", x)
    return x
for x in range(3):
    t += noisy(x)
print(t)
"#,
        (0, 0),
    );
}

#[test]
fn order_of_dicts_and_text_is_kept() {
    same_both_ways(
        r#"def words(i):
    #PURE
    d = {}
    for w in ("w" + str(i % 13) + " w" + str(i % 7) + " w1").split():
        d[w] = d.get(w, 0) + 1
    return d
total = {}
for i in range(400):
    for k, v in words(i).items():
        total[k] = total.get(k, 0) + v
print(list(total.items())[:6])
parts = [words(i) for i in range(30)]
print(parts[29])
"#,
        (1, 1),
    );
}

#[test]
fn nested_parallel_work_stays_on_its_thread() {
    same_both_ways(
        r#"def inner(i):
    #PURE
    return [j * i for j in range(40)]
def outer(i):
    #PURE
    return sum([sum(inner(j)) for j in range(i % 9)])
print(sum([outer(i) for i in range(300)]))
"#,
        (2, 0),
    );
}

#[test]
fn ahsare_programs_are_taken_too() {
    let src = r#"fn cost(n):
    let s = 0
    for k in 0..(n % 30):
        s += k * n
    return s

let total = 0
for n in 0..5000:
    total += cost(n)
print(total)
print([cost(n) for n in 0..100].sum())
"#;
    let (got, t) = run(src);
    assert_eq!(t, (1, 1), "{src}");
    let got = got.unwrap();
    let mut want_total = 0i64;
    for n in 0..5000i64 {
        for k in 0..(n % 30) {
            want_total += k * n;
        }
    }
    let mut want_sum = 0i64;
    for n in 0..100i64 {
        for k in 0..(n % 30) {
            want_sum += k * n;
        }
    }
    assert_eq!(got, vec![want_total.to_string(), want_sum.to_string()]);
}
