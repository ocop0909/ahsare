//! `ahsare prove` on made-up functions over texts: what it proves about lengths, positions,
//! slices and joined texts must hold on every input the interpreter is given, a function it
//! calls free of errors must not stop with one, and a program runs the same with the checks
//! of its proved lines left out, also when a text parameter is given another kind of value.
//!
//! `AHSARE_PROVE_FUZZ=<n>` sets the number of programs, `AHSARE_PROVE_FUZZ_SEED=<n>` the seed.

use crate::contracts::{written_call, Hunt, Outcome};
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
}

const LITERALS: &[&str] = &["\"\"", "\"a\"", "\"ab\"", "\"é\"", "\" x \"", "\"hello\""];

/// A text expression over the texts `texts` and the whole numbers `ints`.
fn text_expr(rng: &mut Rng, texts: &[String], ints: &[String], depth: u32) -> String {
    let leaf = |rng: &mut Rng| -> String {
        if rng.chance(4) {
            LITERALS[rng.below(LITERALS.len())].to_string()
        } else {
            texts[rng.below(texts.len())].clone()
        }
    };
    if depth == 0 || rng.chance(3) {
        return leaf(rng);
    }
    let a = text_expr(rng, texts, ints, depth - 1);
    match rng.below(9) {
        0 | 1 => format!("({a} + {})", text_expr(rng, texts, ints, depth - 1)),
        2 => format!("{}[{}]", leaf(rng), int_expr(rng, texts, ints, 1)),
        3 => format!(
            "{}[{}..{}]",
            leaf(rng),
            int_expr(rng, texts, ints, 1),
            int_expr(rng, texts, ints, 1)
        ),
        4 => format!("{}.upper()", leaf(rng)),
        5 => format!("{}.trim()", leaf(rng)),
        6 => format!("\"<{{{}}}>\"", ints[rng.below(ints.len())]),
        7 => format!("reversed({})", leaf(rng)),
        8 => {
            let sep = LITERALS[rng.below(LITERALS.len())];
            match rng.below(3) {
                0 => format!("{sep}.join({}.chars)", leaf(rng)),
                1 => format!("{sep}.join(sorted({}))", leaf(rng)),
                _ => format!("{sep}.join({}.split())", leaf(rng)),
            }
        }
        _ => a,
    }
}

fn int_expr(rng: &mut Rng, texts: &[String], ints: &[String], depth: u32) -> String {
    if depth == 0 || rng.chance(3) {
        return match rng.below(5) {
            0 => format!("{}", rng.below(6) as i64 - 2),
            1 | 2 => format!("len({})", texts[rng.below(texts.len())]),
            _ => ints[rng.below(ints.len())].clone(),
        };
    }
    let a = int_expr(rng, texts, ints, depth - 1);
    match rng.below(8) {
        0 => format!("({a} + {})", int_expr(rng, texts, ints, depth - 1)),
        1 => format!("({a} - {})", int_expr(rng, texts, ints, depth - 1)),
        2 => format!("len({})", text_expr(rng, texts, ints, depth - 1)),
        3 => format!(
            "{}.find({})",
            texts[rng.below(texts.len())],
            text_expr(rng, texts, ints, 0)
        ),
        4 => {
            let x = &texts[rng.below(texts.len())];
            match rng.below(5) {
                0 => format!("{x}.count({})", text_expr(rng, texts, ints, 0)),
                1 => format!("len({x}.split())"),
                2 => format!("len({x}.lines())"),
                3 => format!("len({x}.split({}))", text_expr(rng, texts, ints, 0)),
                _ => format!("len(sorted({x}))"),
            }
        }
        _ => a,
    }
}

/// One made-up function `name(s: Str, t: Str, n: Int) -> Int` and its body.
fn make_fn(rng: &mut Rng, name: &str) -> (String, String) {
    let mut texts = vec!["s".to_string(), "t".to_string()];
    let mut ints = vec!["n".to_string(), "k".to_string()];
    let mut body = String::from("    k = 0\n");
    for step in 0..2 + rng.below(4) {
        match rng.below(10) {
            0 | 1 => {
                let u = format!("u{step}");
                body.push_str(&format!("    {u} = {}\n", text_expr(rng, &texts, &ints, 2)));
                texts.push(u);
            }
            2 => body.push_str(&format!("    k = {}\n", int_expr(rng, &texts, &ints, 2))),
            3 => {
                let x = &texts[rng.below(texts.len())];
                let i = int_expr(rng, &texts, &ints, 1);
                body.push_str(&format!(
                    "    if {i} >= 0 and {i} < len({x}):\n        k = k + len({x}[{i}])\n"
                ));
            }
            4 => {
                let x = texts[rng.below(texts.len())].clone();
                let y = LITERALS[1 + rng.below(LITERALS.len() - 1)];
                body.push_str(&format!(
                    "    for i in 0..len({x}):\n        if {x}[i] == {y}:\n            k = k + 1\n"
                ));
            }
            5 => {
                let x = &texts[rng.below(texts.len())];
                let y = &texts[rng.below(texts.len())];
                body.push_str(&format!("    if {x}.contains({y}):\n        return k\n"));
            }
            6 => {
                let x = &texts[rng.below(texts.len())];
                body.push_str(&format!("    k = k + len({x}.chars)\n"));
            }
            // The pieces of a text: each no longer than the text.
            9 => {
                let x = texts[rng.below(texts.len())].clone();
                let y = LITERALS[rng.below(LITERALS.len())];
                let split = match rng.below(3) {
                    0 => format!("{x}.split()"),
                    1 => format!("{x}.lines()"),
                    _ => format!("{x}.split({y})"),
                };
                body.push_str(&format!(
                    "    for w in {split}:\n        k = k + len(w)\n        if len(w) > 0:\n            k = k + len(w[0])\n"
                ));
                if rng.chance(2) {
                    body.push_str(&format!(
                        "    ps = {split}\n    if len(ps) > 0:\n        k = k + len(ps[len(ps) - 1])\n"
                    ));
                }
            }
            // The characters of a text, walked directly or through `.chars`.
            7 => {
                let x = texts[rng.below(texts.len())].clone();
                let y = LITERALS[1 + rng.below(LITERALS.len() - 1)];
                let walk = if rng.chance(2) {
                    x.clone()
                } else {
                    format!("{x}.chars")
                };
                body.push_str(&format!(
                    "    for ch in {walk}:\n        k = k + len(ch) + len(ch[0])\n        if {y}.contains(ch):\n            k = k - 1\n"
                ));
            }
            _ => {
                let x = texts[rng.below(texts.len())].clone();
                let u = format!("u{step}");
                body.push_str(&format!(
                    "    {u} = \"\"\n    for ch in {x}:\n        {u} = ch.upper() + {u}\n"
                ));
                texts.push(u);
            }
        }
        if rng.chance(5) {
            ints.push(format!("len({})", texts[texts.len() - 1]));
        }
    }
    body.push_str(&format!("    return {}\n", int_expr(rng, &texts, &ints, 2)));
    let lines = [
        "result >= 0",
        "result >= -2",
        "result <= len(s) + len(t) + 8",
        "result <= len(s) + 1",
        "result >= n",
        "result <= n + len(s) + len(t) + 8",
    ];
    let mut head = format!("fn {name}(s: Str, t: Str, n: Int) -> Int:\n");
    if rng.chance(3) {
        head.push_str("    requires n >= 0 and n <= 6\n");
    }
    for _ in 0..rng.below(3) {
        head.push_str(&format!("    ensures {}\n", lines[rng.below(lines.len())]));
    }
    (head, body)
}

const TEXTS: &[&str] = &[
    "", "a", "b", "ab", "ba", "é", "ß", " x ", "hello", "a b", "aé ß", "a\nb", "\n",
];

fn text_value(rng: &mut Rng) -> Value {
    if rng.chance(3) {
        let n = rng.below(14);
        let s: String = (0..n)
            .map(|_| ['a', 'b', ' ', 'é', 'ß', '\n'][rng.below(6)])
            .collect();
        return Value::Str(crate::Text::from(s));
    }
    Value::Str(crate::Text::from(TEXTS[rng.below(TEXTS.len())]))
}

fn args_for(rng: &mut Rng, wild: bool) -> Vec<Value> {
    let mut args = vec![
        text_value(rng),
        text_value(rng),
        Value::Int(rng.below(12) as i64 - 3),
    ];
    if wild {
        // Another kind of value for a text parameter: the function's entry test must see it.
        let at = rng.below(2);
        args[at] = if rng.chance(2) {
            Value::Int(rng.below(5) as i64)
        } else {
            Value::list(vec![Value::Int(1)])
        };
    }
    args
}

fn start(source: &str) -> Option<AhsareInterpreter> {
    crate::desugar::set_contracts_checked(true);
    let mut interp = AhsareInterpreter::from_source_keeping_output(source).ok()?;
    interp.clear_logs();
    Some(interp)
}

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

#[test]
fn text_claims_hold_on_every_input_tried() {
    let programs: usize = std::env::var("AHSARE_PROVE_FUZZ")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(if cfg!(debug_assertions) { 30 } else { 120 });
    let seed: u64 = std::env::var("AHSARE_PROVE_FUZZ_SEED")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0x7E47_0001);
    let mut rng = Rng(seed | 1);
    let (mut proved_lines, mut no_error, mut runs) = (0, 0, 0);
    let (mut left_out, mut guarded) = (0, 0);
    for round in 0..programs {
        let names = ["f", "g"];
        let mut source = String::new();
        for name in names {
            let (head, body) = make_fn(&mut rng, name);
            source.push_str(&head);
            source.push_str(&body);
            source.push('\n');
        }
        let mut opts = ProveOptions::default();
        opts.test.calls = 30;
        opts.test.steps = 20_000;
        let report = prove_source(&source, &opts);
        if report.error.is_some() {
            continue;
        }
        let Some(mut interp) = start(&source) else {
            continue;
        };
        let running = interp.program().clone();
        for pf in &report.functions {
            let proved: Vec<usize> = pf
                .lines
                .iter()
                .filter(|l| l.status == "proved")
                .map(|l| l.line)
                .collect();
            proved_lines += proved.len();
            if pf.no_error {
                no_error += 1;
            }
            if proved.is_empty() && !pf.no_error {
                continue;
            }
            let has_pre = running
                .functions
                .iter()
                .any(|p| p.name.strip_prefix(PRE_FN_PREFIX) == Some(pf.name.as_str()));
            for _ in 0..300 {
                let args = args_for(&mut rng, false);
                let mut hunt = Hunt::new(&mut interp, &pf.name, has_pre, 20_000);
                if !hunt.allowed(&args) {
                    continue;
                }
                if let Outcome::Broke {
                    kind,
                    message,
                    line,
                } = hunt.call(&args)
                {
                    let named = proved
                        .iter()
                        .any(|l| message.contains(&format!("(line {l})")));
                    let wrong = match kind {
                        "guarantee" | "loop" => named,
                        _ => pf.no_error,
                    };
                    assert!(
                        !wrong,
                        "round {round} (seed {seed}): `prove` claims what the run refutes.\n\
                         {} with {:?}: {kind}: {message} (line {line:?})\nreport: {}\nprogram:\n{source}",
                        pf.name,
                        args,
                        report.to_text()
                    );
                }
            }
        }
        // The same program run as a whole, with and without the checks of its proved lines,
        // half the time with a text parameter given another kind of value.
        for _ in 0..3 {
            let mut script = String::new();
            for _ in 0..3 {
                let name = names[rng.below(2)];
                let wild = rng.chance(2);
                let args = args_for(&mut rng, wild);
                let call = written_call(name, &args);
                if rng.chance(2) {
                    script.push_str(&format!("print({call})\n"));
                } else {
                    script.push_str(&format!("print(({call}) else -7)\n"));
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
                continue;
            }
            runs += 1;
            crate::desugar::set_marks_kept(true);
            let marked = crate::lexer::lex(&whole).and_then(|t| crate::parser::parse(&t));
            crate::desugar::set_marks_kept(false);
            if let Ok(marked) = marked {
                let lines = crate::prove_report::proved_lines(&marked);
                if !lines.ensures.is_empty() || !lines.loops.is_empty() {
                    left_out += 1;
                }
                if !lines.guards.is_empty() {
                    guarded += 1;
                }
            }
            assert!(
                checked == skipped,
                "round {round} (seed {seed}): leaving out the proved checks changed the run.\n\
                 with every check: {checked:?}\nwithout the proved ones: {skipped:?}\nprogram:\n{whole}"
            );
        }
    }
    eprintln!(
        "text fuzz: {programs} programs: {proved_lines} lines proved, {no_error} functions free of errors; {runs} whole runs compared, {left_out} with checks left out, {guarded} with an entry test"
    );
}
