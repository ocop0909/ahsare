//! Tests for docs/DESIGN_V18.md: machine code for instruction lists (`vmjit.rs`,
//! `vmjit_cg.rs`). The one promise is that nothing a program prints, returns or fails with
//! depends on whether a list ran as machine code, so every program here runs with machine
//! code off and then with thresholds that ask for it at once, at the second and seventh
//! call or pass, and late, and the runs must agree in everything [`run_source`] reports.

use crate::run_source;
use crate::vmjit::{eager, made};

/// What one run reported: everything as text, the lines printed and the error.
#[derive(Clone, PartialEq, Debug)]
struct Seen {
    all: String,
    printed: Vec<String>,
    error: Option<String>,
}

fn seen(src: &str) -> Seen {
    let run = run_source(src);
    let error = run.error.map(|e| e.to_string());
    Seen {
        all: format!(
            "{:#?}",
            (
                &run.stdout,
                run.return_value,
                &error,
                run.error_line,
                run.fault
            )
        ),
        printed: run.stdout,
        error,
    }
}

/// Runs `src` without machine code and with it at four thresholds; all must report the
/// same. Returns that report and how many lists got machine code at the eager threshold.
/// The runs are on a thread with the command-line tool's stack: on a test's own small
/// stack no list is ever entered as machine code.
fn same(src: &str) -> (Seen, usize) {
    crate::stack::run_with_profile_stack(|| {
        eager(Some(0));
        let plain = seen(src);
        let mut eager_made = 0;
        for at in [1, 2, 7, 100] {
            eager(Some(at));
            let before = made();
            let got = seen(src);
            if at == 1 {
                eager_made = made() - before;
            }
            assert_eq!(got.all, plain.all, "threshold {at}, program:\n{src}");
        }
        // And with the lists compiled on the compiling thread while the program runs on.
        crate::vmjit::compile_away(true);
        for at in [1, 7] {
            eager(Some(at));
            let got = seen(src);
            assert_eq!(
                got.all, plain.all,
                "threshold {at}, compiled away, program:\n{src}"
            );
        }
        crate::vmjit::compile_away(false);
        (plain, eager_made)
    })
}

/// As [`same`], and the program must print `lines` with no error and must have got
/// machine code for at least one list.
fn prints(src: &str, lines: &[&str]) {
    let (plain, made) = same(src);
    assert_eq!(plain.error, None, "{src}");
    assert_eq!(plain.printed, lines, "{src}");
    assert!(made > 0, "no list got machine code:\n{src}");
}

/// As [`prints`] for a program whose loops the cost rule may leave to the interpreter
/// (their passes are mostly work machine code hands back), so no machine code is asked for.
fn prints_either_way(src: &str, lines: &[&str]) {
    let (plain, _) = same(src);
    assert_eq!(plain.error, None, "{src}");
    assert_eq!(plain.printed, lines, "{src}");
}

/// As [`same`], and the program must stop with an error whose text contains `error`.
fn fails(src: &str, error: &str) {
    let (plain, _) = same(src);
    let got = plain.error.clone().unwrap_or_default();
    assert!(got.contains(error), "{got}\n{}\n{src}", plain.all);
}

#[test]
fn number_loops() {
    prints(
        "total = 0\nfor i in 0..5000:\n    if i % 3 == 0 or i % 7 == 2:\n        total += i * 2\n    else:\n        total -= 1\nprint(total)\n",
        &["10706429"],
    );
    prints(
        "best = 0\nbest_n = 0\nfor n in 1..300:\n    x = n\n    steps = 0\n    while x != 1:\n        if x % 2 == 0:\n            x = x / 2\n        else:\n            x = 3 * x + 1\n        steps += 1\n    if steps > best:\n        best = steps\n        best_n = n\nprint(best_n, best)\n",
        &["231 127"],
    );
    prints(
        "inside = 0\nfor py in 0..24:\n    for px in 0..40:\n        x0 = px * 3.5 / 40 - 2.5\n        y0 = py * 2.0 / 24 - 1.0\n        x = 0.0\n        y = 0.0\n        k = 0\n        while k < 40 and x * x + y * y <= 4.0:\n            t = x * x - y * y + x0\n            y = 2.0 * x * y + y0\n            x = t\n            k += 1\n        if k == 40:\n            inside += 1\nprint(inside)\n",
        &["220"],
    );
    // Division and remainder by literals of every sign, and by a name.
    prints(
        "a = 0\nb = 0\nc = 0\nd = 1\nfor i in -400..400:\n    a += i / 7 + i % 7\n    b += i / -3 + i % -3\n    c += i / 8 + i % 16 + i / 1 + i % 1\n    d = i / d + 1 if d != 0 else 1\n    if d == 0:\n        d = 3\nprint(a, b, c, d)\n",
        &["-58 132 -450 2"],
    );
    prints(
        "x = 0.5\ns = 0.0\nok = true\nfor i in 1..2000:\n    s += x / i - (i % 5) * 0.25\n    ok = ok and s < 1.0e9 or not ok\n    x = -x\nprint(s > -2000.0, s < 0.0, ok)\n",
        &["true true true"],
    );
}

#[test]
fn calls() {
    prints(
        "fn fib(n):\n    if n < 2:\n        return n\n    return fib(n - 1) + fib(n - 2)\nprint(fib(17))\n",
        &["1597"],
    );
    prints(
        "fn even(n):\n    if n == 0:\n        return true\n    return odd(n - 1)\nfn odd(n):\n    if n == 0:\n        return false\n    return even(n - 1)\nfn half(x):\n    return x / 2.0\nfn nothing(x):\n    if x > 1.0e18:\n        print(x)\nc = 0\ns = 0.0\nfor i in 0..300:\n    if even(i % 40):\n        c += 1\n    s += half(i)\n    nothing(s)\nprint(c, s, nothing(1.0) == ())\n",
        &["150 22425 true"],
    );
    // A function whose answer changes kind, and one that gets other kinds later.
    prints(
        "fn pick(i):\n    if i < 150:\n        return i\n    if i < 250:\n        return i * 0.5\n    if i < 280:\n        return \"t\"\n    return i > 290\nfn twice(v):\n    return v + v\nints = 0\nfloats = 0.0\nother = 0\nfor i in 0..300:\n    v = pick(i)\n    if i < 150:\n        ints += twice(v)\n    elif i < 250:\n        floats += twice(v)\n    elif i < 280:\n        other += twice(v).len\n    elif v:\n        other += 100\nprint(ints, floats, other)\n",
        &["22350 19950 960"],
    );
    // Script names a function reads and changes while a loop of the script uses them.
    prints(
        "count = 0\nscale = 2\nfn bump(by):\n    count += by * scale\n    if count > 4000:\n        scale = 1\nfor i in 0..200:\n    bump(i % 5)\n    count -= 1\n    scale = scale + 0\nprint(count, scale)\n",
        &["600 2"],
    );
}

#[test]
fn lists_and_records() {
    prints(
        "n = 60\nxs = [(i * 7919) % 2003 for i in 0..n]\nfor i in 0..n:\n    for j in 0..n - 1 - i:\n        if xs[j] > xs[j + 1]:\n            t = xs[j]\n            xs[j] = xs[j + 1]\n            xs[j + 1] = t\nprint(xs[0], xs[n / 2], xs[-1], xs.len)\n",
        &["0 1073 1960 60"],
    );
    prints(
        "n = 2000\nflags = [true for i in 0..n]\ncount = 0\nfor i in 2..n:\n    if flags[i]:\n        count += 1\n        j = i * i\n        while j < n:\n            flags[j] = false\n            j += i\nprint(count)\n",
        &["303"],
    );
    prints(
        "n = 12\na = [[(i * j) % 7 + 0.5 for j in 0..n] for i in 0..n]\nb = [[(i + j) % 5 for j in 0..n] for i in 0..n]\nc = [[0.0 for j in 0..n] for i in 0..n]\nfor i in 0..n:\n    for j in 0..n:\n        s = 0.0\n        for k in 0..n:\n            s += a[i][k] * b[k][j]\n        c[i][j] = s\ntr = 0.0\nfor i in 0..n:\n    tr += c[i][i]\nprint(tr)\n",
        &["873"],
    );
    prints(
        "model P(x, v)\nfn move(p):\n    p.x += p.v\n    if p.x > 100 or p.x < 0:\n        p.v = -p.v\nps = [P(i % 100, i % 7 - 3) for i in 0..50]\nfor t in 0..40:\n    for i in 0..ps.len:\n        move(ps[i])\ntotal = 0\nfor p in ps:\n    total += p.x\nprint(total)\n",
        &["2833"],
    );
    // Items of several kinds in one list, a list that is shared, a list that grows.
    prints_either_way(
        "xs = [1, 2.5, 3, true, \"four\", [5], 6]\nys = xs\nints = 0\nfloats = 0.0\nrest = 0\nfor round in 0..40:\n    for x in xs:\n        if type(x) == \"Int\":\n            ints += x\n        elif type(x) == \"Float\":\n            floats += x\n        else:\n            rest += 1\n    xs[0] = round\n    if round == 20:\n        xs.push(round)\nprint(ints, floats, rest, ys[0], ys.len, xs.len)\n",
        &["1482 100 120 1 7 8"],
    );
}

#[test]
fn lending_calls() {
    // The item of a list moves into the call and back: from a function and from the
    // script, with other arguments and an answer, records and lists as items.
    prints(
        "model P(x, v)\nfn move(p):\n    p.x += p.v\n    if p.x > 100 or p.x < 0:\n        p.v = -p.v\nfn push(by, p):\n    p.x += by\n    return p.x\nfn grow(row):\n    row.push(row.len)\n    row[0] += 1\nfn drive(ps, n):\n    s = 0\n    for t in 0..n:\n        for i in 0..ps.len:\n            move(ps[i])\n            s += push(t % 3, ps[i])\n    return s\nps = [P(i % 100, i % 7 - 3) for i in 0..30]\nrows = [[i] for i in 0..10]\ns = drive(ps, 40)\nfor t in 0..60:\n    for i in 0..rows.len:\n        grow(rows[i])\n    move(ps[t % 30])\nprint(s, ps[0], ps[29].x, rows[3].len, rows[9][0])\n",
        &["57548 P { v: -3, x: 117 } 36 61 69"],
    );
    // The called function changes the list the item came from, and fails now and then.
    prints_either_way(
        "model P(x, v)\nps = [P(i, 1) for i in 0..20]\nseen = 0\nfn touch(p):\n    p.x += 1\n    seen += 1\n    if seen % 97 == 0:\n        ps.push(P(0, 0))\n    if seen % 131 == 0:\n        ps = [P(5, 5), P(6, 6), P(7, 7)]\n    if seen % 211 == 0:\n        return 1 / (p.x - p.x)\n    return p.x\nn = 0\nbad = 0\nfor t in 0..60:\n    for i in 0..20:\n        try:\n            n += touch(ps[i])\n        except e:\n            bad += 1\nprint(n, bad, seen, ps.len, ps[0], ps[2])\n",
        &["47660 5 1200 32 P { v: 1, x: 60 } P { v: 1, x: 62 }"],
    );
    // A shared list, a parameter that is given a new value, and a position the list
    // does not have.
    fails(
        "model P(x, v)\nfn step(p):\n    p.x += 1\nfn swap(p):\n    p = P(9, 9)\nfn inc(x):\n    x += 1\nps = [P(i, 0) for i in 0..8]\nold = ps\nxs = [0 for i in 0..8]\nfor t in 0..300:\n    step(ps[t % 8])\n    swap(ps[t % 8])\n    inc(xs[t % 8])\n    if t == 150:\n        xs[3] = 0.5\nprint(ps[0].x, old[0].x, xs)\nfor t in 0..300:\n    step(ps[t % 9])\n",
        "List index 8 out of bounds (len=8)",
    );
}

#[test]
fn lists_of_plain_numbers() {
    // Lists that keep only numbers or Bools: read, stored into and walked by position.
    prints(
        "n = 3000\nflags = [true for i in 0..n]\ncount = 0\nfor i in 2..n:\n    if flags[i]:\n        count += 1\n        j = i * i\n        while j < n:\n            flags[j] = false\n            j += i\nxs = [i * 3 % 17 for i in 0..200]\nfs = [i * 0.25 for i in 0..200]\ns = 0\nt = 0.0\nfor round in 0..30:\n    for i in 0..xs.len:\n        xs[i] = xs[i] + i % 5\n        fs[i] = fs[i] * 0.5 + xs[i]\n        s += xs[i]\n    for f in fs:\n        t += f\n    for x in xs:\n        s -= x / 2\non = 0\nfor f in flags:\n    if f:\n        on += 1\nprint(count, on, s, t, xs[7], fs[199], flags[2999])\n",
        &["430 432 118335 446226.99999759067 64 236.0000000500586 true"],
    );
    // A list that gets an item of another kind, a shared list, rows that are replaced.
    prints(
        "xs = [i for i in 0..50]\nys = xs\nbs = [i % 2 == 0 for i in 0..50]\ngrid = [[(i + j) * 0.5 for j in 0..20] for i in 0..20]\ns = 0.0\nc = 0\nfor round in 0..60:\n    for i in 0..xs.len:\n        if round == 20 and i == 10:\n            xs[i] = 2.5\n        if round == 40 and i == 3:\n            bs[i] = 7\n        if round == 50 and i == 0:\n            xs.push(i)\n            bs.push(false)\n        s += xs[i]\n        if bs[i]:\n            c += 1\n    for i in 0..20:\n        for j in 0..20:\n            s += grid[i][j]\n        if round == 30:\n            grid[i][0] = i\n        if round == 45:\n            grid[i] = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20]\nprint(s, c, xs[10], ys[10], bs[3], xs.len, ys.len, grid[3][0], grid[3])\n",
        &["308225 1520 2.5 10 7 51 50 1 [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20]"],
    );
    // Functions that change the list they are given, a list that grows from nothing,
    // and an item no sum can take.
    fails(
        "fn fill(xs, v):\n    for i in 0..xs.len:\n        xs[i] = v\nfn total(xs):\n    t = 0\n    for x in xs:\n        t += x\n    return t\nacc = []\nhist = [0 for i in 0..10]\nfor i in 0..400:\n    acc.push(i % 7)\n    hist[i % 10] += 1\n    if i % 100 == 99:\n        hist[0] += 0.5\ngot = 0\nfor round in 0..50:\n    got += total(acc)\n    if round == 25:\n        fill(acc, 2)\n    if round == 40:\n        acc[3] = \"x\"\nprint(got)\n",
        "Cannot apply `+` to Int and String",
    );
}

#[test]
fn pushes_and_table_cells() {
    // Lists filled by `push`: of Ints, Floats and Bools, inside a function and at the
    // top, a shared list, and items of another kind at the end.
    prints(
        "fn evens(n):\n    out = []\n    for i in 0..n:\n        if i % 2 == 0:\n            out.push(i)\n    return out\nxs = []\nfs = []\nbs = []\nfor i in 0..3000:\n    xs.push(i * 3)\n    fs.append(i * 0.5)\n    bs.push(i % 3 == 0)\nys = xs\ntotal = 0\nfor round in 0..40:\n    es = evens(200)\n    total += es.len + es[99]\n    xs.push(round)\n    if round == 30:\n        fs.push(7)\n        bs.push(\"x\")\nprint(total, xs.len, ys.len, fs.len, bs.len, xs[3001], fs[2999], fs[3000], bs[3000], bs[2999])\n",
        &["11920 3040 3000 3001 3001 1 1499.5 7 x false"],
    );
    // A table filled from its neighbours: index expressions, `op=`, a row that is
    // replaced, a cell of another kind, a second name for the table.
    prints(
        "n = 60\ndp = [[0 for k in 0..n] for i in 0..n]\nfl = [[0.5 for k in 0..n] for i in 0..n]\nkeep = dp\nhits = 0\nfor r in 0..8:\n    for i in 1..n:\n        for k in 1..n:\n            dp[i][k] = dp[i - 1][k] + dp[i][k - 1] + 1\n            if dp[i][k] > 100000:\n                dp[i][k] %= 1000\n            fl[i][k] += dp[i][k - 1] * 0.25\n            dp[i][k] += r\n            hits += 1\n    if r == 4:\n        dp[7] = [1.5 for k in 0..n]\n    if r == 6:\n        fl[0][3] = \"x\"\nprint(dp[n - 1][n - 1], dp[7][5], dp[8][5], fl[n - 1][2], fl[0][3], keep[5][5], hits)\n",
        &["41382 6329.5 10295.5 532.625 x 0 27848"],
    );
    // A cell outside its row.
    fails(
        "n = 40\ng = [[i + k for k in 0..n] for i in 0..n]\ns = 0\nfor r in 0..30:\n    for i in 0..n:\n        for k in 0..n:\n            g[i][k] += 1\n            s += g[i][k - r / 29 * 50]\nprint(s)\n",
        "List index -50 out of bounds (len=40)",
    );
}

#[test]
fn texts_and_maps_between_numbers() {
    prints_either_way(
        "words = {}\ntext = \"\"\nn = 0\nfor i in 0..300:\n    key = \"k\" + str(i % 17)\n    words[key] = (words[key] else 0) + i\n    n += words[key] % 3\n    if i % 50 == 0:\n        text += key\nprint(n, words.len, text, words[\"k3\"])\n",
        &["204 17 k0k16k15k14k13k12 2655"],
    );
}

#[test]
fn errors_are_the_interpreters() {
    fails(
        "x = 1\nfor i in 0..200:\n    x = x * 3\nprint(x)\n",
        "Integer overflow",
    );
    fails(
        "fn part(a, b):\n    return a / (b - 70)\ntotal = 0\nfor i in 0..200:\n    total += part(i * 10, i)\nprint(total)\n",
        "Division by zero",
    );
    fails(
        "xs = [i for i in 0..50]\ns = 0\nfor i in 0..200:\n    s += xs[i]\nprint(s)\n",
        "List index 50 out of bounds (len=50)",
    );
    fails(
        "model P(x, v)\nfn first(ps, i):\n    return ps[i].x + 1\nps = [P(i, 1) for i in 0..90]\nps.push(7)\ns = 0\nfor i in 0..200:\n    s += first(ps, i)\nprint(s)\n",
        "Cannot access field `x` on Int",
    );
    fails(
        "fn down(n):\n    if n == 0:\n        return 0\n    return 1 + down(n - 1)\nprint(down(40))\nprint(down(5000))\n",
        "Maximum call depth (64) exceeded calling `down`",
    );
    fails(
        "fn mix(a, b):\n    return a + b\ns = 0\nfor i in 0..100:\n    s = mix(s, i)\nprint(s)\nprint(mix(s, \"x\"))\n",
        "Cannot apply `+` to Int and String",
    );
    fails(
        "fn f(i):\n    if i == 77:\n        return\n    return i\ns = 0\nfor i in 0..200:\n    s += f(i)\n",
        "Cannot apply `+` to Int and Unit",
    );
}

#[test]
fn errors_a_program_takes() {
    prints(
        "fn part(a, b):\n    return a / b\nbad = 0\ns = 0\nfor i in 0..300:\n    try:\n        s += part(1000, i % 25)\n    except err:\n        bad += 1\n    s += (part(7, i % 2) else 100)\nprint(s, bad)\n",
        &["61242 12"],
    );
    prints_either_way(
        "xs = [i * 2 for i in 0..40]\ns = 0\nfor i in 0..120:\n    s += (xs[i] else -1)\nprint(s)\n",
        &["1480"],
    );
}

#[test]
fn contract_lines_still_check() {
    fails(
        "fn clamp(x, lo, hi):\n    requires lo <= hi\n    ensures result >= lo\n    if x < lo:\n        return lo\n    if x > hi:\n        return hi\n    return x\ns = 0\nfor i in 0..200:\n    s += clamp(i, 10, 150 - i)\nprint(s)\n",
        "Requirement not met: `clamp` requires lo <= hi (line 2); here lo = 10, hi = 9",
    );
}

// ----- whole programs (docs/DESIGN_V39.md) -------------------------------------------------

/// A program read by Python's rules.
fn py(src: &str) -> String {
    format!("{src}{}\n", crate::lexer::PYTHON_RULES_LINE)
}

#[test]
fn texts_and_maps_in_machine_code_loops() {
    // Building texts, counting in a map, reading lists of texts and maps by text keys, a
    // text's characters, lengths, quick built-ins and stores into maps and lists of values.
    prints(
        "counts = {}\nfor i in 0..3000:\n    key = \"w{(i * 31) % 97}\"\n    counts[key] = (counts[key] else 0) + 1\nprint(counts.len, counts[\"w0\"], counts[\"w3\"])\n",
        &["97 31 31"],
    );
    prints(
        &py("def f(n):\n    d = {}\n    for i in range(n):\n        k = str(i % 100)\n        d[k] = d.get(k, 0) + 1\n    return len(d), d['7']\nprint(f(3000))\n"),
        &["(100, 30)"],
    );
    prints(
        "fn run(words, lens, t, out):\n    n = 0\n    for i in 0..2000:\n        w = words[i % 3]\n        n += lens[w] + len(w) + t.len\n        c = t[i % 11]\n        if c == \"o\":\n            out.push(w)\n    return n\nout = [\"s\"]\nn = run([\"a\", \"bb\", \"ccc\"], {\"a\": 1, \"bb\": 2, \"ccc\": 3}, \"hello world\", out)\nprint(n, out.len, out[1])\n",
        &["29998 365 bb"],
    );
    // A list that changes form from Ints to values while a loop pushes into it.
    prints_either_way(
        "xs = []\nfor i in 0..2000:\n    if i == 1500:\n        xs.push(\"x\")\n    else:\n        xs.push(i)\nprint(xs.len, xs[1499], xs[1500], xs[1999])\n",
        &["2000 1499 x 1999"],
    );
}

#[test]
fn function_values_and_methods_in_machine_code_loops() {
    prints(
        &py("def mul(a, b):\n    return a * b\nk = 10\nops = {'add': lambda a, b: a + b, 'mul': mul, 'far': lambda a, b: a + b + k}\nnames = ['add', 'mul', 'far']\ndef run(n):\n    s = 1\n    for i in range(n):\n        s = ops[names[i % 3]](s % 1000, i % 4 + 1)\n    return s\nprint(run(3000))\n"),
        &["501"],
    );
    prints(
        &py("class Acc:\n    def __init__(self):\n        self.n = 0\n        self.log = []\n    def add(self, k):\n        self.n += k\n        if k == 6:\n            self.log.append(self.n)\n        return self.n\ndef run(n):\n    a = Acc()\n    for i in range(n):\n        a.add(i % 7)\n    return a.n, len(a.log)\nb = Acc()\nfor i in range(3000):\n    b.add(i % 7)\nprint(run(3000), b.n, len(b.log))\n"),
        &["(8994, 428) 8994 428"],
    );
}

#[test]
fn errors_inside_values_and_methods_are_the_interpreters() {
    fails(
        &py("def a(x, y):\n    return x + y\ndef b(x, y):\n    return x // y\nops = {'a': a, 'b': b}\nkeys = ['a', 'b']\ns = 0\nfor i in range(3000):\n    s = ops[keys[i % 2]](s % 50, 2999 - i)\nprint(s)\n"),
        "integer division or modulo by zero",
    );
    fails(
        &py("class C:\n    def __init__(self):\n        self.n = 0\n    def go(self, k):\n        if k == 2900:\n            raise ValueError('stop at ' + str(k))\n        self.n += 1\nc = C()\nfor i in range(3000):\n    c.go(i)\n"),
        "stop at 2900",
    );
    fails(
        "m = {\"a\": 1}\nfor i in 0..3000:\n    k = \"a\" if i < 2500 else \"b\"\n    m[\"a\"] = m[k] + 1\n",
        "Key `b` not found in map",
    );
}

#[test]
fn text_methods_in_machine_code_loops() {
    // Lines cut, cleaned and compared: methods, a `for` over a list of texts, text
    // comparisons and texts stored in script names, all in one compiled loop.
    prints(
        "rows = []\nfor i in 0..3000:\n    rows.push(\"  item-{i % 97}, {i * 3}, {i % 2 == 0}  \")\ntext = \"\\n\".join(rows)\nkept = 0\nsame = 0\nchars = 0\nprev = \"\"\nfor line in text.split(\"\\n\"):\n    cells = line.strip().split(\", \")\n    name = cells[0].replace(\"item-\", \"\").upper()\n    if cells[2] == \"true\":\n        kept += 1\n    if name == prev:\n        same += 1\n    prev = name\n    chars += name.len\nprint(kept, same, chars, prev)\n",
        &["1500 0 5690 89"],
    );
    // A long text read character by character and cut with slices; the longest word kept
    // in a script name.
    prints(
        "words = [\"alpha\", \"be\", \"gamma\", \"z\"]\nparts = []\nfor i in 0..2000:\n    parts.push(words[(i * 7) % 4])\ntext = \" \".join(parts)\ncount = 0\nlongest = \"\"\nstart = 0\ni = 0\nn = text.len\nwhile i <= n:\n    if i == n or text[i] == \" \":\n        word = text[start..i]\n        count += 1\n        if word.len > longest.len:\n            longest = word\n        start = i + 1\n    i += 1\nprint(n, count, longest)\n",
        &["8499 2000 alpha"],
    );
    // Methods whose answers are numbers and Bools feed arithmetic and tests.
    prints(
        "fn go(t):\n    s = 0\n    for i in 0..3000:\n        line = \"{i},{i * 2},{i % 7}\"\n        parts = line.split(\",\")\n        s += int(parts[1]) + int(parts[2]) + line.find(\",\")\n        if line.starts_with(\"29\"):\n            s += 1\n    return s\nprint(go(\"x\"))\n",
        &["9016995"],
    );
}

#[test]
fn methods_that_fail_in_machine_code_loops() {
    // A method error late in a hot loop, uncaught and caught, and an argument that changes
    // the method's target before the call.
    fails(
        "vals = [\"ab\", \"cd\", 3]\nn = 0\nfor i in 0..3000:\n    v = vals[0 if i < 2900 else 2]\n    n += v.upper().len\nprint(n)\n",
        "has no method",
    );
    prints_either_way(
        "vals = [\"ab\", \"cd\", 3]\nn = 0\nbad = 0\nfor i in 0..3000:\n    try:\n        n += vals[i % 3].upper().len\n    except e:\n        bad += 1\nprint(n, bad)\n",
        &["4000 1000"],
    );
    prints_either_way(
        "t = \"abc\"\nfn grow():\n    t += \"d\"\n    return \"z\"\nr = \"\"\nfor i in 0..3000:\n    if i % 1000 == 0:\n        r = t.replace(\"a\", grow())\nprint(r, t.len)\n",
        &["zbcdd 6"],
    );
    // A `for` over a list of values of several kinds, compared with a text.
    prints_either_way(
        "fn go(xs):\n    n = 0\n    for k in 0..300:\n        for x in xs:\n            if x == \"a\":\n                n += 1\n    return n\nprint(go([1, \"a\", 2.5, true, (), \"a\", [\"a\"]]))\n",
        &["600"],
    );
}

#[test]
fn comprehensions_literals_and_changing_methods_in_machine_code() {
    // A comprehension with a test, over a list and over a range, inside a hot loop.
    prints(
        "xs = [i for i in 0..2000]\nt = 0\nlast = 0\nfor r in 0..30:\n    ys = [x * 2 for x in xs if x % 3 == 0]\n    zs = [str(i) for i in 0..r]\n    t += ys.len + zs.len\n    last = ys[-1]\nprint(t, last)\n",
        &["20445 3996"],
    );
    // Lists and maps written out in a loop, read back.
    prints(
        "rows = []\nfor i in 0..3000:\n    rows.push({\"id\": i, \"score\": i % 7, \"tags\": [i, \"t\"]})\ns = 0\nfor r in rows:\n    s += r[\"score\"] + r[\"tags\"][0]\nprint(s, rows[5])\n",
        &["4507494 {\"id\": 5, \"score\": 5, \"tags\": [5, \"t\"]}"],
    );
    // Methods that change a list or a map, and a list as the test of a loop.
    prints(
        "xs = [i for i in 0..3000]\ns = 0\nwhile xs:\n    s += xs.pop()\nd = {}\nfor i in 0..3000:\n    d[str(i)] = i\nfor i in 0..1500:\n    d.remove(str(i * 2))\nws = []\nfor i in 0..3000:\n    ws.insert(0, i % 5)\nprint(s, d.len, ws[0..6])\n",
        &["4498500 1500 [4, 3, 2, 1, 0, 4]"],
    );
}

#[test]
fn comprehensions_and_changing_methods_that_fail() {
    // An element that fails late, uncaught and caught; a method on what has none.
    fails(
        "xs = [i for i in 0..3000]\nt = 0\nfor r in 0..5:\n    ys = [100 / (x - 2900) for x in xs]\n    t += ys.len\n",
        "Division by zero",
    );
    prints_either_way(
        "xs = [3, 0, 1]\nbad = 0\nn = 0\nfor r in 0..3000:\n    try:\n        n += [6 / x for x in xs].len\n    except e:\n        bad += 1\nprint(n, bad)\n",
        &["0 3000"],
    );
    prints_either_way(
        "xs = []\nbad = 0\nfor r in 0..3000:\n    try:\n        if r % 3 == 0:\n            xs.push(r)\n        xs.pop()\n        xs.pop()\n    except e:\n        bad += 1\nprint(xs.len, bad)\n",
        &["0 3000"],
    );
}

#[test]
fn lists_in_maps_texts_and_loops_reached_late_in_machine_code() {
    // A list kept in a map under a text key gets its items where it is.
    prints(
        "g = {}\nfor i in 0..3000:\n    k = \"g{i % 7}\"\n    if not g.contains(k):\n        g[k] = []\n    g[k].push(i)\nt = 0\nfor k, xs in g:\n    t += xs.len * 10 + xs[-1]\nprint(t, g[\"g3\"][0..3])\n",
        &["50972 [3, 10, 17]"],
    );
    // A Bool and a number with a point inside a text.
    prints(
        "out = []\nfor i in 0..3000:\n    out.push(\"{i % 2 == 0}-{i / 2.0}-{i}\")\nprint(out[3], out[2998], out.len)\n",
        &["false-1.5-3 true-1499-2998 3000"],
    );
    // Loops the run reaches after the list got machine code.
    prints("s = 0\nfor i in 0..3000:\n    s += i\nys = [i for i in 0..3000]\nfor y in ys:\n    s += y * 2\nzs = [\"a{i}\" for i in 0..3000]\nn = 0\nfor z in zs:\n    n += z.len\nprint(s, n)\n", &["13495500 13890"]);
    // A written-out map with a key twice and keys out of order.
    prints(
        "rows = []\nfor i in 0..3000:\n    rows.push({\"b\": i, \"a\": 1, \"b\": i + 1, \"c\": [i]})\nprint(rows[7], rows.len)\n",
        &["{\"a\": 1, \"b\": 8, \"c\": [7]} 3000"],
    );
    // Adding to what is no list or no key, and taking out keys that are gone.
    prints_either_way("g = {\"x\": [], \"y\": 5}\nbad = 0\nfor i in 0..3000:\n    try:\n        k = \"x\" if i % 3 == 0 else (\"y\" if i % 3 == 1 else \"z\")\n        g[k].push(i)\n    except e:\n        bad += 1\nprint(g[\"x\"].len, bad)\n", &["1000 2000"]);
    prints_either_way("d = {}\nfor i in 0..3000:\n    d[str(i)] = i\nbad = 0\nfor i in 0..3000:\n    try:\n        d.remove(str(i % 1700))\n    except e:\n        bad += 1\nprint(d.len, bad)\n", &["1300 1300"]);
}

#[test]
fn values_moved_into_lists_by_machine_code() {
    // Maps and texts made in a loop go into a list of whole values; the list is shared
    // half way (a second name), so it is copied once there.
    prints(
        "rows = [{\"i\": -1}]\nkeep = []\nfor i in 0..3000:\n    rows.push({\"i\": i, \"t\": \"x{i}\"})\n    if i == 1500:\n        keep = rows\n    rows.push(\"w{i % 10}\")\nn = 0\nfor r in rows:\n    if type(r) == \"Map\":\n        n += r[\"i\"]\nprint(n, rows.len, keep.len, rows[-1], keep[-1])\n",
        &["4498499 6001 3002 w9 {\"i\": 1500, \"t\": \"x1500\"}"],
    );
}

/// docs/DESIGN_V116.md: a list is compiled on the compiling thread while the program runs
/// on as instructions, and its machine code takes over once it is there.
#[test]
fn lists_compiled_on_another_thread_take_over() {
    let src = "fn step(x):\n    return (x * 7 + 3) % 1000\ntotal = 0\nfor i in 0..400000:\n    total += step(i)\nprint(total)\n";
    let before = crate::vmjit::away_made();
    let got = crate::stack::run_with_profile_stack(|| {
        crate::vmjit::compile_away(true);
        eager(Some(16));
        let got = seen(src);
        crate::vmjit::compile_away(false);
        eager(None);
        got
    });
    let want: i64 = (0..400000i64).map(|i| (i * 7 + 3) % 1000).sum();
    assert_eq!(got.printed, vec![want.to_string()]);
    assert_eq!(got.error, None);
    assert!(
        crate::vmjit::away_made() > before,
        "nothing was compiled away"
    );
}

/// docs/DESIGN_V121.md: a comprehension that is not inside a loop asks for machine code
/// itself, and its machine code takes over in the middle of its passes.
#[test]
fn comprehensions_alone_get_machine_code() {
    // A list of pairs, a map, a filter over a map's items and a sum over pairs.
    prints(
        "pairs = [(i, i % 7) for i in 0..30000]\nnames = {i: str(i) for i in 0..3000}\nsmall = {v: k for k, v in names.items() if k < 50}\ntotal = 0\nfor a, b in pairs:\n    total += a * b\nprint(pairs.len, names[2999], small.len, total)\n",
        &["30000 2999 50 1349925005"],
    );
    // A failure in the middle of a comprehension's passes is the interpreter's.
    fails(
        "xs = [10 / (500 - i) for i in 0..3000]\nprint(xs.len)\n",
        "Division by zero",
    );
    // A comprehension whose items change kind halfway.
    prints(
        "ys = [i if i < 1500 else str(i) for i in 0..3000]\nprint(ys[1499], ys[1500], ys.len)\n",
        &["1499 1500 3000"],
    );
}

/// docs/DESIGN_V122.md: a comprehension's item goes into its list, and a pair of numbers
/// is split, in machine code; a list that fills up, items of another kind and pairs that
/// are not pairs go back to the instruction list.
#[test]
fn comprehension_pushes_and_pairs_in_machine_code() {
    prints(
        "pairs = [(i, i % 7) for i in 0..20000]\nprods = [a * b for a, b in pairs]\nfl = [x * 0.5 for x in 0..6000]\nprint(sum(prods), prods.len, fl[5999])\n",
        &["599989999 20000 2999.5"],
    );
    // Pairs that stop being pairs, and items that change kind.
    prints(
        "xs = [(i, i + 1) for i in 0..5000]\nxs.push((1, 2, 3))\nn = 0\ntry:\n    ys = [a + b for a, b in xs]\nexcept:\n    n = 1\nzs = [i if i % 2 == 0 else str(i) for i in 0..5000]\nprint(n, zs[4999], zs.len)\n",
        &["1 4999 5000"],
    );
    // A sum past 64 bits is the interpreter's error.
    fails(
        "big = [9223372036854775807 for i in 0..3000]\nprint(sum(big))\n",
        "Integer overflow",
    );
}

/// docs/DESIGN_V124.md: a comprehension over a list of numbers steps in machine code, and
/// the keys and elements of `sorted`/`max`/`min` by a key go onto their lists there.
#[test]
fn comprehensions_over_lists_and_keys_in_machine_code() {
    prints(
        &py("data = [(i * 7919) % 1003 for i in range(30000)]\ntop = sorted(data, key=lambda x: -x)[:3]\nsq = [x * x for x in data if x % 2]\nbest = max(data, key=lambda x: x % 100)\nlow = min(data, key=lambda x: (x % 10, -x))\nrows = sorted([[i % 10, i // 10] for i in range(20000)], key=lambda p: (p[1], -p[0]))\nprint(top, len(sq), sum(sq), best, low, rows[0], rows[-1])\n"),
        &["[1002, 1002, 1002] 14984 5015370928 699 1000 [9, 0] [0, 1999]"],
    );
    // A list whose items change kind in the middle of a comprehension's passes.
    prints(
        &py("xs = list(range(20000))\nxs.append('a')\nn = 0\ntry:\n    ys = [x + 1 for x in xs]\nexcept TypeError:\n    n = 1\nzs = [str(x) for x in xs]\nprint(n, len(zs), zs[-1])\n"),
        &["1 20001 a"],
    );
}

/// docs/DESIGN_V132.md: a loop whose pass may `raise` gets machine code (the `raise` is
/// handed to the interpreter, and its handler too), and `raise K("...")` or `raise K(f"...")`
/// makes its text without the helper.
#[test]
fn loops_that_raise_get_machine_code() {
    prints(
        &py("s = 0\nfor i in range(3000):\n    try:\n        if i % 10 == 0:\n            raise ValueError(\"x\" + str(i))\n        s += i\n    except:\n        s -= 1\nprint(s)\n"),
        &["4049700"],
    );
    prints(
        &py("out = []\nfor i in range(4000):\n    try:\n        if i % 1000 == 0:\n            raise ValueError(f\"v{i}\")\n        if i % 1000 == 1:\n            raise KeyError(\"k\")\n        if i % 1000 == 2:\n            raise RuntimeError(\"\")\n        out.append(i % 3)\n    except ValueError as e:\n        out.append(str(e))\n    except LookupError as e:\n        out.append(repr(e))\n    except Exception as e:\n        out.append(type(e).__name__)\nprint(len(out), out[:4], out[1000:1003], sum(x for x in out if isinstance(x, int)))\n"),
        &["4000 ['v0', \"KeyError('k')\", 'RuntimeError', 0] ['v1000', \"KeyError('k')\", 'RuntimeError'] 3987"],
    );
}
