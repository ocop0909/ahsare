//! Tests for docs/DESIGN_V11.md: what an uncaught error prints after its message (the values
//! of the failing line, the calls that led there, a repair line) and the warnings for
//! mistakes that raise no error.

use std::path::Path;

/// The plain diagnostic and the one with the repair lines, as `ahsare run` prints them.
fn both(src: &str, files: &[(&str, &str)]) -> (String, String) {
    let mut read = |p: &Path| -> std::io::Result<String> {
        let name = p.file_name().and_then(|n| n.to_str()).unwrap_or_default();
        files
            .iter()
            .find(|(f, _)| *f == name)
            .map(|(_, text)| text.to_string())
            .ok_or_else(|| std::io::ErrorKind::NotFound.into())
    };
    let bundle = crate::bundle_from(Path::new("main.ahs"), src.to_string(), &mut read)
        .unwrap_or_else(|e| panic!("{}", e.format_diagnostic()));
    let run = crate::run_source(&bundle.source);
    let error = run
        .error
        .unwrap_or_else(|| panic!("expected an error\n{src}"));
    (
        bundle.format_diagnostic_at(&error, run.error_line),
        bundle.format_repair(&error, run.error_line, run.fault.as_ref()),
    )
}

fn report(src: &str) -> String {
    both(src, &[]).1
}

/// The lines a report adds to the plain diagnostic, without their lead.
fn added(src: &str) -> Vec<String> {
    let (plain, full) = both(src, &[]);
    assert!(full.starts_with(&plain), "plain:\n{plain}\nfull:\n{full}");
    full[plain.len()..]
        .lines()
        .filter(|l| !l.is_empty())
        .map(|l| l.trim_start_matches("   = ").to_string())
        .collect()
}

#[test]
fn an_index_error_shows_the_values_the_call_and_the_valid_indexes() {
    let lines = added(
        "xs = [1, 2, 3]\nfn pick(i):\n    return xs[i]\ntotal = 0\nfor k in 0..5:\n    total += pick(k)\n",
    );
    assert_eq!(lines[0], "here, in `pick`: xs = [1, 2, 3], i = 3");
    assert_eq!(
        lines[1],
        "called from line 6: `total += pick(k)`, where k = 3"
    );
    assert!(
        lines[2].starts_with("fix: `xs` has 3 items, so its indexes are 0 to 2"),
        "{lines:?}"
    );
    assert!(
        lines[2].contains("`i` was 3, one past the end"),
        "{lines:?}"
    );
    assert_eq!(lines.len(), 3);
}

#[test]
fn a_missing_key_names_the_closest_key_the_map_has() {
    let text = report(
        "ages = {\"ada\": 36, \"bob\": 41}\nfn age(name):\n    return ages[name]\nprint(age(\"Ada\"))\n",
    );
    assert!(
        text.contains("= here, in `age`: ages = {\"ada\": 36, \"bob\": 41}, name = \"Ada\""),
        "{text}"
    );
    assert!(
        text.contains("`ages` has no key \"Ada\", but it has \"ada\" (differs only in upper and lower case). Its keys: \"ada\", \"bob\""),
        "{text}"
    );
    // An empty map says so and offers no key.
    let text = report("m = {}\nk = \"a\"\nprint(m[k])\n");
    assert!(text.contains("`m` is an empty map here"), "{text}");
}

#[test]
fn a_missing_value_names_the_function_that_ended_without_return() {
    let text = report(
        "fn find(xs, v):\n    for i in 0..xs.len:\n        if xs[i] == v:\n            return i\nr = find([1, 2], 5)\nprint(r + 1)\n",
    );
    assert!(text.contains("= here: r = ()"), "{text}");
    assert!(
        text.contains("`r` was set on line 5 from `find(…)`, and `find` (line 1) can reach its end (line 4) without `return`"),
        "{text}"
    );
    // A function with no `return` at all, called on the failing line itself.
    let text = report("fn twice(n):\n    n * 2\nprint(twice(4) + 1)\n");
    assert!(
        text.contains("`twice` (line 1) has no `return value` at all"),
        "{text}"
    );
}

#[test]
fn a_wrong_generic_hint_gives_way_to_what_the_values_say() {
    let (plain, full) = both(
        "fn add(a, b):\n    return a + b\nn = \"5\"\nprint(add(n, 3))\n",
        &[],
    );
    // The message alone suggests turning the number into text.
    assert!(
        plain.contains("= help: convert the number first"),
        "{plain}"
    );
    assert!(!full.contains("= help:"), "{full}");
    assert!(
        full.contains("= here, in `add`: a = \"5\", b = 3"),
        "{full}"
    );
    assert!(
        full.contains("`a` holds text that reads as a number. To calculate with it write `int(a)`"),
        "{full}"
    );
    // Text that is no number keeps the hint: joining is what the line wants.
    let (plain, full) = both("n = 5\nprint(\"total: \" + n)\n", &[]);
    assert!(full.starts_with(&plain), "{full}");
    assert!(full.contains("= help: convert the number first"), "{full}");
}

#[test]
fn other_messages_get_their_repair_line() {
    let fix = |src: &str| {
        added(src)
            .into_iter()
            .find(|l| l.starts_with("fix: "))
            .unwrap_or_else(|| panic!("no fix line\n{src}"))
    };
    assert!(fix("model Point(x, y)\np = Point(1, 2)\nprint(p.z)\n")
        .contains("`Point` (line 1) has the fields `x`, `y`"));
    assert!(
        fix("model Item(name, qty)\ni = Item(\"a\", 2)\nprint(i.nmae)\n")
            .contains("Closest: `name`")
    );
    assert!(
        fix("fn mean(xs):\n    return xs.sum / xs.len\nprint(mean([]))\n")
            .starts_with("fix: `xs` is empty here")
    );
    assert!(fix("d = 0\nprint(10 / d)\n").starts_with("fix: `d` is 0 here"));
    assert!(fix("t = \"12a\"\nprint(int(t))\n").contains("it holds \"a\""));
    assert!(fix("t = \"3.5\"\nprint(int(t))\n").contains("use `float(text)`"));
    assert!(fix("fn area(w, h):\n    return w * h\nprint(area(3))\n")
        .contains("`area` is declared on line 1 as `area(w, h)`"));
    // A number is a key since docs/DESIGN_V29.md; a record is not.
    assert!(
        fix("model P(x)\nm = {}\nm[P(1)] = \"x\"\n").contains("key the map by one of its fields")
    );
    assert!(fix("word = \"abc\"\ni = 3\nprint(word[i])\n")
        .starts_with("fix: `word` has 3 characters, so its indexes are 0 to 2"));
    assert!(
        fix("fn f(items):\n    cnt = 0\n    for x in items:\n        cnt += 1\n    return count\nprint(f([1, 2]))\n")
            .contains("no `count` exists here, but `cnt` does (line 2")
    );
}

#[test]
fn a_loop_variable_and_the_parameters_are_shown_with_the_line() {
    let lines = added(
        "grid = [[1, 2, 3], [4, 5, 6]]\nfn cell(g, r, c):\n    row = g[r]\n    return row[c]\ns = 0\nfor r in 0..2:\n    for c in 0..4:\n        s += cell(grid, r, c)\n",
    );
    // `g` and `r` are not on the failing line: they are the function's parameters.
    assert_eq!(
        lines[0],
        "here, in `cell`: row = [1, 2, 3], c = 3, g = [[1, 2, 3], [4, 5, 6]], r = 0"
    );
    assert!(lines[1].starts_with("called from line 8: `s += cell(grid, r, c)`, where "));
    assert!(lines[1].contains("r = 0, c = 3"), "{lines:?}");
    // A loop variable the failing line does not name is shown too.
    let lines = added("xs = [4]\nfor d in xs:\n    q = [1]\n    q[3]\n");
    assert_eq!(lines[0], "here: q = [1], d = 4");
}

#[test]
fn a_handled_error_leaves_nothing_behind() {
    let lines = added(
        "m = {\"a\": 1}\nhits = 0\nfor k in [\"a\", \"b\"]:\n    try:\n        hits += m[k]\n    except e:\n        hits += 0\ny = m[\"zz\"] else 7\nxs = [1]\nprint(xs[y])\n",
    );
    assert_eq!(lines[0], "here: xs = [1], y = 7");
    assert!(lines[1].starts_with("fix: `xs` has 1 item, "), "{lines:?}");
    assert_eq!(lines.len(), 2);
}

#[test]
fn a_secret_is_never_shown() {
    let text = report(
        "key = secret(\"s3cr3t\")\nxs = [1, 2]\nfn f(k, j):\n    return xs[j]\nprint(f(key, 5))\n",
    );
    assert!(text.contains("k = <secret>"), "{text}");
    assert!(text.contains("key = <secret>"), "{text}");
    assert!(!text.contains("s3cr3t\")\n   ="), "{text}");
    assert_eq!(text.matches("s3cr3t").count(), 0, "{text}");
}

#[test]
fn a_comprehension_shows_the_element_it_failed_on() {
    let lines = added("rows = [[1, 2], [3], [4, 5]]\nsecond = [r[1] for r in rows]\n");
    assert_eq!(lines[0], "here: r = [3], rows = [[1, 2], [3], [4, 5]]");
    assert!(lines[1].starts_with("fix: `r` has 1 item,"), "{lines:?}");
}

#[test]
fn deep_recursion_keeps_the_innermost_calls_and_the_first() {
    // How deep the calls get before the limit depends on the thread's stack; the shape of
    // the report does not.
    let (plain, _) = both("fn f(n):\n    return f(n + 1)\nf(0)\n", &[]);
    let lines = added("fn f(n):\n    return f(n + 1)\nf(0)\n");
    assert!(lines[0].starts_with("here, in `f`: n = "), "{lines:?}");
    assert!(
        lines[1].starts_with("called from line 2: `return f(n + 1)`, where n = "),
        "{lines:?}"
    );
    let more = lines
        .iter()
        .position(|l| l.starts_with("… ") && l.ends_with(" more calls like these …"))
        .expect("the calls left out are counted");
    assert_eq!(lines[more + 1], "called from line 3: `f(0)`");
    assert!(lines.len() < 12, "{lines:?}");
    if plain.contains("Maximum call depth") {
        let last = lines.last().expect("a fix line");
        assert!(last.starts_with("fix: the calls never reached a case that returns"));
    }
}

#[test]
fn a_broken_requirement_shows_the_calling_line() {
    let lines = added(
        "fn clamp(x: Int, lo: Int, hi: Int) -> Int:\n    requires lo <= hi\n    return min(max(x, lo), hi)\nfn norm(v, top):\n    return clamp(v, top, 0)\nfor v in [3, 9]:\n    print(norm(v, 5))\n",
    );
    assert_eq!(lines[0], "here, in `norm`: v = 3, top = 5");
    assert_eq!(
        lines[1],
        "called from line 7: `print(norm(v, 5))`, where v = 3"
    );
}

#[test]
fn a_line_of_an_imported_file_is_named_with_its_file() {
    let (_, full) = both(
        "import \"lib\"\nfn outer(a):\n    return inner(a, a)\nprint(outer(3))\n",
        &[(
            "lib.ahs",
            "fn inner(w, h):\n    return ratio(w, h)\nfn ratio(w, h):\n    return w / (w - h)\n",
        )],
    );
    assert!(full.contains("--> lib.ahs:4"), "{full}");
    assert!(full.contains("= here, in `ratio`: w = 3, h = 3"), "{full}");
    assert!(
        full.contains("= called from lib.ahs:2: `return ratio(w, h)`"),
        "{full}"
    );
    assert!(
        full.contains("= called from line 3: `return inner(a, a)`, where a = 3"),
        "{full}"
    );
}

#[test]
fn long_values_are_cut_and_say_how_long_they_are() {
    let text = report(
        "data = [i * i for i in 0..500]\ntext = \"lorem ipsum \" * 30\nfn look(d, t, n):\n    return d[n] + t.len\nprint(look(data, text, 700))\n",
    );
    assert!(text.contains("… 4"), "{text}");
    assert!(text.contains("] (len 500)"), "{text}");
    assert!(text.contains("(360 characters)"), "{text}");
    assert!(text.lines().all(|l| l.chars().count() < 400), "{text}");
}

#[test]
fn a_checker_error_gets_no_values_but_keeps_its_repair_line() {
    // The checker refuses the program before it runs: nothing was recorded.
    let (plain, full) = both("fn area(w, h):\n    return w * h\nprint(area(3))\n", &[]);
    assert!(full.starts_with(&plain));
    assert!(!full.contains("= here"), "{full}");
    // A syntax error is left as it is.
    let mut none =
        |_: &Path| -> std::io::Result<String> { Err(std::io::ErrorKind::NotFound.into()) };
    let bundle = crate::bundle_from(Path::new("main.ahs"), "x = (1\n".to_string(), &mut none);
    if let Ok(bundle) = bundle {
        let run = crate::run_source(&bundle.source);
        let error = run.error.expect("a syntax error");
        assert_eq!(
            bundle.format_repair(&error, run.error_line, run.fault.as_ref()),
            bundle.format_diagnostic_at(&error, run.error_line)
        );
    }
}

fn warned(src: &str) -> Vec<(usize, String)> {
    let report = crate::check_report(src, "main.ahs");
    report["diagnostics"]
        .as_array()
        .map(|d| {
            d.iter()
                .filter(|w| w["severity"] == "warning")
                .map(|w| {
                    (
                        w["line"].as_u64().unwrap_or(0) as usize,
                        w["kind"].as_str().unwrap_or_default().to_string(),
                    )
                })
                .collect()
        })
        .unwrap_or_default()
}

#[test]
fn a_path_without_return_is_a_warning() {
    let src = "fn find(xs, v):\n    for i in 0..xs.len:\n        if xs[i] == v:\n            return i\nprint(find([1], 1))\n";
    assert_eq!(warned(src), [(1, "missing_return".to_string())]);
    let text = crate::warnings(src);
    assert_eq!(text.len(), 1);
    assert!(text[0]
        .1
        .contains("can reach its end (line 4) without `return`"));
    // Every path returns or raises: nothing to say.
    for ok in [
        "fn sign(x):\n    if x < 0:\n        return -1\n    else:\n        return 1\nprint(sign(2))\n",
        "fn pos(x):\n    if x > 0:\n        return x\n    raise \"not positive\"\nprint(pos(2))\n",
        "fn spin(x):\n    while true:\n        x += 1\n        if x > 9:\n            return x\nprint(spin(2))\n",
        "half(x) = x / 2\nprint(half(4))\n",
    ] {
        assert_eq!(warned(ok), [], "{ok}");
    }
}

#[test]
fn a_value_line_that_was_meant_as_the_result_is_a_warning() {
    let src = "fn twice(n):\n    n * 2\nx = twice(4)\nprint(x)\n";
    assert_eq!(warned(src), [(1, "value_not_returned".to_string())]);
    assert!(crate::warnings(src)[0]
        .1
        .contains("its last line (line 2) prints its value and the call on line 3 gets `()`"));
    // A procedure whose result nobody uses is fine, and so is a written `print`.
    assert_eq!(warned("fn show(n):\n    print(n * 2)\nshow(4)\n"), []);
    assert_eq!(
        warned("fn log(xs, v):\n    xs.push(v)\nys = []\nlog(ys, 1)\n"),
        []
    );
    let used = "fn show(n):\n    print(n * 2)\nx = show(4)\n";
    assert_eq!(warned(used), [(1, "value_not_returned".to_string())]);
    assert!(crate::warnings(used)[0].1.contains("is used as a value"));
}

#[test]
fn an_assignment_that_hides_a_script_name_is_a_warning() {
    let src =
        "best = 0\nfn consider(v):\n    if v > best:\n        best = v\nconsider(5)\nprint(best)\n";
    assert_eq!(warned(src), [(4, "local_hides_script_name".to_string())]);
    // A local that happens to share the name is set before it is read: no warning.
    let own = "total = 0\nfn sum3(xs):\n    total = 0\n    for x in xs:\n        total = total + x\n    return total\nprint(sum3([1, 2]))\n";
    assert_eq!(warned(own), []);
    // `+=` updates the script's variable and a declared `var` is assigned from anywhere.
    let add = "count = 0\nfn bump():\n    count += 1\nbump()\nprint(count)\n";
    assert_eq!(warned(add), []);
}

#[test]
fn a_missing_value_is_traced_back_through_the_call_that_passed_it() {
    let text = report(
        "fn money(c):\n    return c / 100\nfn place(n):\n    if n < 10:\n        return n * 5\n    n * 4\nfor q in [2, 12]:\n    t = place(q)\n    print(money(t))\n",
    );
    assert!(text.contains("= here, in `money`: c = ()"), "{text}");
    assert!(
        text.contains("= fix: on line 9, `t` is `()` (no value). `t` was set on line 8 from `place(…)`, and `place` (line 3) can reach its end"),
        "{text}"
    );
}

#[test]
fn a_fallback_on_the_line_does_not_mix_up_the_values() {
    // `a else b` runs `a` in a function of its own on the same line: each body's names are
    // read from its own frame.
    let lines = added(
        "grid = [[2, 8], [0, 2]]\nm = {\"a\": 1}\nw = \"zz\"\nm[w] += ((grid[0][1] else 1) % 7)\n",
    );
    assert_eq!(
        lines[0],
        "here: m = {\"a\": 1}, w = \"zz\", grid = [[2, 8], [0, 2]]"
    );
    let lines = added(
        "fn f(xs, i, big):\n    y = (xs[i] else 0) + (big * big else 1)\n    return y\nprint(f([1], 4, 9223372036854775807))\n",
    );
    assert_eq!(
        lines[0],
        "here, in `f`: xs = [1], i = 4, big = 9223372036854775807"
    );
    assert_eq!(
        lines[1],
        "called from line 4: `print(f([1], 4, 9223372036854775807))`"
    );
}

#[test]
fn many_long_values_get_a_line_each() {
    let lines = added(
        "data = [i * i for i in 0..500]\ntext = \"lorem ipsum \" * 30\nfn look(d, t, n):\n    return d[n] + t.len\nprint(look(data, text, 700))\n",
    );
    assert_eq!(lines[0], "here, in `look`:");
    assert!(
        lines[1].trim_start().starts_with("d = [0, 1, 4, 9"),
        "{lines:?}"
    );
    assert!(lines[1].starts_with("     "), "{lines:?}");
}

#[test]
fn errors_a_try_took_are_kept_on_request() {
    let src = "fn item(xs, i):\n    return xs[i] * 2\nfn safe(xs, i):\n    try:\n        return item(xs, i)\n    except e:\n        return -1\ntotal = 0\nfor k in 0..5:\n    total += safe([1, 2, 3], k)\ny = [1][9] else 0\ntry:\n    raise \"mine\"\nexcept e:\n    total += 1\nprint(total)\n";
    // Nothing is kept unless asked for.
    let run = crate::run_source(src);
    assert_eq!(run.stdout, ["11"]);
    assert!(run.caught.0.is_empty() && run.caught.1 == 0);
    crate::set_caught_reported(true);
    let run = crate::run_source(src);
    crate::set_caught_reported(false);
    assert_eq!(run.stdout, ["11"]);
    assert!(run.error.is_none());
    // The two bad indexes, not the fallback `a else b` and not the program's own `raise`.
    let (caught, more) = &run.caught;
    assert_eq!((caught.len(), *more), (2, 0), "{caught:?}");
    assert_eq!(caught[0].line, Some(2));
    let fault = caught[0].fault.as_ref().expect("the frame of `item`");
    assert!(fault.frames[0]
        .here
        .iter()
        .any(|v| v.name == "i" && v.value == crate::Value::Int(3)));
    let mut none =
        |_: &Path| -> std::io::Result<String> { Err(std::io::ErrorKind::NotFound.into()) };
    let bundle = crate::bundle_from(Path::new("main.ahs"), src.to_string(), &mut none)
        .unwrap_or_else(|e| panic!("{}", e.format_diagnostic()));
    let shown = bundle.format_repair(&caught[0].error, caught[0].line, caught[0].fault.as_ref());
    assert!(
        shown.contains("= here, in `item`: xs = [1, 2, 3], i = 3"),
        "{shown}"
    );
    // A later run on the thread starts empty.
    assert!(crate::run_source(src).caught.0.is_empty());
}

#[test]
fn a_call_whose_result_is_printed_by_accident_is_a_warning() {
    let src = "model P(toks, i)\nfn take(p):\n    p.i += 1\n    return p.toks[p.i - 1]\nfn skip_two(p):\n    take(p)\n    _ = take(p)\n    return p.i\nprint(skip_two(P([1, 2, 3], 0)))\n";
    assert_eq!(warned(src), [(6, "call_result_printed".to_string())]);
    assert!(crate::warnings(src)[0].2.contains("`_ = take(...)`"));
    // A function that changes nothing is called to show its value; a written `print` is meant.
    assert_eq!(
        warned("half(x) = x / 2\nfn show(n):\n    half(n)\nshow(8)\n"),
        []
    );
    let printed = "model P(toks, i)\nfn take(p):\n    p.i += 1\n    return p.toks[p.i - 1]\nq = P([5], 0)\nprint(take(q))\n";
    assert_eq!(warned(printed), []);
}
