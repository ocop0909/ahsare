//! `ahsare prove` against the interpreter, on programs made up at random: a line reported
//! as proved must hold on every input the interpreter is given, and a function reported as
//! free of errors must not stop with one.
//!
//! The programs are small functions over whole numbers, conditions and a list, with loops,
//! early returns, `else` fallbacks and calls between them. Their `ensures` lines are guessed
//! from what a few runs returned, so most of them hold on the inputs that were seen and many
//! are false in a corner: exactly the lines a prover must not prove.
//!
//! `AHSARE_PROVE_FUZZ=<n>` sets the number of programs (the default keeps the test short),
//! `AHSARE_PROVE_FUZZ_SEED=<n>` the seed.

use crate::contracts::{written, written_call, Hunt, Outcome};
use crate::desugar::PRE_FN_PREFIX;
use crate::interpreter::AhsareInterpreter;
use crate::prove_report::{prove_source, ProveOptions};
use crate::Value;

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    fn chance(&mut self, of: usize) -> bool {
        self.below(of) == 0
    }
    fn pick<'a>(&mut self, items: &[&'a str]) -> &'a str {
        items[self.below(items.len())]
    }
}

/// What one made-up function may read.
struct Scope {
    ints: Vec<String>,
    bools: Vec<String>,
    list: Option<String>,
    /// Earlier functions, with the number of whole-number parameters they take.
    callees: Vec<(String, usize)>,
}

fn int_expr(rng: &mut Rng, sc: &Scope, depth: u32) -> String {
    if depth == 0 || rng.chance(3) {
        return match rng.below(4) {
            0 => format!("{}", rng.below(8) as i64 - 2),
            _ => sc.ints[rng.below(sc.ints.len())].clone(),
        };
    }
    let a = int_expr(rng, sc, depth - 1);
    let b = int_expr(rng, sc, depth - 1);
    match rng.below(16) {
        0 | 1 => format!("({a} + {b})"),
        2 | 3 => format!("({a} - {b})"),
        4 => format!("({a} * {})", rng.below(5) as i64 - 1),
        5 => format!("({a} * {b})"),
        6 => format!("({a} / {})", [2, 3, -2, 7, 1, -1][rng.below(6)]),
        7 => format!("({a} % {})", [2, 3, -3, 5][rng.below(4)]),
        8 => format!("({a} / {b})"),
        9 => format!("({a} % {b})"),
        10 => format!("abs({a})"),
        11 => format!("min({a}, {b})"),
        12 => format!("max({a}, {b})"),
        13 => match &sc.list {
            Some(xs) if rng.chance(2) => format!("len({xs})"),
            Some(xs) => format!("{xs}[{a}]"),
            None => format!("(-{a})"),
        },
        14 => {
            let c = bool_expr(rng, sc, depth - 1);
            format!("({a} if {c} else {b})")
        }
        _ => match sc.callees.len() {
            0 => format!("({a} else {b})"),
            n => {
                let (name, arity) = &sc.callees[rng.below(n)];
                let args: Vec<String> = (0..*arity).map(|_| int_expr(rng, sc, 0)).collect();
                format!("{name}({})", args.join(", "))
            }
        },
    }
}

fn bool_expr(rng: &mut Rng, sc: &Scope, depth: u32) -> String {
    if depth > 0 && rng.chance(4) {
        let a = bool_expr(rng, sc, depth - 1);
        let b = bool_expr(rng, sc, depth - 1);
        return match rng.below(3) {
            0 => format!("({a} and {b})"),
            1 => format!("({a} or {b})"),
            _ => format!("(not {a})"),
        };
    }
    if !sc.bools.is_empty() && rng.chance(6) {
        return sc.bools[rng.below(sc.bools.len())].clone();
    }
    let a = int_expr(rng, sc, depth.min(1));
    let b = int_expr(rng, sc, depth.min(1));
    let op = rng.pick(&["<", "<=", "==", "!=", ">", ">="]);
    format!("{a} {op} {b}")
}

fn block(
    rng: &mut Rng,
    sc: &mut Scope,
    depth: u32,
    indent: usize,
    out: &mut String,
    loops: &mut u32,
) {
    let pad = "    ".repeat(indent);
    let count = 1 + rng.below(3);
    for _ in 0..count {
        match rng.below(12) {
            0..=3 => {
                let target = sc.ints[rng.below(sc.ints.len())].clone();
                let e = int_expr(rng, sc, 2);
                let op = rng.pick(&["=", "=", "+=", "-="]);
                out.push_str(&format!("{pad}{target} {op} {e}\n"));
            }
            4 | 5 if depth > 0 => {
                let c = bool_expr(rng, sc, 1);
                out.push_str(&format!("{pad}if {c}:\n"));
                block(rng, sc, depth - 1, indent + 1, out, loops);
                if rng.chance(2) {
                    out.push_str(&format!("{pad}else:\n"));
                    block(rng, sc, depth - 1, indent + 1, out, loops);
                }
            }
            6 if depth > 0 && *loops < 2 => {
                *loops += 1;
                let i = format!("i{loops}");
                let bound = int_expr(rng, sc, 1);
                out.push_str(&format!("{pad}for {i} in 0..min({bound}, 6):\n"));
                sc.ints.push(i);
                block(rng, sc, depth - 1, indent + 1, out, loops);
                sc.ints.pop();
            }
            7 if depth > 0 && *loops < 2 => {
                *loops += 1;
                let k = format!("k{loops}");
                let bound = int_expr(rng, sc, 1);
                out.push_str(&format!(
                    "{pad}{k} = 0\n{pad}while {k} < {bound} and {k} < 7:\n"
                ));
                sc.ints.push(k.clone());
                if rng.chance(3) {
                    out.push_str(&format!("{pad}    invariant {k} >= 0\n"));
                }
                if rng.chance(3) {
                    let c = bool_expr(rng, sc, 1);
                    out.push_str(&format!("{pad}    invariant {c}\n"));
                }
                if let (Some(xs), true) = (&sc.list, rng.chance(3)) {
                    let c = every_element(rng, xs, &sc.ints);
                    out.push_str(&format!("{pad}    invariant {c}\n"));
                }
                if rng.chance(3) {
                    out.push_str(&format!("{pad}    decreases 7 - {k}\n"));
                }
                block(rng, sc, depth - 1, indent + 1, out, loops);
                let step = rng.pick(&["1", "1", "1", "2"]);
                if rng.chance(8) {
                    let c = bool_expr(rng, sc, 1);
                    out.push_str(&format!("{pad}    if {c}: break\n"));
                }
                out.push_str(&format!("{pad}    {k} += {step}\n"));
                sc.ints.pop();
            }
            8 => {
                if let Some(xs) = sc.list.clone() {
                    let i = int_expr(rng, sc, 1);
                    let e = int_expr(rng, sc, 1);
                    match rng.below(7) {
                        0 | 1 => out.push_str(&format!("{pad}{xs}.push({e})\n")),
                        2 | 3 => out.push_str(&format!("{pad}{xs}[{i}] = {e}\n")),
                        // Moves that keep the elements: two neighbours swapped, the list
                        // sorted, the last one taken off and put back.
                        4 => {
                            let t = format!("t{}", sc.ints.len());
                            out.push_str(&format!(
                                "{pad}if {i} >= 0 and {i} < len({xs}) - 1:\n\
                                 {pad}    {t} = {xs}[{i}]\n\
                                 {pad}    {xs}[{i}] = {xs}[{i} + 1]\n\
                                 {pad}    {xs}[{i} + 1] = {t}\n"
                            ));
                        }
                        5 => out.push_str(&format!("{pad}{xs}.sort()\n")),
                        _ => out.push_str(&format!(
                            "{pad}if len({xs}) > 0:\n{pad}    {xs}.push({xs}.pop())\n"
                        )),
                    }
                } else {
                    let target = sc.ints[rng.below(sc.ints.len())].clone();
                    let e = int_expr(rng, sc, 2);
                    out.push_str(&format!("{pad}{target} = {e}\n"));
                }
            }
            9 if indent > 1 => {
                let e = int_expr(rng, sc, 1);
                out.push_str(&format!("{pad}return {e}\n"));
            }
            11 if depth > 0 && *loops < 2 && sc.list.is_some() => {
                // A walk over the list that may leave early: what it says of the elements
                // it passed is found without a line, or not at all.
                *loops += 1;
                let xs = sc.list.clone().unwrap_or_default();
                let v = format!("v{loops}");
                out.push_str(&format!("{pad}for {v} in {xs}:\n"));
                sc.ints.push(v.clone());
                if rng.chance(4) {
                    let c = bool_expr(rng, sc, 1);
                    out.push_str(&format!("{pad}    if {c}: continue\n"));
                }
                let n = sc.ints[rng.below(sc.ints.len())].clone();
                let op = rng.pick(&["<", "<=", ">", "==", "!="]);
                let leave = if indent > 0 && rng.chance(2) {
                    let e = int_expr(rng, sc, 1);
                    format!("return {e}")
                } else {
                    "break".to_string()
                };
                out.push_str(&format!(
                    "{pad}    if {v} {op} {n}:\n{pad}        {leave}\n"
                ));
                if rng.chance(3) {
                    let target = sc.ints[rng.below(sc.ints.len())].clone();
                    if target != v {
                        out.push_str(&format!("{pad}    {target} += 1\n"));
                    }
                }
                sc.ints.pop();
            }
            10 if depth > 0 && *loops < 2 => {
                // A list built here: what the loop pushes, what is said of every element
                // of it on the way, and a read of it afterwards.
                *loops += 1;
                let (ys, b) = (format!("ys{loops}"), format!("b{loops}"));
                let bound = int_expr(rng, sc, 1);
                out.push_str(&format!(
                    "{pad}{ys} = []\n{pad}for {b} in 0..min({bound}, 6):\n"
                ));
                sc.ints.push(b.clone());
                if rng.chance(2) {
                    out.push_str(&format!("{pad}    invariant len({ys}) == {b}\n"));
                }
                if rng.chance(2) {
                    let c = match rng.below(5) {
                        0 => format!("all([{ys}[j] == 2 * j for j in 0..len({ys})])"),
                        1 => format!("len({ys}) == 0 or {ys}[len({ys}) - 1] <= {b}"),
                        _ => every_element(rng, &ys, &sc.ints),
                    };
                    out.push_str(&format!("{pad}    invariant {c}\n"));
                }
                if rng.chance(3) {
                    out.push_str(&format!("{pad}    invariant {ys} == {ys}.sorted\n"));
                }
                let pushed = match rng.below(8) {
                    0 | 1 => format!("2 * {b}"),
                    2 => format!("{b} + 1"),
                    3 => "\"s\"".to_string(),
                    4 => "0 - 1".to_string(),
                    _ => int_expr(rng, sc, 1),
                };
                out.push_str(&format!("{pad}    {ys}.push({pushed})\n"));
                match rng.below(8) {
                    0 => out.push_str(&format!("{pad}    if len({ys}) > 2: {ys}.pop()\n")),
                    1 => {
                        let e = int_expr(rng, sc, 1);
                        out.push_str(&format!("{pad}    {ys}[0] = {e}\n"));
                    }
                    2 => {
                        let e = int_expr(rng, sc, 1);
                        out.push_str(&format!("{pad}    if {b} == 3: {ys}.push({e})\n"));
                    }
                    _ => {}
                }
                sc.ints.pop();
                let target = sc.ints[rng.below(sc.ints.len())].clone();
                match rng.below(4) {
                    0 => out.push_str(&format!("{pad}{target} = len({ys})\n")),
                    1 => out.push_str(&format!(
                        "{pad}if len({ys}) > 2:\n{pad}    {target} = {ys}[1] - {ys}[len({ys}) - 1]\n"
                    )),
                    2 => {
                        let e = int_expr(rng, sc, 1);
                        out.push_str(&format!("{pad}{target} = {ys}[{e}]\n"));
                    }
                    _ => out.push_str(&format!(
                        "{pad}if len({ys}) > 1:\n{pad}    {target} = {ys}[0] + 1\n"
                    )),
                }
            }
            _ => {
                let target = sc.ints[rng.below(sc.ints.len())].clone();
                let e = int_expr(rng, sc, 1);
                out.push_str(&format!("{pad}{target} = {e}\n"));
            }
        }
    }
}

struct Made {
    name: String,
    /// `(name, kind)`: kind is `Int`, `Bool` or `List[Int]`.
    params: Vec<(String, &'static str)>,
    requires: Vec<String>,
    body: String,
    ensures: Vec<String>,
}

impl Made {
    fn source(&self) -> String {
        let params: Vec<String> = self
            .params
            .iter()
            .map(|(n, k)| format!("{n}: {k}"))
            .collect();
        let mut s = format!("fn {}({}) -> Int:\n", self.name, params.join(", "));
        for r in &self.requires {
            s.push_str(&format!("    requires {r}\n"));
        }
        for e in &self.ensures {
            s.push_str(&format!("    ensures {e}\n"));
        }
        s.push_str(&self.body);
        s
    }
}

fn make_fn(rng: &mut Rng, index: usize, callees: &[(String, usize)]) -> Made {
    let name = format!("f{index}");
    let mut params: Vec<(String, &'static str)> = Vec::new();
    let n_ints = 1 + rng.below(3);
    for i in 0..n_ints {
        params.push((["x", "y", "z"][i].to_string(), "Int"));
    }
    let has_list = rng.chance(3);
    if has_list {
        params.push(("xs".to_string(), "List[Int]"));
    }
    let has_bool = rng.chance(5);
    if has_bool {
        params.push(("flag".to_string(), "Bool"));
    }
    let mut sc = Scope {
        ints: params
            .iter()
            .filter(|p| p.1 == "Int")
            .map(|p| p.0.clone())
            .collect(),
        bools: if has_bool {
            vec!["flag".to_string()]
        } else {
            Vec::new()
        },
        list: has_list.then(|| "xs".to_string()),
        // A function with a list is called by none: the callers pass whole numbers only.
        callees: callees.to_vec(),
    };
    let mut requires = Vec::new();
    if has_list && rng.chance(3) {
        requires.push(every_element(rng, "xs", &sc.ints));
    }
    for _ in 0..rng.below(3) {
        requires.push(match rng.below(5) {
            0 if has_list => "len(xs) > 0".to_string(),
            1 if has_list => "x >= 0 and x < len(xs)".to_string(),
            2 => format!("x >= {}", rng.below(4) as i64 - 1),
            3 => "x > -1000000 and x < 1000000".to_string(),
            _ => bool_expr(rng, &sc, 1),
        });
    }
    let mut body = String::new();
    body.push_str("    a = 0\n    b = 1\n");
    sc.ints.push("a".to_string());
    sc.ints.push("b".to_string());
    let mut loops = 0;
    block(rng, &mut sc, 2, 1, &mut body, &mut loops);
    let ret = int_expr(rng, &sc, 2);
    body.push_str(&format!("    return {ret}\n"));
    Made {
        name,
        params,
        requires,
        body,
        ensures: Vec::new(),
    }
}

/// A statement about every element of the list `xs`: some hold for many lists, some for
/// few, some cannot be read for every list (an index one past the end).
fn every_element(rng: &mut Rng, xs: &str, ints: &[String]) -> String {
    let n = if ints.is_empty() {
        "0".to_string()
    } else {
        ints[rng.below(ints.len())].clone()
    };
    let op = rng.pick(&["<=", ">=", "!=", "<", "=="]);
    match rng.below(12) {
        9 => format!("any([v {op} {n} for v in {xs}])"),
        10 => format!("not any([{xs}[j] {op} {n} for j in 0..len({xs})])"),
        11 => format!("any([{xs}[j] {op} j for j in {n}..len({xs})])"),
        0 => format!("all([v {op} {n} for v in {xs}])"),
        1 => format!("all([v >= 0 for v in {xs}])"),
        2 => format!("{xs} == {xs}.sorted"),
        3 => format!("all([{xs}[j] {op} {n} for j in 0..len({xs})])"),
        4 => format!("all([{xs}[j] <= {xs}[j + 1] for j in 0..len({xs}) - 1])"),
        5 => format!("all([{xs}[j] {op} j for j in 0..min({n}, len({xs}))])"),
        6 => format!("all([{xs}[j] {op} 0 for j in {n}..len({xs})])"),
        7 => format!("not all([v {op} {n} for v in {xs}])"),
        _ => format!("all([{xs}[j + 1] >= {xs}[j] for j in 0..len({xs})])"),
    }
}

const EDGES: &[i64] = &[
    0,
    1,
    -1,
    2,
    -2,
    3,
    5,
    7,
    -7,
    10,
    100,
    -100,
    1000,
    65536,
    1 << 31,
    -(1 << 31),
    (1 << 31) - 1,
    1 << 62,
    -(1 << 62),
    i64::MAX,
    i64::MIN,
    i64::MAX - 1,
    i64::MIN + 1,
    999_999,
    -999_999,
];

fn int_value(rng: &mut Rng, wild: bool) -> i64 {
    match rng.below(if wild { 6 } else { 3 }) {
        0 | 1 => rng.below(13) as i64 - 4,
        2 => rng.below(2001) as i64 - 1000,
        3 | 4 => EDGES[rng.below(EDGES.len())],
        _ => rng.next() as i64,
    }
}

fn args_for(rng: &mut Rng, f: &Made, wild: bool) -> Vec<Value> {
    f.params
        .iter()
        .map(|(_, kind)| match *kind {
            "Int" => Value::Int(int_value(rng, wild)),
            "Bool" => Value::Bool(rng.chance(2)),
            _ => {
                let n = rng.below(6);
                let mut items: Vec<i64> = (0..n).map(|_| int_value(rng, wild)).collect();
                match rng.below(4) {
                    0 => items.sort_unstable(),
                    1 => items.iter_mut().for_each(|v| *v = (*v).rem_euclid(5)),
                    _ => {}
                }
                Value::list(items.into_iter().map(Value::Int).collect())
            }
        })
        .collect()
}

/// Lines about the result that held on every sample (and some that were not tried at all).
fn guess_ensures(rng: &mut Rng, f: &Made, samples: &[(Vec<Value>, i64)]) -> Vec<String> {
    let mut cands: Vec<String> = Vec::new();
    for c in [-1i64, 0, 1, 2, 6] {
        for op in ["<=", ">=", "==", "!="] {
            cands.push(format!("result {op} {c}"));
        }
    }
    for (p, kind) in &f.params {
        match *kind {
            "Int" => {
                for op in ["<=", ">=", "==", "<", ">"] {
                    cands.push(format!("result {op} {p}"));
                    cands.push(format!("result {op} {p} + 1"));
                    cands.push(format!("result {op} abs({p})"));
                    cands.push(format!("result {op} -{p}"));
                }
                cands.push(format!("result == {p} * 2"));
                cands.push(format!("result - {p} <= 6 and {p} - result <= 6"));
            }
            "Bool" => {
                cands.push(format!("{p} or result >= 0"));
                cands.push(format!("(not {p}) or result <= 1"));
            }
            _ => {
                cands.push(format!("result <= len({p})"));
                cands.push(format!("result >= 0 and result < len({p})"));
                cands.push(format!("len({p}) == old(len({p}))"));
                cands.push(format!("len({p}) >= old(len({p}))"));
                cands.push(format!("result == 0 or len({p}) > 0"));
                for op in ["<=", ">=", "!=", "<"] {
                    cands.push(format!("all([v {op} result for v in {p}])"));
                    cands.push(format!("not all([v {op} result for v in {p}])"));
                    cands.push(format!("all([{p}[j] {op} 3 for j in 0..len({p})])"));
                }
                cands.push(format!("{p} == {p}.sorted"));
                cands.push(format!("result == 0 or {p} == {p}.sorted"));
                cands.push(format!("{p}.sorted == old({p}).sorted"));
                cands.push(format!("{p}.sorted == old({p}).sorted"));
                cands.push(format!("result != 0 or {p}.sorted == old({p}).sorted"));
                cands.push(format!(
                    "all([{p}[j] <= {p}[j + 1] for j in 0..len({p}) - 1])"
                ));
                cands.push(format!("all([{p}[j] <= {p}[j + 1] for j in 0..len({p})])"));
                cands.push(format!("all([{p}[j - 1] != result for j in 0..len({p})])"));
                cands.push(format!("all([v == 0 for v in {p}]) or result != 0"));
                cands.push(format!(
                    "all([all([{p}[i] <= {p}[j] for j in i..len({p})]) for i in 0..len({p})])"
                ));
            }
        }
    }
    cands.push("result % 2 == 0".to_string());
    cands.push("result * result >= result".to_string());
    let int_of = |args: &[Value], name: &str| -> Option<i64> {
        f.params
            .iter()
            .position(|(n, _)| n == name)
            .and_then(|i| match &args[i] {
                Value::Int(v) => Some(*v),
                _ => None,
            })
    };
    // A cheap reading of the simplest shapes against the samples; the rest are kept or not
    // by chance, so false lines get through on purpose.
    let holds = |cand: &str, args: &[Value], result: i64| -> Option<bool> {
        let parts: Vec<&str> = cand.split(' ').collect();
        if parts.len() != 3 || parts[0] != "result" {
            return None;
        }
        let rhs = match parts[2].parse::<i64>() {
            Ok(c) => c,
            Err(_) => int_of(args, parts[2])?,
        };
        Some(match parts[1] {
            "<=" => result <= rhs,
            ">=" => result >= rhs,
            "==" => result == rhs,
            "!=" => result != rhs,
            "<" => result < rhs,
            ">" => result > rhs,
            _ => return None,
        })
    };
    let mut chosen = Vec::new();
    for _ in 0..40 {
        if chosen.len() >= 2 {
            break;
        }
        let c = cands[rng.below(cands.len())].clone();
        let verdict = samples
            .iter()
            .map(|(args, r)| holds(&c, args, *r))
            .try_fold(true, |all, v| v.map(|v| all && v));
        let take = match verdict {
            Some(true) => true,
            Some(false) => rng.chance(12),
            None => rng.chance(4),
        };
        if take && !chosen.contains(&c) {
            chosen.push(c);
        }
    }
    chosen
}

fn start(source: &str) -> Option<AhsareInterpreter> {
    crate::desugar::set_contracts_checked(true);
    let mut interp = AhsareInterpreter::from_source_keeping_output(source).ok()?;
    interp.clear_logs();
    Some(interp)
}

/// A random program: two or three functions with guessed `ensures` lines, and its source.
fn make_program(rng: &mut Rng) -> Option<(Vec<Made>, String)> {
    // Two or three functions; a later one may call an earlier one.
    let count = 2 + rng.below(2);
    let mut fns: Vec<Made> = Vec::new();
    for i in 0..count {
        let callees: Vec<(String, usize)> = fns
            .iter()
            .filter(|f| f.params.iter().all(|p| p.1 == "Int"))
            .map(|f| (f.name.clone(), f.params.len()))
            .collect();
        fns.push(make_fn(rng, i, &callees));
    }
    // Guess the `ensures` lines from a few runs of the program without them.
    let plain: String = fns.iter().map(Made::source).collect::<Vec<_>>().join("\n");
    let mut interp = start(&plain)?;
    let running = interp.program().clone();
    let mut guesses: Vec<Vec<String>> = Vec::new();
    for f in &fns {
        let has_pre = running
            .functions
            .iter()
            .any(|p| p.name.strip_prefix(PRE_FN_PREFIX) == Some(f.name.as_str()));
        let mut samples = Vec::new();
        for _ in 0..40 {
            let args = args_for(rng, f, false);
            let mut hunt = Hunt::new(&mut interp, &f.name, has_pre, 20_000);
            if !hunt.allowed(&args) {
                continue;
            }
            if let Ok(Value::Int(r)) = hunt.run_plain(&args) {
                samples.push((args, r));
            }
        }
        guesses.push(guess_ensures(rng, f, &samples));
    }
    for (f, g) in fns.iter_mut().zip(guesses) {
        f.ensures = g;
    }
    let source: String = fns.iter().map(Made::source).collect::<Vec<_>>().join("\n");
    Some((fns, source))
}

#[test]
fn proved_lines_hold_on_every_input_tried() {
    let programs: usize = std::env::var("AHSARE_PROVE_FUZZ")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(if cfg!(debug_assertions) { 60 } else { 150 });
    let seed: u64 = std::env::var("AHSARE_PROVE_FUZZ_SEED")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0x5EED_0001);
    let mut rng = Rng(seed | 1);
    let (mut proved, mut failed, mut open, mut no_error, mut skipped) = (0, 0, 0, 0, 0);
    // Lines about every element (`all([..])`, `xs == xs.sorted`): written, and proved.
    let (mut every, mut every_proved) = (0, 0);
    let (mut same, mut same_proved) = (0, 0);
    let mut ends = 0;
    for round in 0..programs {
        let Some((fns, source)) = make_program(&mut rng) else {
            skipped += 1;
            continue;
        };
        let mut opts = ProveOptions::default();
        opts.test.calls = 30;
        opts.test.steps = 20_000;
        let began = std::time::Instant::now();
        let report = prove_source(&source, &opts);
        if began.elapsed().as_secs_f64() > 1.0 {
            eprintln!(
                "round {round}: `prove` took {:.1} s on\n{source}",
                began.elapsed().as_secs_f64()
            );
        }
        if report.error.is_some() {
            skipped += 1;
            continue;
        }
        let Some(mut interp) = start(&source) else {
            skipped += 1;
            continue;
        };
        let running = interp.program().clone();
        for pf in &report.functions {
            match pf.status {
                "proved" => proved += 1,
                "failed" => failed += 1,
                _ => open += 1,
            }
            if pf.no_error {
                no_error += 1;
            }
            ends += pf.loops_end.len();
            for l in &pf.lines {
                if l.text.contains("all([")
                    || l.text.contains("any([")
                    || l.text.contains(".sorted")
                {
                    every += 1;
                    if l.status == "proved" {
                        every_proved += 1;
                    }
                }
                if l.text.contains(".sorted == old(") {
                    same += 1;
                    if l.status == "proved" {
                        same_proved += 1;
                    }
                }
            }
            let Some(f) = fns.iter().find(|f| f.name == pf.name) else {
                continue;
            };
            let proved_lines: Vec<usize> = pf
                .lines
                .iter()
                .filter(|l| l.status == "proved")
                .map(|l| l.line)
                .collect();
            if proved_lines.is_empty() && !pf.no_error {
                continue;
            }
            let has_pre = running
                .functions
                .iter()
                .any(|p| p.name.strip_prefix(PRE_FN_PREFIX) == Some(f.name.as_str()));
            for _ in 0..400 {
                let args = args_for(&mut rng, f, true);
                let mut hunt = Hunt::new(&mut interp, &f.name, has_pre, 20_000);
                if !hunt.allowed(&args) {
                    continue;
                }
                match hunt.call(&args) {
                    Outcome::Broke {
                        kind,
                        message,
                        line,
                    } => {
                        // Which line broke: the message names it as `(line N)`.
                        let named = proved_lines
                            .iter()
                            .any(|l| message.contains(&format!("(line {l})")));
                        let wrong = match kind {
                            "guarantee" | "loop" => named,
                            _ => pf.no_error,
                        };
                        assert!(
                            !wrong,
                            "round {round} (seed {seed}): `prove` claims what the run refutes.\n\
                             function {} with {:?}: {kind}: {message} (line {line:?})\n\
                             report: {}\nprogram:\n{source}",
                            f.name,
                            args,
                            report.to_text()
                        );
                    }
                    Outcome::TooSlow(message) => {
                        // Every `while` loop shown to end: the call cannot run out of steps
                        // (the other loops run at most a few passes, and nothing recurses).
                        let whiles = f.body.matches("while ").count();
                        assert!(
                            !(whiles > 0
                                && pf.loops_end.len() == whiles
                                && message.starts_with(crate::error::TEST_BUDGET)),
                            "round {round} (seed {seed}): `prove` says every loop ends.\n\
                             function {} with {:?}: {message}\nreport: {}\nprogram:\n{source}",
                            f.name,
                            args,
                            report.to_text()
                        );
                        assert!(
                            !(pf.no_error && pf.in_range && message.contains("verflow")),
                            "round {round} (seed {seed}): `prove` says no number leaves 64 bits.\n\
                             function {} with {:?}: {message}\nprogram:\n{source}",
                            f.name,
                            args
                        );
                    }
                    Outcome::Fine | Outcome::Raised => {}
                }
            }
        }
    }
    eprintln!(
        "prove fuzz: {programs} programs ({skipped} skipped): {proved} functions proved, {failed} failed, {open} open, {no_error} free of errors; lines about every element: {every} written, {every_proved} proved; \
         same-elements lines: {same} written, {same_proved} proved; {ends} `while` loops shown to end without a line"
    );
    assert!(
        skipped * 2 < programs.max(1),
        "too many programs did not start"
    );
}

/// What a run printed and how it ended.
fn outcome(source: &str, proved_skipped: bool) -> (Vec<String>, Option<String>) {
    crate::desugar::set_contracts_checked(true);
    crate::desugar::set_proved_skipped(proved_skipped);
    crate::desugar::set_steps_counted(true);
    crate::stdlib::set_fuel(300_000);
    let run = crate::run_source(source);
    crate::stdlib::set_fuel(u64::MAX);
    crate::desugar::set_steps_counted(false);
    crate::desugar::set_proved_skipped(false);
    (run.stdout, run.error.map(|e| e.to_string()))
}

/// A program runs the same with the checks of its proved lines left out: random functions
/// called from a script with made-up arguments, once with every check and once without the
/// proved ones.
#[test]
fn leaving_out_proved_checks_changes_nothing() {
    let programs: usize = std::env::var("AHSARE_PROVE_FUZZ")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(if cfg!(debug_assertions) { 15 } else { 40 });
    let seed: u64 = std::env::var("AHSARE_PROVE_FUZZ_SEED")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0x5EED_0002);
    let mut rng = Rng(seed | 1);
    let (mut runs, mut with_proofs, mut too_long, mut two_bodies) = (0, 0, 0, 0);
    for round in 0..programs {
        let Some((fns, source)) = make_program(&mut rng) else {
            continue;
        };
        for _ in 0..4 {
            // Every other script passes its arguments through an untyped function, so the
            // program is not shown to pass the declared kinds and each function with proved
            // lines runs with an entry test and two bodies (docs/DESIGN_V37.md).
            let untyped = rng.chance(2);
            let mut script = String::from(if untyped {
                "fn via(a):\n    return a\n\n"
            } else {
                ""
            });
            for _ in 0..3 {
                let f = &fns[rng.below(fns.len())];
                let wild = rng.chance(4);
                let args = args_for(&mut rng, f, wild);
                let call = if untyped {
                    let args: Vec<String> = args
                        .iter()
                        .map(|a| format!("via({})", written(a)))
                        .collect();
                    format!("{}({})", f.name, args.join(", "))
                } else {
                    written_call(&f.name, &args)
                };
                match rng.below(3) {
                    0 => script.push_str(&format!("print({call})\n")),
                    1 => script.push_str(&format!("print(({call}) else -7)\n")),
                    _ => script.push_str(&format!("v{} = {call}\n", rng.below(3))),
                }
            }
            let whole = format!("{source}\n{script}");
            let checked = outcome(&whole, false);
            let skipped = outcome(&whole, true);
            let budget = |o: &(Vec<String>, Option<String>)| {
                o.1.as_deref()
                    .is_some_and(|e| e.contains(crate::error::TEST_BUDGET))
            };
            if budget(&checked) || budget(&skipped) {
                too_long += 1;
                continue;
            }
            runs += 1;
            assert!(
                checked == skipped,
                "round {round} (seed {seed}): leaving out the proved checks changed the run.\n\
                 with every check: {checked:?}\nwithout the proved ones: {skipped:?}\nprogram:\n{whole}"
            );
            crate::desugar::set_marks_kept(true);
            let marked = crate::lexer::lex(&whole).and_then(|t| crate::parser::parse(&t));
            crate::desugar::set_marks_kept(false);
            if let Ok(marked) = marked {
                let lines = crate::prove_report::proved_lines(&marked);
                if !lines.ensures.is_empty()
                    || !lines.requires.is_empty()
                    || !lines.loops.is_empty()
                {
                    with_proofs += 1;
                }
                if !lines.guards.is_empty() {
                    two_bodies += 1;
                }
            }
        }
    }
    eprintln!(
        "skip fuzz: {runs} runs compared ({too_long} too long), {with_proofs} of them with a check left out, {two_bodies} with two bodies"
    );
}

/// `ahsare prove --faults` on random programs: every planted fault is counted once, as
/// noticed or not, and a call that is said to tell a changed body from the original gives,
/// run on the original program, the result the report says the original gives.
#[test]
fn planted_faults_are_told_truthfully() {
    let programs: usize = std::env::var("AHSARE_PROVE_FUZZ")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(if cfg!(debug_assertions) { 15 } else { 40 });
    let seed: u64 = std::env::var("AHSARE_PROVE_FUZZ_SEED")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0x5EED_0003);
    let mut rng = Rng(seed | 1);
    let opts = ProveOptions {
        faults: true,
        ..ProveOptions::default()
    };
    let (mut planted, mut noticed, mut shown, mut silent, mut untried) = (0, 0, 0, 0, 0);
    let (mut written, mut closed) = (0, 0);
    for round in 0..programs {
        let Some((_, source)) = make_program(&mut rng) else {
            continue;
        };
        let report = prove_source(&source, &opts);
        // The `example` lines the report names: written into the text, each of them holds
        // for the program as written, and no fault is left that an added line was for.
        let (fixed, added) = crate::with_example_lines(&source, &report);
        if !added.is_empty() {
            written += added.len();
            let again = prove_source(&fixed, &opts);
            assert!(
                again.error.is_none(),
                "round {round} (seed {seed}): {:?}\nprogram:\n{fixed}",
                again.error
            );
            for e in &again.examples {
                assert!(
                    e.ok || !added.iter().any(|(_, a)| *a == e.text),
                    "round {round} (seed {seed}): the added line `{}` does not hold\nprogram:\n{fixed}",
                    e.text
                );
            }
            for f in &again.functions {
                let was = report.functions.iter().find(|g| g.name == f.name);
                if let (Some(now), Some(Some(then))) = (&f.faults, was.map(|g| &g.faults)) {
                    assert_eq!(now.planted, then.planted, "round {round} (seed {seed})");
                    assert!(
                        now.noticed >= then.noticed,
                        "round {round} (seed {seed}): an added line took a proof away\n{fixed}"
                    );
                    closed += now.by_example.saturating_sub(then.by_example);
                }
            }
        }
        for f in &report.functions {
            let Some(faults) = &f.faults else {
                assert!(
                    f.status != "proved" || f.no_input,
                    "round {round} (seed {seed}): {source}"
                );
                continue;
            };
            assert_eq!(f.status, "proved");
            assert_eq!(
                faults.planted,
                faults.noticed + faults.by_example + faults.unnoticed.len(),
                "round {round} (seed {seed}): {faults:?}\nprogram:\n{source}"
            );
            planted += faults.planted;
            noticed += faults.noticed;
            for u in &faults.unnoticed {
                let Some(witness) = &u.witness else {
                    silent += 1;
                    untried += usize::from(!u.tried);
                    continue;
                };
                shown += 1;
                let Some((call, rest)) = witness
                    .strip_prefix("then ")
                    .and_then(|w| w.split_once(" returns "))
                else {
                    continue;
                };
                let Some((is, was)) = rest.split_once(", not ") else {
                    continue;
                };
                assert_ne!(is, was, "round {round} (seed {seed}): {witness}");
                let (printed, error) = outcome(&format!("{source}\nprint({call})\n"), false);
                assert!(
                    error.is_none() && printed.last().map(String::as_str) == Some(was),
                    "round {round} (seed {seed}): the report says `{witness}` of `{}` (line {}, {}), \
                     but the program prints {printed:?} and ends with {error:?}.\nprogram:\n{source}",
                    f.name, u.line, u.what
                );
            }
        }
    }
    eprintln!(
        "fault fuzz: {planted} faults planted, {noticed} noticed by a line, {shown} shown by a call, {silent} with no call ({untried} of them not tried); {written} `example` lines written back, {closed} faults noticed by them"
    );
}

#[test]
fn nonreturning_call_does_not_discard_enclosing_guard() {
    let source = r#"
fn no_return(n: Int) -> Int:
    raise "halt"

fn guarded_test(x: Int) -> Int:
    ensures result == 8
    return no_return(x) if x > 0 else 7
"#;
    let report = prove_source(source, &ProveOptions::default());
    assert!(report.error.is_none());
    let function = report
        .functions
        .iter()
        .find(|f| f.name == "guarded_test")
        .unwrap();
    // x = 0 still reaches the else branch, which violates the contract.
    assert_ne!(function.status, "proved");
}
