//! Tests for docs/DESIGN_V115.md: a loop that changes its element changes the list, a block
//! after `=` may hold statements, `split` with a limit, and the page of short forms.

use crate::aot_dyn_tests::{assert_same_run, native_toolchain_ready};

fn lines(src: &str) -> Vec<String> {
    let run = crate::run_source(src);
    assert!(run.error.is_none(), "{:?}\n{src}", run.error);
    run.stdout
}

const LOOPS: &str = "model B(t, l):
    bump(n):
        l += n

fn mark(b):
    b.l = 100

fn seen(b):
    return b.l

fn all_up(list):
    for b in list: b.l += 1

bs = [B(\"x\", 1), B(\"y\", 2), B(\"z\", 3)]
for bs: it.l += 10
print(bs.l)
for b in bs:
    if b.t == \"y\": continue
    b.bump(5)
print(bs.l)
for bs where it.t == \"y\": it.l = 7
print(bs.l)
for b in bs:
    if b.t == \"z\": mark(b)
print(bs.l, [seen(b) for b in bs])
all_up(bs)
print(bs.l)
grid = [[1, 2], [3, 4]]
for row in grid: row.push(0)
print(grid)
xs = [1, 2]
for x in xs: x = 9
print(xs)
for b in bs by -it.l: b.l = 0
print(bs.l)
";

const LOOPS_OUT: &[&str] = &[
    "[11, 12, 13]",
    "[16, 12, 18]",
    "[16, 7, 18]",
    "[16, 7, 100] [16, 7, 100]",
    "[17, 8, 101]",
    "[[1, 2, 0], [3, 4, 0]]",
    "[1, 2]",
    "[17, 8, 101]",
];

#[test]
fn a_loop_that_changes_its_element_changes_the_list() {
    assert_eq!(lines(LOOPS), LOOPS_OUT);
}

const BLOCKS: &str = "roman(n) =
    out = \"\"
    for v, s in zip([10, 9, 5, 4, 1], [\"X\", \"IX\", \"V\", \"IV\", \"I\"]):
        while n >= v:
            out += s
            n -= v
    out

size(n) =
    m = n * 2
    \"big\" if m > 10
    \"small\"

grade(s) =
    \"A\" if s >= 90
    \"F\"

early(n) =
    if n < 0: return 0
    n + 1

print(roman(14), roman(9), size(6), size(5), grade(95), grade(3), early(-4), early(4))
";

#[test]
fn a_block_after_the_equals_sign_may_hold_statements() {
    assert_eq!(lines(BLOCKS), ["XIV IX big small A F 0 5"]);
}

const DOES: &str = "model Shop(items, n):
    add(x) =
        items.push(x)
        n += 1
    drop() =
        items.pop()
        n -= 1
    last() =
        k = len(items) - 1
        items[k]
s = Shop([], 0)
s.add(4)
s.add(5)
s.drop()
print(s.items, s.n, s.last())
pts = {}
add(t, f, a) =
    pts[t] = (pts[t] else 0) + (3 if f > a else 0)
add(\"x\", 2, 1)
add(\"x\", 3, 1)
print(pts)
";

#[test]
fn a_block_after_the_equals_sign_may_be_there_for_what_it_does() {
    assert_eq!(lines(DOES), ["[4] 1 4", "{\"x\": 6}"]);
}

const PLAIN: &str = "model E(name, hours)
rows = [(\"Ada\", 45), (\"Bo\", 38), (\"Cy\", 50)]
staff = [E(*r) for r in rows]
print(\", \".join(e.name for e in staff where e.hours > 40), [e.name for e in staff by -e.hours])
for e in staff where e.hours > 40: e.hours = 40
print(staff.hours, [x for x in [1, 5, 3] where it > 2])
for i, (a, b) in enumerate(rows): print(i, a, b)
print([a + str(i) for i, (a, b) in enumerate(rows)])
print(\" a b \".strip, \"Ab\".isalpha, \"7\".isdigit, \"é\".isascii(), \"e\".isascii)
print(dict(zip([\"a\"], [1])))
";

#[test]
fn spellings_a_model_writes_first_run() {
    assert_eq!(
        lines(PLAIN),
        [
            "Ada, Cy [\"Cy\", \"Ada\", \"Bo\"]",
            "[40, 38, 40] [5, 3]",
            "0 Ada 45",
            "1 Bo 38",
            "2 Cy 50",
            "[\"Ada0\", \"Bo1\", \"Cy2\"]",
            "a b true true false true",
            "{\"a\": 1}",
        ]
    );
}

#[test]
fn raw_texts_and_divisions_in_brackets_are_read_as_such() {
    let src = r#"import re
print(re.findall(r"\d+", "a1b22"), re.sub(r"a{2}", "x", "aab"), r"\w".len)
xs = [1, 4, 6]
n = 3
print((xs[(n - 1) // 2] + xs[n // 2]) / 2.0)
ys = [
    1, // one
    2 // two
]
print(ys) // done
"#;
    assert_eq!(lines(src), ["[\"1\", \"22\"] xb 2", "4", "[1, 2]"]);
}

#[test]
fn a_method_that_gives_a_value_does_not_lose_a_change() {
    let run = crate::run_source(
        "model S(items, n):\n    take() =\n        n -= 1\n        items.pop()\ns = S([1], 1)\nprint(s.take())\n",
    );
    let e = format!("{:?}", run.error);
    assert!(e.contains("sets `n` and gives a value"), "{e}");
}

#[test]
fn a_case_list_without_a_default_says_so() {
    let run = crate::run_source("f(n) =\n    \"a\" if n > 1\nf(1)\n");
    let said = format!("{:?}", run.error);
    assert!(said.contains("default line"), "{said}");
}

const TEXTS: &str =
    "print(\"10:01 ERROR db timeout\".split(\" \", 2), \"aXbXc\".replace(\"X\", \"-\", 1))
print([l.split(\",\", 1) for l in \"a,b,c\\nd,e\".lines])
";

#[test]
fn split_and_replace_take_a_limit() {
    assert_eq!(
        lines(TEXTS),
        [
            "[\"10:01\", \"ERROR\", \"db timeout\"] a-bXc",
            "[[\"a\", \"b,c\"], [\"d\", \"e\"]]",
        ]
    );
}

#[test]
fn secret_is_a_name_unless_it_is_called() {
    let src = "secret = \"ab\"\nsecret += \"c\"\nprint(secret, [secret.len, 1])\nk = secret(3)\n";
    assert_eq!(lines(src), ["abc [3, 1]"]);
}

#[test]
fn built_programs_do_the_same() {
    if native_toolchain_ready() {
        for src in [LOOPS, BLOCKS, TEXTS, DOES, PLAIN] {
            assert_same_run(src);
        }
    }
}

#[test]
fn the_page_of_short_forms_runs() {
    let page = crate::SHORT_REFERENCE;
    let code = page
        .split("```ahsare\n")
        .nth(1)
        .and_then(|rest| rest.split("```").next())
        .expect("a block of Ahsare");
    assert_eq!(
        lines(code),
        [
            "2 and 3.14",
            "pen: 6",
            "cup: 9",
            "bag: 0",
            "40",
            "215",
            "cup, bag",
            "bag",
            "1",
            "2",
            "3",
            "a 1",
            "b 2",
            "7",
            "30",
            "{\"n\":1}",
            "a=1",
            "b=5",
            "35",
        ]
    );
    // The page is short, or it saves nothing.
    assert!(page.len() < 2800, "{} bytes", page.len());
}
