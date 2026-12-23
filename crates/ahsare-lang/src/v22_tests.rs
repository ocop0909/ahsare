//! Tests for docs/DESIGN_V22.md: files, the command line and standard input written the
//! way Python writes them, `try` .. `finally`, and the small pieces a model reaches for
//! (`setdefault`, a map's `pop`, sets, `ord`, `%` formats, `.format`, `heapq`, `deque`).

use super::*;

fn out(src: &str) -> Vec<String> {
    match AhsareInterpreter::from_source_keeping_output(src) {
        Ok(interp) => interp.logs().to_vec(),
        Err((e, logs)) => panic!("program failed: {e}\nafter output {logs:?}\n{src}"),
    }
}

fn err(src: &str) -> String {
    match AhsareInterpreter::from_source(src) {
        Ok(interp) => panic!("expected an error, got output {:?}\n{src}", interp.logs()),
        Err(e) => e.to_string(),
    }
}

/// A file of this test's own in the temporary folder, as a path a program can write.
fn temp(name: &str) -> String {
    let path = std::env::temp_dir().join(format!("ahsare-v22-{}-{name}", std::process::id()));
    let _ = std::fs::remove_file(&path);
    path.to_string_lossy().replace('\\', "/")
}

#[test]
fn files_are_opened_read_and_written_as_in_python() {
    let rows = temp("rows.csv");
    let data = temp("data.json");
    let src = format!(
        r#"import json, os
def save(path, rows):
    with open(path, "w", encoding="utf-8") as f:
        for name, n in rows:
            f.write(f"{{name}},{{n}}\n")
def load(path):
    with open(path) as f:
        return [line.strip().split(",") for line in f]
save("{rows}", [("a", 1), ("b", 2)])
print(load("{rows}"))
with open("{rows}", "a") as f:
    f.write("c,3\n")
    print("d,4", file=f)
f = open("{rows}")
first = f.readline()
rest = f.readlines()
f.close()
print(first.strip(), len(rest), open("{rows}").read().splitlines()[3])
with open("{data}", "w") as out:
    json.dump({{"k": [1, 2]}}, out)
with open("{data}") as src:
    print(json.load(src)["k"], os.path.exists("{data}"), os.path.exists("{data}.none"))
try:
    open("{data}.none").read()
except FileNotFoundError as e:
    print("missing")
"#
    );
    assert_eq!(
        out(&src),
        [
            "[[\"a\", \"1\"], [\"b\", \"2\"]]",
            "a,1 3 d,4",
            "[1, 2] true false",
            "missing"
        ]
    );
    assert_eq!(
        std::fs::read_to_string(&rows).unwrap(),
        "a,1\nb,2\nc,3\nd,4\n"
    );
    let _ = std::fs::remove_file(&rows);
    let _ = std::fs::remove_file(&data);
}

/// A function that opens a file the Python way needs no `uses FS`, and neither do its
/// callers; one that calls `file_read` itself still does.
#[test]
fn opening_a_file_lends_file_access_and_file_read_still_asks_for_it() {
    let path = temp("lend.txt");
    let src = format!(
        "def put(p):\n    with open(p, \"w\") as f:\n        f.write(\"x\")\ndef both(p):\n    put(p)\n    return open(p).read()\nfn outer(p):\n    return both(p)\nprint(outer(\"{path}\"))\n"
    );
    assert_eq!(out(&src), ["x"]);
    let e = err(&format!(
        "def put(p):\n    open(p, \"w\").write(\"x\")\nfn direct(p):\n    return file_read(p)\nput(\"{path}\")\nprint(direct(\"{path}\"))\n"
    ));
    assert!(e.contains("FS"), "{e}");
    let _ = std::fs::remove_file(&path);
}

/// A run without file access refuses the read and the write of an opened file like those
/// of `file_read` and `file_write`.
#[test]
fn a_run_without_file_access_opens_no_file() {
    let path = temp("sandbox.txt");
    std::fs::write(&path, "secret").unwrap();
    crate::set_file_access(false);
    let read = AhsareInterpreter::from_source(&format!("print(open(\"{path}\").read())\n"));
    let write = AhsareInterpreter::from_source(&format!(
        "with open(\"{path}\", \"a\") as f:\n    f.write(\"more\")\n"
    ));
    let exists =
        AhsareInterpreter::from_source(&format!("import os\nprint(os.path.exists(\"{path}\"))\n"));
    crate::set_file_access(true);
    for (what, result) in [("read", read), ("write", write), ("exists", exists)] {
        let e = result.err().map(|e| e.to_string()).unwrap_or_default();
        assert!(e.contains("no file access"), "{what}: {e}");
    }
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "secret");
    let _ = std::fs::remove_file(&path);
}

#[test]
fn a_line_is_written_in_pieces() {
    let run = crate::run_source(
        "import sys\nfor i in range(3):\n    print(i, end=\" \")\nprint()\nsys.stdout.write(\"a\")\nsys.stdout.write(\"b\\nc\\n\")\nprint(\"x\", \"y\", sep=\"-\", end=\"!\\n\")\nprint(\"open\", end=\"\")\nprint(\" closed\")\nsys.stdout.write(\"no end\")\n",
    );
    assert!(run.error.is_none(), "{:?}", run.error);
    assert_eq!(
        run.stdout,
        ["0 1 2 ", "ab", "c", "x-y!", "open closed", "no end"]
    );
    assert!(run.unfinished_line);
    let run = crate::run_source("print(\"a\", end=\"\\n\")\nprint(\"b\")\n");
    assert_eq!(run.stdout, ["a", "b"]);
    assert!(!run.unfinished_line);
}

#[test]
fn a_program_ends_itself_with_a_status() {
    let run = crate::run_source(
        "import sys\ndef main():\n    print(\"before\")\n    try:\n        sys.exit(3)\n    except:\n        print(\"never caught\")\n    print(\"after\")\nmain()\nprint(\"not reached\")\n",
    );
    assert!(run.error.is_none(), "{:?}", run.error);
    assert_eq!(run.exit_status, Some(3));
    assert_eq!(run.stdout, ["before"]);
    let run = crate::run_source("import sys\nprint(1)\nsys.exit()\n");
    assert_eq!((run.exit_status, run.error.is_none()), (Some(0), true));
    let run = crate::run_source("print(1)\nexit(2)\n");
    assert_eq!(run.exit_status, Some(2));
    // A run that is not a person's own command has no arguments and no standard input.
    assert_eq!(
        out("import sys\nprint(sys.argv, len(sys.argv))\n"),
        ["[] 0"]
    );
    let e = err("name = input()\n");
    assert!(e.contains("no standard input"), "{e}");
    let e = err("import sys\ntext = sys.stdin.read()\n");
    assert!(e.contains("no standard input"), "{e}");
}

#[test]
fn finally_runs_whatever_way_the_block_is_left() {
    let src = r#"def f(v):
    try:
        return int(v)
    except ValueError:
        return -1
    finally:
        print("checked", v)
print(f("7"), f("x"))
for n in [1, 2, 3]:
    try:
        if n == 2:
            continue
        print("n", n)
    finally:
        print("after", n)
try:
    try:
        x = 1 / 0
    finally:
        print("cleanup")
except ZeroDivisionError:
    print("caught")
"#;
    assert_eq!(
        out(src),
        [
            "checked 7",
            "checked x",
            "7 -1",
            "n 1",
            "after 1",
            "after 2",
            "n 3",
            "after 3",
            "cleanup",
            "caught"
        ]
    );
    // A `try` without a handler is still told so, when no `finally` follows.
    let e = err("try:\n    x = 1\nprint(x)\n");
    assert!(e.contains("except"), "{e}");
}

/// Programs with their output, run by the interpreter here and built by the native test
/// (`aot_dyn_tests.rs`): none of them reaches outside the program, so `ahsare build` takes
/// them.
pub(crate) const NATIVE_PROGRAMS: &[(&str, &[&str])] = &[
    (
        r#"d = {"a": 1, "b": 2, "c": 3}
k = "b"
print(d.pop("a"), d.pop(k), d.pop("zz", 0), d)
g = {}
for w in ["apple", "avocado", "bean"]:
    g.setdefault(w[0], []).append(w)
g.setdefault("z", 0)
print(g)
s = set()
s.add(2); s.add(2); s.update([3, 4]); s.discard(3); s.discard(9)
print(sorted(s), s.union([9]), s.intersection([4, 5]), s.difference([4]))
xs = [10, 20, 30]
print(xs.pop(0), xs.pop(), xs, 7 % 3)
"#,
        &[
            "1 2 0 {\"c\": 3}",
            "{\"a\": [\"apple\", \"avocado\"], \"b\": [\"bean\"], \"z\": 0}",
            "[2, 4] [2, 4, 9] [4] [2]",
            "10 30 [20] 1",
        ],
    ),
    (
        r#"print("%s has %d items (%.2f%%) %5d|%-4s|%05.1f|%x" % ("ada", 3, 12.345, 42, "ab", 3.14159, 255), "n=%d" % 5)
print("{} and {}".format("a", 2), "{0}-{1}-{0}".format("x", "y"), "{name}: {n:>4}".format(name="k", n=7))
print("123".isdigit(), "ab".isalpha(), "a1".isalnum(), " ".isspace(), "Ab".isupper(), "7".zfill(3), "ab".rjust(5, "."), "ab".ljust(4) + "|", "x".center(4, "*"))
print("  pad ".lstrip() + "|", "  pad ".rstrip() + "|", "xxhixx".strip("x"), "hello".capitalize(), "a\nb\r\nc\n".splitlines())
"#,
        &[
            "ada has 3 items (12.35%)    42|ab  |003.1|ff n=5",
            "a and 2 x-y-x k:    7",
            "true true true true false 007 ...ab ab  | *x**",
            "pad |   pad| hi Hello [\"a\", \"b\", \"c\"]",
        ],
    ),
    (
        r#"import heapq
from collections import deque
h = []
for v in [5, 1, 4]:
    heapq.heappush(h, v)
heapq.heappush(h, 0)
print(heapq.heappop(h), heapq.heappop(h), len(h))
t = [(2, "b"), (1, "z"), (1, "a")]
heapq.heapify(t)
print(heapq.heappop(t), heapq.heappop(t))
q = deque([1, 2])
q.append(3); q.appendleft(0)
print(q.popleft(), q.pop(), list(q), divmod(17, 5), divmod(-7, 2), max(3, 9, 4), min(3, 9, 4), max([], default=0))
"#,
        &[
            "0 1 2",
            "[1, \"a\"] [1, \"z\"]",
            "0 3 [1, 2] [3, 2] [-4, 1] 9 3 0",
        ],
    ),
];

#[test]
fn maps_sets_texts_and_heaps_take_the_python_spellings() {
    for (src, want) in NATIVE_PROGRAMS {
        assert_eq!(out(src), *want, "{src}");
    }
    assert_eq!(
        out("print(chr(ord(\"a\") + 2), ord(\"A\"), chr(231))\n"),
        ["c 65 ç"]
    );
}

/// A line that only calls a function declared with `def` shows nothing, as in Python; a
/// line that only calls an `fn` function shows what it returns, as before.
#[test]
fn a_call_line_of_a_def_function_shows_nothing() {
    assert_eq!(
        out("def add(xs, v):\n    xs.append(v)\n    return len(xs)\nxs = []\nadd(xs, 3)\nprint(xs)\n"),
        ["[3]"]
    );
    assert_eq!(
        out("fn add(xs, v):\n    xs.append(v)\n    return len(xs)\nxs = []\nadd(xs, 3)\nprint(xs)\n"),
        ["1", "[3]"]
    );
    assert_eq!(
        out("d = {}\nd.setdefault(\"a\", 5)\nprint(d)\n"),
        ["{\"a\": 5}"]
    );
}

/// What a program had before this round keeps its meaning: its own `open`, `write`, `add`
/// and `with`, a list's `pop(i)`, `%` of numbers, a call line of an `fn` function.
#[test]
fn a_programs_own_names_and_a_lists_pop_stay() {
    assert_eq!(
        out("fn open(a):\n    return a * 2\nfn exit(a):\n    return a + 1\nfn ord(a):\n    return \"o\"\nprint(open(4), exit(1), ord(1))\n"),
        ["8 2 o"]
    );
    assert_eq!(
        out("model Log(lines):\n    fn write(v):\n        lines.push(v)\n    fn add(v):\n        lines.push(v + 1)\nb = Log([])\nb.write(1)\nb.add(1)\nprint(b.lines)\n"),
        ["[1, 2]"]
    );
    assert_eq!(out("with = 3\nfinally = 4\nprint(with + finally)\n"), ["7"]);
    // An index that is not a text, on a name the program never gives a map: the list's.
    let e = err("def f(xs, i):\n    return xs.pop(i)\nprint(f({\"a\": 1}, \"a\"))\n");
    assert!(e.contains("pop"), "{e}");
    assert_eq!(out("x = 17\nprint(x % 5, 7.5 % 2)\n"), ["2 1.5"]);
}

#[test]
fn what_is_not_supported_says_so() {
    let e = err("f = open(\"x\", \"r+\")\n");
    assert!(e.contains("\"r\", \"w\", \"a\" or \"x\""), "{e}");
    let e = err("xs = [1]\nxs.write(\"a\")\n");
    assert!(e.contains("opened for writing"), "{e}");
    // Python's own words since docs/DESIGN_V85.md.
    let e = err("print(\"%d and %d\" % 5)\n");
    assert!(e.contains("not enough arguments for format string"), "{e}");
    let e = err("print(\"{} {}\".format(1))\n");
    assert!(e.contains("no value"), "{e}");
}
