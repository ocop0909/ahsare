//! What contract lines give beyond their run-time checks (see `docs/DESIGN_V10.md`):
//!
//! - [`literal_call_fault`]: a call whose arguments are all written out (`withdraw(120, 500)`)
//!   is held against the callee's `requires` lines by the checker, so the mistake is reported
//!   before the program runs.
//! - [`test_source`], the engine of `ahsare test`: it runs the program's `example` lines and
//!   then looks for a counterexample of every function that has contract lines, by calling it
//!   with made-up input that meets its `requires` lines.
//!
//! Both read the contract lines from [`Program::contracts`]; neither changes how a program
//! runs.

use crate::ast::{Expr, FnContract, FnDecl, Program, TypeAnn, UnaryOp};
use crate::desugar::{self, EXAMPLE_FN_PREFIX, PRE_FN_PREFIX};
use crate::error::{ENSURES_FAILED, REQUIRES_FAILED, TEST_BUDGET};
use crate::interpreter::AhsareInterpreter;
use crate::{stdlib, LangError, Value};
use ahsare_ast::CapabilityMask;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

/// The value of an expression that is written out in full: a number, a text without
/// interpolation, `true` / `false`, or a list or map of such values.
pub(crate) fn literal_value(e: &Expr) -> Option<Value> {
    Some(match e {
        Expr::IntLit(n, _) => Value::Int(*n),
        Expr::FloatLit(x, _) => Value::Float(*x),
        Expr::BoolLit(b, _) => Value::Bool(*b),
        Expr::StrLit(s, _) => Value::Str(crate::Text::from(s.as_str())),
        Expr::Unary {
            op: UnaryOp::Neg,
            expr,
            ..
        } => match literal_value(expr)? {
            Value::Int(n) => Value::Int(n.checked_neg()?),
            Value::Float(x) => Value::Float(-x),
            _ => return None,
        },
        Expr::ListLit(items, _) => Value::list(
            items
                .iter()
                .map(literal_value)
                .collect::<Option<Vec<_>>>()?,
        ),
        Expr::MapLit(entries, _) => {
            let mut map = BTreeMap::new();
            for (k, v) in entries {
                let Expr::StrLit(key, _) = k else {
                    return None;
                };
                map.insert(key.clone(), literal_value(v)?);
            }
            Value::map(map)
        }
        _ => return None,
    })
}

/// One call of a function the program declares, with the arguments that are written out.
pub(crate) struct Site {
    name: String,
    args: Vec<Option<Value>>,
    line: usize,
}

/// Every call of a function in `wanted`, anywhere in the program.
pub(crate) fn call_sites(program: &Program, wanted: &HashSet<&str>) -> Vec<Site> {
    let mut work = program.clone();
    let mut sites = Vec::new();
    desugar::walk_program_exprs(&mut work, &mut |e| {
        if let Expr::Call { name, args, line } = e {
            if wanted.contains(name.as_str()) {
                sites.push(Site {
                    name: name.clone(),
                    args: args.iter().map(literal_value).collect(),
                    line: *line,
                });
            }
        }
    });
    sites
}

/// Whether `requires` lines can be evaluated with nothing but the arguments: they read only
/// parameters and call only built-in functions.
fn stands_alone(contract: &FnContract, f: &FnDecl, program: &Program) -> bool {
    let params: HashSet<&str> = f.params.iter().map(|p| p.name.as_str()).collect();
    contract.requires.iter().all(|r| {
        let mut free = BTreeSet::new();
        desugar::collect_free_vars(&r.cond, &HashSet::new(), &mut free);
        if !free.iter().all(|n| params.contains(n.as_str())) {
            return false;
        }
        let mut cond = r.cond.clone();
        let mut own = true;
        desugar::walk_expr(&mut cond, &mut |e| {
            if let Expr::Call { name, .. } = e {
                if program.functions.iter().any(|f| f.name == *name)
                    || program.models.iter().any(|m| m.name == *name)
                {
                    own = false;
                }
            }
        });
        own
    })
}

fn empty_program() -> Program {
    Program {
        models: Vec::new(),
        globals: Vec::new(),
        functions: Vec::new(),
        views: Vec::new(),
        routes: Vec::new(),
        top_stmts: Vec::new(),
        contracts: Vec::new(),
        examples: Vec::new(),
    }
}

/// The first call with written-out arguments that does not meet a `requires` line of the
/// function it calls: the line of the call and the error the call would raise when it runs.
///
/// Only functions without effects whose `requires` lines stand alone (see [`stands_alone`])
/// are looked at; every other call is checked when it runs.
pub(crate) fn literal_call_fault(program: &Program) -> Option<(usize, LangError)> {
    const CHECK_FN: &str = "__requires_of";
    let mut checked: HashMap<&str, (&FnContract, &FnDecl)> = HashMap::new();
    for c in &program.contracts {
        if c.requires.is_empty() || desugar::hidden_fn(&c.fn_name) {
            continue;
        }
        let Some(f) = program.functions.iter().find(|f| f.name == c.fn_name) else {
            continue;
        };
        if f.capabilities == CapabilityMask::PURE && stands_alone(c, f, program) {
            checked.insert(c.fn_name.as_str(), (c, f));
        }
    }
    if checked.is_empty() {
        return None;
    }
    let wanted: HashSet<&str> = checked.keys().copied().collect();
    let mut checkers: HashMap<String, Option<AhsareInterpreter>> = HashMap::new();
    let mut fault = None;
    for site in call_sites(program, &wanted) {
        let (contract, f) = checked[site.name.as_str()];
        let Some(args) = site.args.into_iter().collect::<Option<Vec<Value>>>() else {
            continue;
        };
        if args.len() != f.params.len() {
            continue;
        }
        let checker = checkers.entry(site.name.clone()).or_insert_with(|| {
            let mut mini = empty_program();
            mini.functions.push(FnDecl {
                name: CHECK_FN.to_string(),
                params: f
                    .params
                    .iter()
                    .map(|p| crate::ast::ParamDecl {
                        name: p.name.clone(),
                        ty: None,
                    })
                    .collect(),
                return_type: None,
                capabilities: CapabilityMask::PURE,
                body: desugar::requires_checks(contract, &contract.fn_name, false),
                line: f.line,
            });
            AhsareInterpreter::from_program(mini).ok()
        });
        let Some(checker) = checker else {
            continue;
        };
        if let Err(LangError::RuntimeError(msg)) = checker.eval_fn(CHECK_FN, &args) {
            if msg.starts_with(REQUIRES_FAILED) {
                fault = Some((site.line, LangError::RuntimeError(msg)));
                break;
            }
        }
    }
    crate::error::clear_fault();
    fault
}

// ---------------------------------------------------------------------------------------
// `ahsare test`
// ---------------------------------------------------------------------------------------

/// Version of the record `ahsare test --json` prints; it changes when a field changes meaning.
pub const TEST_REPORT_VERSION: u32 = 1;

/// How [`test_source`] looks for counterexamples.
#[derive(Clone, Copy, Debug)]
pub struct TestOptions {
    /// Seed of the made-up input; the same seed makes the same calls.
    pub seed: u64,
    /// Calls that meet the `requires` lines, per function.
    pub calls: usize,
    /// Steps (function entries and loop passes) one call may take before it is given up.
    pub steps: u64,
}

impl Default for TestOptions {
    fn default() -> Self {
        Self {
            seed: 1,
            calls: 300,
            steps: 200_000,
        }
    }
}

/// One `example` / `örnek` line and how it went.
#[derive(Clone, Debug)]
pub struct ExampleResult {
    /// Source line of the example.
    pub line: usize,
    /// The imported file the line is in (`None`: the file that was tested).
    pub file: Option<String>,
    /// The condition as written.
    pub text: String,
    /// The function in whose head the line stands, if any.
    pub function: Option<String>,
    /// Whether the condition held.
    pub ok: bool,
    /// Both sides of a comparison that did not hold.
    pub sides: Option<(String, String)>,
    /// The error that stopped the example, if one did.
    pub error: Option<String>,
}

/// An input that breaks a function, made as small as the search could make it.
#[derive(Clone, Debug)]
pub struct Counterexample {
    /// The call, as it could be written in a program: `median([])`.
    pub call: String,
    /// `"guarantee"` (an `ensures` line broke), `"requirement"` (the function called another
    /// one without meeting its `requires` line) or `"error"` (it stopped with a runtime error
    /// on input its own `requires` lines allow).
    pub kind: &'static str,
    /// The error message.
    pub message: String,
    /// Source line the error came from, when known.
    pub line: Option<usize>,
    /// The imported file that line is in (`None`: the file that was tested).
    pub file: Option<String>,
    /// What to do about it, when the error message does not say.
    pub note: Option<String>,
}

/// What the search found for one function with contract lines.
#[derive(Clone, Debug)]
pub struct FunctionResult {
    /// Function name.
    pub name: String,
    /// Source line of the declaration.
    pub line: usize,
    /// The imported file the function is in (`None`: the file that was tested).
    pub file: Option<String>,
    /// `"ok"`, `"failed"` or `"skipped"`.
    pub status: &'static str,
    /// Calls made with input that met the `requires` lines.
    pub calls: usize,
    /// Made-up inputs that did not meet the `requires` lines (not called).
    pub rejected: usize,
    /// Calls the function ended with its own `raise`.
    pub raised: usize,
    /// Calls stopped by the step budget or by a size limit of the language (call depth, loop
    /// passes, number range): input too large for a test call, not counted as a failure.
    pub too_slow: usize,
    /// The input that breaks the function, when one was found.
    pub counterexample: Option<Counterexample>,
    /// Why the function was not tested.
    pub reason: Option<String>,
}

/// The result of [`test_source`].
#[derive(Debug)]
pub struct TestReport {
    /// The error that kept the program from starting (syntax, check, or its top-level
    /// statements), with its line.
    pub error: Option<(LangError, Option<usize>)>,
    /// The error that stopped the program's top-level statements, with its line, when the
    /// functions were tried without those statements.
    pub script_stopped: Option<(String, Option<usize>)>,
    /// The `example` lines, in source order.
    pub examples: Vec<ExampleResult>,
    /// The functions with contract lines, in source order.
    pub functions: Vec<FunctionResult>,
    /// The seed used.
    pub seed: u64,
}

impl TestReport {
    /// Examples that did not hold plus functions with a counterexample.
    pub fn failed(&self) -> usize {
        self.examples.iter().filter(|e| !e.ok).count()
            + self
                .functions
                .iter()
                .filter(|f| f.status == "failed")
                .count()
    }

    /// Examples that held plus functions no counterexample was found for.
    pub fn passed(&self) -> usize {
        self.examples.iter().filter(|e| e.ok).count()
            + self.functions.iter().filter(|f| f.status == "ok").count()
    }

    /// Functions that were not tested.
    pub fn skipped(&self) -> usize {
        self.functions
            .iter()
            .filter(|f| f.status == "skipped")
            .count()
    }

    /// Whether nothing failed and the program started.
    pub fn ok(&self) -> bool {
        self.error.is_none() && self.failed() == 0
    }

    /// Turns the lines and names of the joined source of a program with imports into those
    /// of its files: `geo.ahs` line 4 and `geo.area` instead of line 11 and an internal name.
    pub fn relocate(&mut self, bundle: &crate::SourceBundle) {
        let place = |line: usize| {
            let (file, local) = bundle.locate(line);
            (local, (file != bundle.entry()).then(|| file.to_string()))
        };
        relocate_stopped(&mut self.script_stopped, bundle);
        for e in &mut self.examples {
            (e.line, e.file) = place(e.line);
            e.text = bundle.demangle(&e.text);
            e.function = e.function.as_deref().map(|f| bundle.demangle(f));
            e.error = e.error.as_deref().map(|m| bundle.relocate_message(m));
        }
        for f in &mut self.functions {
            (f.line, f.file) = place(f.line);
            f.name = bundle.demangle(&f.name);
            f.reason = f.reason.as_deref().map(|r| bundle.demangle(r));
            if let Some(c) = &mut f.counterexample {
                if let Some(line) = c.line {
                    let (local, file) = place(line);
                    c.line = Some(local);
                    c.file = file;
                }
                c.call = bundle.demangle(&c.call);
                c.message = bundle.relocate_message(&c.message);
                c.note = c.note.as_deref().map(|n| bundle.demangle(n));
            }
        }
    }

    /// The report as lines of text.
    pub fn to_text(&self) -> String {
        let locate = |file: &Option<String>, line: usize| match file {
            Some(file) => format!("{file}:{line}"),
            None => format!("line {line}"),
        };
        let mut out = stopped_note(&self.script_stopped);
        if self.examples.is_empty() && self.functions.is_empty() {
            out.push_str(
                "nothing to test: no `example` line and no function with `requires` or `ensures` lines\n",
            );
            return out;
        }
        for e in &self.examples {
            let state = if e.ok { "ok    " } else { "FAILED" };
            out.push_str(&format!(
                "example   {state}  {}  ({})\n",
                e.text,
                locate(&e.file, e.line)
            ));
            if let Some((left, right)) = &e.sides {
                out.push_str(&format!(
                    "                  left = {left}, right = {right}\n"
                ));
            }
            if let Some(err) = &e.error {
                out.push_str(&format!("                  {err}\n"));
            }
        }
        for f in &self.functions {
            match f.status {
                "ok" => {
                    let mut notes = Vec::new();
                    if f.rejected > 0 {
                        notes.push(format!(
                            "{} made-up input{} did not meet `requires`",
                            f.rejected,
                            if f.rejected == 1 { "" } else { "s" }
                        ));
                    }
                    if f.raised > 0 {
                        notes.push(format!("{} ended in the function's own `raise`", f.raised));
                    }
                    if f.too_slow > 0 {
                        notes.push(format!("{} too large to finish and left out", f.too_slow));
                    }
                    let notes = if notes.is_empty() {
                        String::new()
                    } else {
                        format!(" ({})", notes.join(", "))
                    };
                    out.push_str(&format!(
                        "function  ok      {}: {} calls, no counterexample{notes}\n",
                        f.name, f.calls
                    ));
                }
                "failed" => {
                    if let Some(c) = &f.counterexample {
                        out.push_str(&format!(
                            "function  FAILED  {}: counterexample {}\n",
                            f.name, c.call
                        ));
                        let at = c
                            .line
                            .map_or_else(String::new, |l| format!(" ({})", locate(&c.file, l)));
                        out.push_str(&format!("                  {}{at}\n", c.message));
                        if let Some(note) = &c.note {
                            out.push_str(&format!("                  {note}\n"));
                        }
                    }
                }
                _ => {
                    out.push_str(&format!(
                        "function  skipped {}: {}\n",
                        f.name,
                        f.reason.as_deref().unwrap_or("not tested")
                    ));
                }
            }
        }
        out.push_str(&format!(
            "{} failed, {} passed, {} skipped\n",
            self.failed(),
            self.passed(),
            self.skipped()
        ));
        out
    }

    /// The report as JSON (the `error` of a program that did not start is left to the caller,
    /// which knows the file names).
    pub fn to_json(&self) -> serde_json::Value {
        use serde_json::json;
        let examples: Vec<serde_json::Value> = self
            .examples
            .iter()
            .map(|e| {
                let mut o = json!({ "line": e.line, "text": e.text, "ok": e.ok });
                if let Some(file) = &e.file {
                    o["file"] = json!(file);
                }
                if let Some(f) = &e.function {
                    o["function"] = json!(f);
                }
                if let Some((left, right)) = &e.sides {
                    o["left"] = json!(left);
                    o["right"] = json!(right);
                }
                if let Some(err) = &e.error {
                    o["error"] = json!(err);
                }
                o
            })
            .collect();
        let functions: Vec<serde_json::Value> = self
            .functions
            .iter()
            .map(|f| {
                let mut o = json!({ "name": f.name, "line": f.line, "status": f.status });
                if let Some(file) = &f.file {
                    o["file"] = json!(file);
                }
                if f.status != "skipped" {
                    o["calls"] = json!(f.calls);
                    o["inputs_not_meeting_requires"] = json!(f.rejected);
                    o["raised"] = json!(f.raised);
                    o["too_large_to_finish"] = json!(f.too_slow);
                }
                if let Some(c) = &f.counterexample {
                    o["counterexample"] = json!({
                        "call": c.call,
                        "kind": c.kind,
                        "message": c.message,
                        "line": c.line,
                    });
                    if let Some(note) = &c.note {
                        o["counterexample"]["note"] = json!(note);
                    }
                    if let Some(file) = &c.file {
                        o["counterexample"]["file"] = json!(file);
                    }
                }
                if let Some(r) = &f.reason {
                    o["reason"] = json!(r);
                }
                o
            })
            .collect();
        let mut out = json!({
            "kind": "test",
            "test_report_version": TEST_REPORT_VERSION,
            "ok": self.ok(),
            "seed": self.seed,
            "failed": self.failed(),
            "passed": self.passed(),
            "skipped": self.skipped(),
            "examples": examples,
            "functions": functions,
        });
        if let Some((message, line)) = &self.script_stopped {
            out["script_stopped"] = json!({ "message": message, "line": line });
        }
        out
    }
}

/// The kinds of value the search makes up.
#[derive(Clone, Debug, PartialEq)]
enum Kind {
    Int,
    Float,
    Bool,
    Str,
    List(Box<Kind>),
    Map(Box<Kind>),
    /// Not known (the items of `xs: List`): whole numbers are used.
    Any,
}

fn kind_of(value: &Value) -> Option<Kind> {
    Some(match value {
        Value::Int(_) => Kind::Int,
        Value::Float(_) => Kind::Float,
        Value::Bool(_) => Kind::Bool,
        Value::Str(_) => Kind::Str,
        Value::List(items) => Kind::List(Box::new(
            items
                .first()
                .and_then(|first| kind_of(&first))
                .unwrap_or(Kind::Any),
        )),
        Value::Map(map) => Kind::Map(Box::new(
            map.values().next().and_then(kind_of).unwrap_or(Kind::Any),
        )),
        _ => return None,
    })
}

/// A small deterministic generator (xorshift64*): the same seed makes the same input on every
/// system.
struct Rng(u64);

impl Rng {
    fn new(seed: u64, name: &str) -> Self {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325 ^ seed.wrapping_mul(0x9e37_79b9_7f4a_7c15);
        for b in name.bytes() {
            h = (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3);
        }
        Rng(h | 1)
    }

    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 16
    }

    /// A number in `0..n` (`n` at least 1).
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }

    /// A number in `lo..=hi`.
    fn between(&mut self, lo: i64, hi: i64) -> i64 {
        lo + (self.next() % (hi - lo + 1) as u64) as i64
    }
}

/// Largest whole number the search makes up: its cube still fits an `Int`.
const BIG: i64 = 1_000_000;
const WORDS: &[&str] = &[
    "",
    "a",
    "abc",
    " ",
    "Hello World",
    "a,b,c",
    "42",
    "çay",
    "Straße",
];
const LETTERS: &[char] = &[
    'a', 'b', 'c', 'x', 'y', 'z', 'A', 'B', 'Z', '0', '1', '9', ' ', '_', '-', ',', '.', 'ç', 'ğ',
    'ı', 'İ',
];
const KEYS: &[&str] = &["a", "b", "c", "key", "x1"];

/// The values every search of this kind starts with: the ends and the usual trouble makers.
fn edge_values(kind: &Kind) -> Vec<Value> {
    match kind {
        Kind::Int | Kind::Any => [0, 1, -1, 2, 3, 10, -10, 100, 7, 1000]
            .into_iter()
            .map(Value::Int)
            .collect(),
        Kind::Float => [0.0, 1.0, -1.0, 0.5, 2.5, -3.75, 100.0]
            .into_iter()
            .map(Value::Float)
            .collect(),
        Kind::Bool => vec![Value::Bool(true), Value::Bool(false)],
        Kind::Str => WORDS
            .iter()
            .map(|w| Value::Str(crate::Text::from(*w)))
            .collect(),
        Kind::List(item) => {
            let e = edge_values(item);
            let pick =
                |ix: &[usize]| Value::list(ix.iter().map(|i| e[*i % e.len()].clone()).collect());
            vec![
                pick(&[]),
                pick(&[0]),
                pick(&[1]),
                pick(&[1, 2]),
                pick(&[3, 1, 2]),
                pick(&[1, 1]),
                pick(&[4, 0, 3, 1, 2]),
                pick(&[2, 1, 3, 1]),
            ]
        }
        Kind::Map(item) => {
            let e = edge_values(item);
            let pick = |n: usize| {
                Value::map(
                    (0..n)
                        .map(|i| (KEYS[i].to_string(), e[(i + 1) % e.len()].clone()))
                        .collect::<crate::Dict>(),
                )
            };
            vec![pick(0), pick(1), pick(2), pick(3)]
        }
    }
}

fn random_value(kind: &Kind, rng: &mut Rng) -> Value {
    match kind {
        Kind::Int | Kind::Any => Value::Int(match rng.below(20) {
            0..=11 => rng.between(-10, 20),
            12..=16 => rng.between(-1000, 1000),
            17 | 18 => rng.between(0, 100),
            _ => rng.between(-BIG, BIG),
        }),
        Kind::Float => Value::Float(match rng.below(10) {
            0..=6 => rng.between(-40, 80) as f64 / 4.0,
            7 | 8 => rng.between(-4000, 4000) as f64 / 4.0,
            _ => rng.between(-BIG, BIG) as f64 / 8.0,
        }),
        Kind::Bool => Value::Bool(rng.below(2) == 0),
        Kind::Str => {
            if rng.below(5) == 0 {
                return Value::Str(crate::Text::from(WORDS[rng.below(WORDS.len())]));
            }
            let len = rng.below(9);
            Value::Str(
                (0..len)
                    .map(|_| LETTERS[rng.below(LETTERS.len())])
                    .collect(),
            )
        }
        Kind::List(item) => {
            let len = match rng.below(10) {
                0 => 0,
                1..=6 => 1 + rng.below(4),
                _ => 4 + rng.below(5),
            };
            let mut items: Vec<Value> = match rng.below(6) {
                // The same value throughout: ties and repeats.
                0 => vec![random_value(item, rng); len],
                _ => (0..len).map(|_| random_value(item, rng)).collect(),
            };
            if rng.below(4) == 0 {
                items.sort_by(|a, b| {
                    crate::value::eval_cmp("<", a.clone(), b.clone())
                        .ok()
                        .and_then(|v| v.as_bool().ok())
                        .map_or(std::cmp::Ordering::Equal, |less| {
                            if less {
                                std::cmp::Ordering::Less
                            } else {
                                std::cmp::Ordering::Greater
                            }
                        })
                });
            }
            Value::list(items)
        }
        Kind::Map(item) => {
            let len = rng.below(4);
            Value::map(
                (0..len)
                    .map(|_| {
                        (
                            KEYS[rng.below(KEYS.len())].to_string(),
                            random_value(item, rng),
                        )
                    })
                    .collect::<crate::Dict>(),
            )
        }
    }
}

/// A value near `value`: one step away, so input the `requires` lines accept leads to more.
fn nudged(value: &Value, rng: &mut Rng) -> Value {
    match value {
        Value::Int(n) => Value::Int(match rng.below(4) {
            0 => n.saturating_add(1),
            1 => n.saturating_sub(1),
            2 => n.saturating_mul(2).clamp(-BIG, BIG),
            _ => -n,
        }),
        Value::Float(x) => Value::Float(match rng.below(3) {
            0 => x + 0.5,
            1 => x - 0.5,
            _ => -x,
        }),
        Value::Bool(b) => Value::Bool(!b),
        Value::Str(s) => {
            let mut chars: Vec<char> = s.chars().collect();
            match rng.below(3) {
                0 if !chars.is_empty() => {
                    chars.remove(rng.below(chars.len()));
                }
                1 if !chars.is_empty() => chars.reverse(),
                _ => chars.insert(
                    rng.below(chars.len() + 1),
                    LETTERS[rng.below(LETTERS.len())],
                ),
            }
            Value::Str(chars.into_iter().collect())
        }
        Value::List(items) => {
            let mut items: Vec<Value> = items.to_vec();
            match rng.below(4) {
                0 if !items.is_empty() => {
                    items.remove(rng.below(items.len()));
                }
                1 if !items.is_empty() => {
                    let at = rng.below(items.len());
                    items[at] = nudged(&items[at], rng);
                }
                2 if !items.is_empty() => {
                    let again = items[rng.below(items.len())].clone();
                    items.push(again);
                }
                _ => {
                    let like = items.first().and_then(kind_of).unwrap_or(Kind::Int);
                    items.insert(rng.below(items.len() + 1), random_value(&like, rng));
                }
            }
            Value::list(items)
        }
        other => other.clone(),
    }
}

/// Smaller values to try in place of `value`, the smallest first.
fn smaller(value: &Value) -> Vec<Value> {
    match value {
        Value::Int(n) => {
            let mut out = Vec::new();
            for c in [0, 1, -1, n / 2, n - n.signum()] {
                if c.abs() < n.abs() || (c == 1 && *n == -1) {
                    out.push(Value::Int(c));
                }
            }
            out.dedup();
            out
        }
        Value::Float(x) => [0.0, 1.0, x.trunc(), x / 2.0]
            .into_iter()
            .filter(|c| c.abs() < x.abs() || (*c == x.trunc() && c != x))
            .map(Value::Float)
            .collect(),
        Value::Bool(true) => vec![Value::Bool(false)],
        Value::Str(s) => {
            let chars: Vec<char> = s.chars().collect();
            let n = chars.len();
            if n == 0 {
                return Vec::new();
            }
            let text = |c: &[char]| Value::Str(c.iter().collect());
            let mut out = vec![text(&[]), text(&chars[..n / 2]), text(&chars[n / 2..])];
            out.push(text(&chars[..n - 1]));
            out.push(text(&chars[1..]));
            for (i, c) in chars.iter().enumerate() {
                if *c != 'a' {
                    let mut plain = chars.clone();
                    plain[i] = 'a';
                    out.push(text(&plain));
                }
            }
            out.retain(|v| v != value);
            out
        }
        Value::List(items) => {
            let items = items.values();
            let n = items.len();
            if n == 0 {
                return Vec::new();
            }
            let mut out = vec![
                Value::list(Vec::new()),
                Value::list(items[..n / 2].to_vec()),
                Value::list(items[n / 2..].to_vec()),
            ];
            for i in 0..n.min(8) {
                let mut less = items.to_vec();
                less.remove(i);
                out.push(Value::list(less));
            }
            for i in 0..n.min(8) {
                for s in smaller(&items[i]).into_iter().take(3) {
                    let mut same = items.to_vec();
                    same[i] = s;
                    out.push(Value::list(same));
                }
            }
            out.retain(|v| v != value);
            out
        }
        Value::Map(map) => {
            let mut out = Vec::new();
            if !map.is_empty() {
                out.push(Value::map(crate::Dict::new()));
            }
            for key in map.keys() {
                let mut less = (**map).clone();
                less.remove(key);
                out.push(Value::map(less));
            }
            for (key, v) in map.iter() {
                for s in smaller(v).into_iter().take(2) {
                    let mut same = (**map).clone();
                    same.insert(key.clone(), s);
                    out.push(Value::map(same));
                }
            }
            out
        }
        _ => Vec::new(),
    }
}

/// Made-up arguments for `f`, `count` calls of them, from the types its parameters declare:
/// the usual trouble makers first, then random values. The same seed gives the same
/// arguments, as values of their own (two lists that look the same are two lists). `None`
/// when a parameter has no type, or one that made-up input does not cover.
pub(crate) fn sample_args(f: &FnDecl, count: usize, seed: u64) -> Option<Vec<Vec<Value>>> {
    let mut kinds = Vec::with_capacity(f.params.len());
    for p in &f.params {
        kinds.push(annotated_kind(p.ty.as_ref()?).ok()?);
    }
    let mut rng = Rng::new(seed, &f.name);
    let mut out = Vec::with_capacity(count);
    for round in 0..count {
        let mut args = Vec::with_capacity(kinds.len());
        for (i, kind) in kinds.iter().enumerate() {
            let edges = edge_values(kind);
            // The first rounds walk the edge values, each parameter at its own pace.
            if round < 24 && !edges.is_empty() {
                args.push(edges[(round / (i + 1) + i) % edges.len()].clone());
            } else {
                args.push(random_value(kind, &mut rng));
            }
        }
        // Every third round ties the numbers to a list: a number taken from the list (or
        // one beside it) is what a search, a count or a position usually turns on.
        if round >= 24 && round % 3 == 0 {
            let from: Option<Vec<i64>> = args.iter().find_map(|a| match a {
                Value::List(items) if !items.is_empty() => items
                    .iter()
                    .map(|v| match v {
                        Value::Int(n) => Some(n),
                        _ => None,
                    })
                    .collect(),
                _ => None,
            });
            if let Some(from) = from {
                for a in args.iter_mut() {
                    if matches!(a, Value::Int(_)) && rng.below(4) != 0 {
                        let near = [0, 0, 0, 1, -1][rng.below(5)];
                        *a = Value::Int(from[rng.below(from.len())].saturating_add(near));
                    }
                }
            }
        }
        out.push(args);
    }
    Some(out)
}

/// A value as it is written in a program.
pub(crate) fn written(value: &Value) -> String {
    match value {
        Value::Str(s) => format!("{s:?}"),
        other => other.to_string(),
    }
}

pub(crate) fn written_call(name: &str, args: &[Value]) -> String {
    let args: Vec<String> = args.iter().map(written).collect();
    format!("{name}({})", args.join(", "))
}

/// What one call came to.
pub(crate) enum Outcome {
    Fine,
    Raised,
    /// Stopped by the step budget or a size limit (the message says which).
    TooSlow(String),
    Broke {
        kind: &'static str,
        message: String,
        line: Option<usize>,
    },
}

impl Outcome {
    /// What two failures must share to count as the same one while a counterexample is
    /// made smaller: the broken line for a contract, the kind for another error.
    fn same_failure(&self, other: &Outcome) -> bool {
        match (self, other) {
            (
                Outcome::Broke {
                    kind: a,
                    message: m,
                    ..
                },
                Outcome::Broke {
                    kind: b,
                    message: n,
                    ..
                },
            ) => {
                let head = |s: &str| s.split("; here").next().unwrap_or(s).to_string();
                a == b && (*a == "error" || head(m) == head(n))
            }
            _ => false,
        }
    }
}

pub(crate) struct Hunt<'a> {
    interp: &'a mut AhsareInterpreter,
    name: &'a str,
    has_pre: bool,
    steps: u64,
}

impl<'a> Hunt<'a> {
    /// A hunter for the function `name` of the program `interp` runs.
    pub(crate) fn new(
        interp: &'a mut AhsareInterpreter,
        name: &'a str,
        has_pre: bool,
        steps: u64,
    ) -> Self {
        Hunt {
            interp,
            name,
            has_pre,
            steps,
        }
    }

    fn run(&mut self, fn_name: &str, args: &[Value]) -> Result<Value, LangError> {
        crate::error::clear_fault();
        stdlib::set_fuel(self.steps);
        let res = self.interp.eval_fn(fn_name, args);
        stdlib::set_fuel(u64::MAX);
        self.interp.clear_logs();
        res
    }

    /// The plain result of a call (for those that want the value).
    #[cfg(test)]
    pub(crate) fn run_plain(&mut self, args: &[Value]) -> Result<Value, LangError> {
        let name = self.name.to_string();
        self.run(&name, args)
    }

    /// Whether `args` meet every `requires` line.
    pub(crate) fn allowed(&mut self, args: &[Value]) -> bool {
        if !self.has_pre {
            return true;
        }
        let pre = format!("{PRE_FN_PREFIX}{}", self.name);
        matches!(self.run(&pre, args), Ok(Value::Bool(true)))
    }

    pub(crate) fn call(&mut self, args: &[Value]) -> Outcome {
        let name = self.name.to_string();
        match self.run(&name, args) {
            Ok(_) => Outcome::Fine,
            Err(LangError::Raised(_)) => Outcome::Raised,
            Err(e) => {
                let line = crate::error::fault_line();
                let message = match &e {
                    LangError::RuntimeError(m) => m.clone(),
                    other => other.to_string(),
                };
                // The step budget and the size limits of the language say that the input was
                // too large for a test call, not that the function is wrong.
                if message.starts_with(TEST_BUDGET)
                    || matches!(&e, LangError::RuntimeError(m) if crate::error::unrecoverable_message(m))
                        && !message.starts_with(ENSURES_FAILED)
                        && !message.starts_with(REQUIRES_FAILED)
                        && !message.starts_with(crate::error::INVARIANT_FAILED)
                        && !message.starts_with(crate::error::DECREASES_FAILED)
                {
                    return Outcome::TooSlow(message);
                }
                let kind = if message.starts_with(ENSURES_FAILED) {
                    "guarantee"
                } else if message.starts_with(REQUIRES_FAILED) {
                    "requirement"
                } else if message.starts_with(crate::error::INVARIANT_FAILED)
                    || message.starts_with(crate::error::DECREASES_FAILED)
                {
                    "loop"
                } else {
                    "error"
                };
                Outcome::Broke {
                    kind,
                    message,
                    line,
                }
            }
        }
    }

    /// Makes failing `args` smaller while they still fail the same way.
    pub(crate) fn shrink(
        &mut self,
        mut args: Vec<Value>,
        mut found: Outcome,
    ) -> (Vec<Value>, Outcome) {
        let mut tries = 0usize;
        'again: loop {
            for i in 0..args.len() {
                for candidate in smaller(&args[i]) {
                    tries += 1;
                    if tries > 400 {
                        break 'again;
                    }
                    let mut less = args.clone();
                    less[i] = candidate;
                    if !self.allowed(&less) {
                        continue;
                    }
                    let outcome = self.call(&less);
                    if outcome.same_failure(&found) {
                        args = less;
                        found = outcome;
                        continue 'again;
                    }
                }
            }
            break;
        }
        (args, found)
    }
}

/// What is known about the input one parameter takes.
#[derive(Default)]
struct Input {
    kinds: Vec<Kind>,
    seen: Vec<Value>,
}

impl Input {
    fn add_kind(&mut self, kind: Kind) {
        // `List` from an annotation gives way to the item kind a call shows.
        let vague = |k: &Kind| matches!(k, Kind::List(i) | Kind::Map(i) if **i == Kind::Any);
        let same_shape = |a: &Kind, b: &Kind| {
            matches!(
                (a, b),
                (Kind::List(_), Kind::List(_)) | (Kind::Map(_), Kind::Map(_))
            )
        };
        if vague(&kind) && self.kinds.iter().any(|k| same_shape(k, &kind)) {
            return;
        }
        self.kinds.retain(|k| !(vague(k) && same_shape(k, &kind)));
        if !self.kinds.contains(&kind) {
            self.kinds.push(kind);
        }
    }

    fn pool(&self) -> Vec<Value> {
        let mut pool = self.seen.clone();
        for kind in &self.kinds {
            for v in edge_values(kind) {
                if !pool.contains(&v) {
                    pool.push(v);
                }
            }
        }
        pool
    }
}

fn annotated_kind(ty: &TypeAnn) -> Result<Kind, String> {
    Ok(match ty {
        TypeAnn::Int64 => Kind::Int,
        TypeAnn::Float64 => Kind::Float,
        TypeAnn::Bool => Kind::Bool,
        TypeAnn::Str => Kind::Str,
        TypeAnn::List => Kind::List(Box::new(Kind::Any)),
        TypeAnn::ListOf(inner) => Kind::List(Box::new(annotated_kind(inner)?)),
        TypeAnn::Map => Kind::Map(Box::new(Kind::Any)),
        TypeAnn::Model(name) => return Err(format!("a `{name}` record")),
        TypeAnn::Qty(_) => return Err("a quantity".to_string()),
        TypeAnn::Secret(_) => return Err("a secret".to_string()),
        TypeAnn::Unit => return Err("no value".to_string()),
    })
}

/// Looks for a counterexample of one function.
pub(crate) fn hunt(
    interp: &mut AhsareInterpreter,
    f: &FnDecl,
    sites: &[Site],
    has_pre: bool,
    opts: &TestOptions,
) -> FunctionResult {
    let mut result = FunctionResult {
        name: f.name.clone(),
        line: f.line,
        file: None,
        status: "ok",
        calls: 0,
        rejected: 0,
        raised: 0,
        too_slow: 0,
        counterexample: None,
        reason: None,
    };
    let skip = |mut r: FunctionResult, why: String| {
        r.status = "skipped";
        r.reason = Some(why);
        r
    };
    if f.capabilities != CapabilityMask::PURE {
        return skip(
            result,
            format!(
                "it is declared `uses {}`; only functions without effects are called with made-up input",
                f.capabilities.names().join(", ")
            ),
        );
    }
    let mut inputs: Vec<Input> = Vec::new();
    for (i, p) in f.params.iter().enumerate() {
        let mut input = Input::default();
        if let Some(ty) = &p.ty {
            match annotated_kind(ty) {
                Ok(kind) => input.add_kind(kind),
                Err(what) => {
                    return skip(
                        result,
                        format!(
                        "parameter `{}` is {what}; made-up input is numbers, text, lists and maps",
                        p.name
                    ),
                    )
                }
            }
        }
        for site in sites.iter().filter(|s| s.name == f.name) {
            if let Some(Some(value)) = site.args.get(i) {
                if let Some(kind) = kind_of(value) {
                    input.add_kind(kind);
                    if !input.seen.contains(value) {
                        input.seen.push(value.clone());
                    }
                }
            }
        }
        if input.kinds.is_empty() {
            return skip(
                result,
                format!(
                    "the kind of parameter `{}` is not known: annotate it (`{}: Int`) or add an `example` line that calls `{}`",
                    p.name, p.name, f.name
                ),
            );
        }
        inputs.push(input);
    }

    let mut hunt = Hunt {
        interp,
        name: &f.name,
        has_pre,
        steps: opts.steps,
    };
    let mut rng = Rng::new(opts.seed, &f.name);
    let pools: Vec<Vec<Value>> = inputs.iter().map(Input::pool).collect();
    // The edge values of every parameter against each other, as far as 200 calls go.
    let mut per_param = 1usize;
    if !pools.is_empty() {
        while (per_param + 1).pow(pools.len() as u32) <= 200 && per_param < 12 {
            per_param += 1;
        }
    }
    let grid: usize = pools
        .iter()
        .map(|p| p.len().min(per_param))
        .product::<usize>()
        .min(if pools.is_empty() { 1 } else { 400 });
    let mut accepted: Vec<Vec<Value>> = Vec::new();
    let mut tried: HashSet<String> = HashSet::new();
    let mut finished = 0usize;
    let mut never_ended: Option<(String, String)> = None;
    let budget = opts.calls.max(1);
    let attempts = budget * 25 + grid;
    for attempt in 0..attempts {
        if result.calls >= budget.max(grid.min(budget * 2)) {
            break;
        }
        let args: Vec<Value> = if attempt < grid {
            let mut at = attempt;
            pools
                .iter()
                .map(|p| {
                    let n = p.len().min(per_param);
                    let v = p[at % n].clone();
                    at /= n;
                    v
                })
                .collect()
        } else if !accepted.is_empty() && rng.below(3) == 0 {
            let mut args = accepted[rng.below(accepted.len())].clone();
            if !args.is_empty() {
                let at = rng.below(args.len());
                args[at] = nudged(&args[at], &mut rng);
            }
            args
        } else {
            inputs
                .iter()
                .zip(&pools)
                .map(|(input, pool)| {
                    if rng.below(8) == 0 {
                        pool[rng.below(pool.len())].clone()
                    } else {
                        random_value(&input.kinds[rng.below(input.kinds.len())], &mut rng)
                    }
                })
                .collect()
        };
        let key = written_call("", &args);
        if !tried.insert(key) {
            continue;
        }
        if !hunt.allowed(&args) {
            result.rejected += 1;
            continue;
        }
        result.calls += 1;
        // The function may change a list or a map it is given: it gets its own copy.
        match hunt.call(&args) {
            Outcome::Fine => {
                finished += 1;
                if accepted.len() < 64 {
                    accepted.push(args);
                }
            }
            Outcome::Raised => {
                finished += 1;
                result.raised += 1;
            }
            Outcome::TooSlow(message) => {
                result.too_slow += 1;
                if never_ended.is_none() {
                    never_ended = Some((written_call(&f.name, &args), message));
                }
                // An input that large tells nothing more; forty of them are enough.
                if result.too_slow >= 40 && finished > 0 {
                    break;
                }
            }
            found @ Outcome::Broke { .. } => {
                let (args, found) = hunt.shrink(args, found);
                if let Outcome::Broke {
                    kind,
                    message,
                    line,
                } = found
                {
                    let note = (kind == "error").then(|| {
                        if has_pre {
                            format!("the `requires` lines of `{}` allow this input: add the line that rules it out, or handle the input", f.name)
                        } else {
                            format!("nothing in `{}` rules this input out: add a `requires` line, or handle the input", f.name)
                        }
                    });
                    result.status = "failed";
                    result.counterexample = Some(Counterexample {
                        call: written_call(&f.name, &args),
                        kind,
                        message,
                        line,
                        file: None,
                        note,
                    });
                }
                return result;
            }
        }
        if f.params.is_empty() {
            break;
        }
    }
    if finished == 0 {
        if let Some((call, message)) = never_ended {
            result.status = "failed";
            result.counterexample = Some(Counterexample {
                call,
                kind: "error",
                message,
                line: None,
                file: None,
                note: Some(format!(
                    "no call of `{}` came to an end within {} steps: does every path reach a `return`?",
                    f.name, opts.steps
                )),
            });
            return result;
        }
    }
    if result.calls == 0 {
        let rejected = result.rejected;
        return skip(
            result,
            format!(
                "none of {rejected} made-up inputs met its `requires` lines: add an `example` line with an input that does"
            ),
        );
    }
    result
}

/// `source` with the script's own statements blanked, every line kept so that line numbers
/// stay: what is left is the definitions (`fn`, `def`, `model`, `class`, imports, decorators)
/// and the plain assignments of values (a top-level `NAME = ...` that calls nothing). `None`
/// when there is nothing to blank.
///
/// A program that reads its input file at the top, or stops there, can still have its
/// functions tried and proved: they do not need the script to have run.
pub(crate) fn without_script(source: &str) -> Option<String> {
    const KEPT: &[&str] = &[
        "fn", "işlev", "def", "model", "yapı", "class", "import", "al", "from", "view", "ekran",
        "route", "rota",
    ];
    let mut out = String::with_capacity(source.len());
    let mut keep = true;
    let mut changed = false;
    let mut depth: i64 = 0;
    let mut in_triple = false;
    for line in source.split_inclusive('\n') {
        let text = line.trim_end_matches(['\n', '\r']);
        let trimmed = text.trim_start();
        let starts = depth <= 0
            && !in_triple
            && !trimmed.is_empty()
            && trimmed.len() == text.len()
            && !trimmed.starts_with('#');
        if starts {
            let first: String = trimmed
                .chars()
                .take_while(|c| c.is_alphanumeric() || *c == '_')
                .collect();
            let assigns = {
                let rest = trimmed[first.len()..].trim_start();
                let rest = match first.as_str() {
                    "let" | "tanım" | "var" | "değişken" => {
                        let r = rest.trim_start_matches(|c: char| c.is_alphanumeric() || c == '_');
                        r.trim_start()
                    }
                    _ => rest,
                };
                !first.is_empty()
                    && rest.starts_with('=')
                    && !rest.starts_with("==")
                    && !trimmed.contains('(')
            };
            keep = KEPT.contains(&first.as_str()) || trimmed.starts_with('@') || assigns;
        }
        // Brackets and triple quotes carry a statement over to the next line.
        let mut quote: Option<char> = None;
        let chars: Vec<char> = text.chars().collect();
        let mut i = 0;
        while i < chars.len() {
            let c = chars[i];
            if chars[i..].starts_with(&['"', '"', '"']) {
                if quote.is_none() {
                    in_triple = !in_triple;
                }
                i += 3;
                continue;
            }
            if in_triple {
                i += 1;
                continue;
            }
            match (quote, c) {
                (Some(q), '\\') if q != '#' => i += 1,
                (Some(q), c) if c == q => quote = None,
                (Some(_), _) => {}
                (None, '"' | '\'') => quote = Some(c),
                (None, '#') => break,
                (None, '(' | '[' | '{') => depth += 1,
                (None, ')' | ']' | '}') => depth -= 1,
                _ => {}
            }
            i += 1;
        }
        if keep || trimmed.is_empty() {
            out.push_str(line);
        } else {
            changed = true;
            if line.ends_with('\n') {
                out.push('\n');
            }
        }
    }
    changed.then_some(out)
}

/// [`TestReport::script_stopped`] in the lines of the program's own files.
pub(crate) fn relocate_stopped(
    stopped: &mut Option<(String, Option<usize>)>,
    bundle: &crate::SourceBundle,
) {
    if let Some((message, line)) = stopped {
        *message = bundle.relocate_message(message);
        if let Some(l) = line {
            let (file, local) = bundle.locate(*l);
            if file != bundle.entry() {
                *message = format!("{file}: {message}");
            }
            *l = local;
        }
    }
}

/// The line of a report that says the functions were tried without the script.
pub(crate) fn stopped_note(stopped: &Option<(String, Option<usize>)>) -> String {
    match stopped {
        None => String::new(),
        Some((message, line)) => {
            let at = line.map(|l| format!(" at line {l}")).unwrap_or_default();
            format!(
                "note: the script's own statements stopped{at} ({message}), so the functions were tried without them\n"
            )
        }
    }
}

/// The message of an error that stopped a program while its top-level statements ran (not
/// one that kept it from being read, and not the step budget of the test run).
fn stopped_while_running(e: &LangError) -> bool {
    matches!(e, LangError::RuntimeError(_) | LangError::Raised(_))
        && !e.to_string().contains(crate::error::TEST_BUDGET)
}

/// Runs the `example` lines of `source` and looks for a counterexample of every function
/// with `requires` or `ensures` lines. The program's top-level statements run once first
/// (what they print is dropped); its entry function is not called.
pub fn test_source(source: &str, opts: &TestOptions) -> TestReport {
    test_source_but(source, opts, &HashSet::new())
}

/// An error message with its line.
pub(crate) type Stopped = (String, Option<usize>);

/// Starts `source` the way `ahsare test` and `ahsare prove` do: its top-level statements run
/// once, with what they print dropped. Where those statements stop with an error (the input
/// file is not there, a line of the program is broken on its own input), the program is
/// started again without them, and the error is given back beside the interpreter.
pub(crate) fn start_for_tests(
    source: &str,
    steps: u64,
) -> Result<(AhsareInterpreter, Option<Stopped>), (LangError, Option<usize>)> {
    let start = |src: &str| {
        desugar::set_steps_counted(true);
        desugar::set_contracts_checked(true);
        stdlib::set_fuel(steps.saturating_mul(50));
        let started = AhsareInterpreter::from_source_keeping_output(src);
        desugar::set_steps_counted(false);
        stdlib::set_fuel(u64::MAX);
        started.map_err(|(e, _)| (e, crate::error::fault_line()))
    };
    match start(source) {
        Ok(interp) => Ok((interp, None)),
        Err((e, line)) if stopped_while_running(&e) => match without_script(source) {
            Some(bare) => match start(&bare) {
                Ok(interp) => {
                    let text = e.to_string();
                    let message = text
                        .strip_prefix("Runtime error: ")
                        .unwrap_or(&text)
                        .lines()
                        .next()
                        .unwrap_or_default()
                        .to_string();
                    crate::error::clear_fault();
                    Ok((interp, Some((message, line))))
                }
                Err(_) => Err((e, line)),
            },
            None => Err((e, line)),
        },
        Err(error) => Err(error),
    }
}

/// [`test_source`] without the search for the functions in `settled` (`ahsare prove` has
/// proved them for every input, so calling them with some inputs adds nothing).
pub(crate) fn test_source_but(
    source: &str,
    opts: &TestOptions,
    settled: &HashSet<String>,
) -> TestReport {
    let mut report = TestReport {
        error: None,
        script_stopped: None,
        examples: Vec::new(),
        functions: Vec::new(),
        seed: opts.seed,
    };
    let mut interp = match start_for_tests(source, opts.steps) {
        Ok((interp, stopped)) => {
            report.script_stopped = stopped;
            interp
        }
        Err(error) => {
            report.error = Some(error);
            return report;
        }
    };
    interp.clear_logs();
    let program = interp.program().clone();

    for ex in &program.examples {
        crate::error::clear_fault();
        stdlib::set_fuel(opts.steps.saturating_mul(10));
        let res = interp.eval_fn(&ex.fn_name, &[]);
        stdlib::set_fuel(u64::MAX);
        interp.clear_logs();
        let mut result = ExampleResult {
            line: ex.line,
            file: None,
            text: ex.text.clone(),
            function: ex.of.clone(),
            ok: false,
            sides: None,
            error: None,
        };
        match res {
            Ok(Value::List(parts)) => {
                result.ok = matches!(parts.first(), Some(Value::Bool(true)));
                if !result.ok {
                    if let (Some(l), Some(r)) = (parts.get(1), parts.get(2)) {
                        result.sides = Some((written(&l), written(&r)));
                    }
                }
            }
            Ok(_) => {}
            Err(e) => {
                let text = e.to_string();
                result.error = Some(
                    text.strip_prefix("Runtime error: ")
                        .unwrap_or(&text)
                        .to_string(),
                );
            }
        }
        report.examples.push(result);
    }

    let tested: Vec<&FnContract> = program
        .contracts
        .iter()
        .filter(|c| !(c.requires.is_empty() && c.ensures.is_empty()))
        .filter(|c| !desugar::generated_fn(&c.fn_name) && !desugar::hidden_fn(&c.fn_name))
        .filter(|c| !settled.contains(&c.fn_name))
        .collect();
    let wanted: HashSet<&str> = tested.iter().map(|c| c.fn_name.as_str()).collect();
    let sites = call_sites(&program, &wanted);
    for c in tested {
        let Some(f) = program.functions.iter().find(|f| f.name == c.fn_name) else {
            continue;
        };
        let has_pre = program
            .functions
            .iter()
            .any(|p| p.name.strip_prefix(PRE_FN_PREFIX) == Some(f.name.as_str()));
        report
            .functions
            .push(hunt(&mut interp, f, &sites, has_pre, opts));
    }
    crate::error::clear_fault();
    report.examples.sort_by_key(|e| e.line);
    let _ = EXAMPLE_FN_PREFIX;
    report
}
