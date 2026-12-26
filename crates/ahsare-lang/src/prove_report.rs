//! `ahsare prove` (see `docs/DESIGN_V15.md`): what [`crate::prove`] found, checked against
//! the running program and put into a report.
//!
//! - [`prove_source`]: every function with contract or loop lines is analysed; a line the
//!   solver could not break is "proved"; an input the solver proposes is shown only after the
//!   interpreter has run the function on it and seen it break; everything else is "open" and
//!   comes with what `ahsare test` found by calling the function.
//! - [`proved_lines`]: the lines whose run-time check can be left out, for
//!   [`crate::set_proved_skipped`].

use crate::ast::{Expr, Program, Stmt};
use crate::contracts::{
    test_source_but, written_call, Counterexample, ExampleResult, Hunt, Outcome, TestOptions,
};
use crate::desugar::{self, PRE_FN_PREFIX};
use crate::interpreter::AhsareInterpreter;
use crate::prove::{self, GoalKind, GoalStatus, Prover, Unit};
use crate::LangError;
use std::collections::{BTreeMap, HashMap, HashSet};

/// Version of the JSON form of a [`ProveReport`].
pub const PROVE_REPORT_VERSION: u32 = 1;

/// One contract or loop line and what was found about it.
#[derive(Clone, Debug)]
pub struct ProvedLine {
    /// `"ensures"`, `"invariant"` or `"decreases"`.
    pub kind: &'static str,
    /// The line as written, without its first word.
    pub text: String,
    /// Source line.
    pub line: usize,
    /// The imported file the line is in (`None`: the file that was given).
    pub file: Option<String>,
    /// `"proved"` or `"open"`.
    pub status: &'static str,
}

/// What `ahsare prove` found for one function.
#[derive(Clone, Debug)]
pub struct ProvedFunction {
    /// Function name.
    pub name: String,
    /// Source line of the declaration.
    pub line: usize,
    /// The imported file the function is in (`None`: the file that was given).
    pub file: Option<String>,
    /// `"proved"` (every line holds for every input), `"failed"` (an input breaks it) or
    /// `"open"` (neither shown).
    pub status: &'static str,
    /// The inputs the claim is about: `Int x, lo, hi`.
    pub inputs: String,
    /// Whether the function has `requires` lines (the claim is about inputs that meet them).
    pub has_requires: bool,
    /// Its `ensures` lines and the lines of its loops.
    pub lines: Vec<ProvedLine>,
    /// Whether no input can stop the function with an error (an index outside its list, a
    /// division by zero, a `requires` line of a function it calls).
    pub no_error: bool,
    /// Whether no whole number in it can leave 64 bits.
    pub in_range: bool,
    /// The input that breaks the function, after the interpreter has run it.
    pub counterexample: Option<Counterexample>,
    /// Calls `ahsare test` made with made-up input (0 when the function was not called).
    pub calls: usize,
    /// Why the analysis stopped, or what it does not follow.
    pub reason: Option<String>,
    /// What would let more be proved.
    pub hints: Vec<String>,
    /// With `--faults`, for a proved function: what its lines notice of planted faults.
    pub faults: Option<FaultReport>,
    /// `while` loops with no `decreases` line that are shown to end.
    pub loops_end: Vec<LoopEnd>,
    /// The `requires` lines contradict each other: no input meets them, so what is proved
    /// is proved of no call at all.
    pub no_input: bool,
}

/// A `while` loop with no `decreases` line that is shown to end all the same.
#[derive(Clone, Debug)]
pub struct LoopEnd {
    /// Source line of the loop.
    pub line: usize,
    /// The imported file it is in (`None`: the file that was given).
    pub file: Option<String>,
    /// The amount read off its condition that is 0 or more and smaller after every pass
    /// (`hi - lo`); empty when it cannot be written out.
    pub amount: String,
}

/// What the lines of one proved function notice when its body is changed in small ways.
#[derive(Clone, Debug)]
pub struct FaultReport {
    /// How many faults were planted, one at a time.
    pub planted: usize,
    /// How many of them left some line unproved (or took the "no error" claim away).
    pub noticed: usize,
    /// How many more, with every line still proved, break an `example` line that holds for
    /// the function as written.
    pub by_example: usize,
    /// The faults after which every line is still proved.
    pub unnoticed: Vec<UnnoticedFault>,
}

/// A change of the body no line of the function notices.
#[derive(Clone, Debug)]
pub struct UnnoticedFault {
    /// Source line of the change.
    pub line: usize,
    /// The imported file it is in (`None`: the file that was given).
    pub file: Option<String>,
    /// What was changed: `` `<` became `<=` ``.
    pub what: String,
    /// Whether calls were tried to tell the changed body from the original. They are not
    /// when the function prints, reads or uses tools, takes input that cannot be made up,
    /// or the script does not end within the test budget.
    pub tried: bool,
    /// A call that gives another result with the change than without it, when one was
    /// found: the proof that the lines say too little.
    pub witness: Option<String>,
    /// The condition of an `example` line that tells the two apart (`f([0]) == 0`): the call
    /// of the witness with what the function as written returns. `None` when the difference
    /// is not in the returned value or the function as written stops on that call.
    pub example: Option<String>,
}

/// The result of [`prove_source`].
#[derive(Debug)]
pub struct ProveReport {
    /// The error that kept the program from starting, with its line.
    pub error: Option<(LangError, Option<usize>)>,
    /// The error that stopped the program's top-level statements, with its line, when the
    /// functions were tried without those statements.
    pub script_stopped: Option<(String, Option<usize>)>,
    /// The `example` lines, in source order.
    pub examples: Vec<ExampleResult>,
    /// The functions with contract or loop lines, in source order.
    pub functions: Vec<ProvedFunction>,
    /// The seed of the made-up input.
    pub seed: u64,
}

/// The solver work a run spends on proofs before it starts: about a second and a half at
/// worst, once for each text of a program (the command line keeps what was proved). A
/// function whose proof needs more keeps its checks.
const RUN_WORK: u64 = 8_000_000;

/// The lines whose run-time check can be left out.
#[derive(Clone, Debug, Default)]
pub(crate) struct ProvedLines {
    /// `ensures` lines, by function and source line.
    pub ensures: HashSet<(String, usize)>,
    /// `requires` lines that every call in the program is proved to meet.
    pub requires: HashSet<(String, usize)>,
    /// `invariant` and `decreases` lines, by source line.
    pub loops: HashSet<usize>,
    /// `ensures` lines proved for a function that hold whenever it is entered with arguments
    /// of the kinds its parameters declare: checked only on a call that passes other kinds.
    pub guarded_ensures: HashSet<(String, usize)>,
    /// `invariant` lines that hold on the same condition, by source line.
    pub guarded_loops: HashSet<usize>,
    /// For each function with such lines, the parameters whose kinds are tested on entry
    /// (`Int`, `Bool`, `List`, `List[Int]` or `String`).
    pub guards: BTreeMap<String, Vec<(String, String)>>,
}

impl ProvedLines {
    /// One line per proved line: `e`, `r` or `l`, the source line, the function.
    pub fn to_text(&self) -> String {
        let mut lines: Vec<String> = Vec::new();
        for (name, line) in &self.ensures {
            lines.push(format!("e {line} {name}"));
        }
        for (name, line) in &self.requires {
            lines.push(format!("r {line} {name}"));
        }
        for line in &self.loops {
            lines.push(format!("l {line}"));
        }
        for (name, line) in &self.guarded_ensures {
            lines.push(format!("ge {line} {name}"));
        }
        for line in &self.guarded_loops {
            lines.push(format!("gl {line}"));
        }
        for (name, params) in &self.guards {
            let kinds: Vec<String> = params.iter().map(|(p, k)| format!("{p}:{k}")).collect();
            lines.push(format!("g {name} {}", kinds.join(" ")));
        }
        lines.sort();
        // The first form, when there is nothing it cannot say.
        let version = if self.guards.is_empty() { 1 } else { 2 };
        let mut text = format!("ahsare proved lines {version}\n");
        for l in lines {
            text.push_str(&l);
            text.push('\n');
        }
        text
    }

    /// The reverse of [`ProvedLines::to_text`]; `None` for anything else.
    pub fn from_text(text: &str) -> Option<ProvedLines> {
        let mut out = ProvedLines::default();
        let mut lines = text.lines();
        if !matches!(
            lines.next()?,
            "ahsare proved lines 1" | "ahsare proved lines 2"
        ) {
            return None;
        }
        for l in lines {
            if let Some(rest) = l.strip_prefix("g ") {
                let mut parts = rest.split(' ');
                let name = parts.next()?.to_string();
                let mut params = Vec::new();
                for p in parts.filter(|p| !p.is_empty()) {
                    let (param, kind) = p.split_once(':')?;
                    params.push((param.to_string(), kind.to_string()));
                }
                out.guards.insert(name, params);
                continue;
            }
            let mut parts = l.splitn(3, ' ');
            let kind = parts.next()?;
            let line: usize = parts.next()?.parse().ok()?;
            match (kind, parts.next()) {
                ("e", Some(name)) => out.ensures.insert((name.to_string(), line)),
                ("r", Some(name)) => out.requires.insert((name.to_string(), line)),
                ("l", None) => out.loops.insert(line),
                ("ge", Some(name)) => out.guarded_ensures.insert((name.to_string(), line)),
                ("gl", None) => out.guarded_loops.insert(line),
                _ => return None,
            };
        }
        Some(out)
    }
}

/// Built-ins whose effect a second run of the same program would repeat: a file written or
/// added to, the standard input read, text written straight to the terminal, a tool asked.
const EFFECTS_SEEN_TWICE: &[&str] = &[
    "file_write",
    "input",
    "tool",
    crate::pyrt::OUT_FN,
    crate::pyrt::ERR_FN,
    crate::pyrt::STDIN_FN,
    crate::pyrt::APPEND_FN,
    crate::pyrt::EXIT_FN,
    crate::pysys::SYS_FN,
    crate::pysys::LIB_FN,
    crate::pyrt::RANDOM_FN,
    crate::pyrt::BELOW_FN,
];

/// Whether a run of `source` whose proved lines are not known yet may be raced: the program
/// runs once with every check while its lines are proved beside it, and whichever result
/// comes first and well is the run's (the output is the same: a proved line never fails its
/// check). That takes a program with contract or loop lines and nothing a second run would
/// do again where it shows (see [`EFFECTS_SEEN_TWICE`]), no pages or routes, and no report of
/// the errors a `try` takes (it is kept per thread).
pub fn proof_race_allowed(source: &str) -> bool {
    // A speculative interpreter would also dispatch work to the process-wide
    // backend, possibly even after the winning run reported its totals.
    if crate::fault::caught_reported() || crate::dense::accelerator_installed() {
        return false;
    }
    // A mark comes from a contract or loop line, and such a line starts with its word: a text
    // without one has none to prove (and is not read a second time, prelude and all).
    if !crate::lexer::MARK_WORDS.iter().any(|w| source.contains(w)) {
        return false;
    }
    let Ok(mut program) = parse_marked(source) else {
        return false;
    };
    if !has_marks(&program) || !program.routes.is_empty() || !program.views.is_empty() {
        return false;
    }
    let mut effect = false;
    desugar::walk_program_exprs(&mut program, &mut |e| {
        if let Expr::Call { name, .. } = e {
            effect |= EFFECTS_SEEN_TWICE.contains(&name.as_str());
        }
    });
    !effect
}

/// The proved lines of `source` as a run keeps them (the text [`ProvedLines::to_text`]
/// writes), worked out without running the program; `None` when it has no contract or loop
/// lines or does not parse.
pub fn proved_lines_text(source: &str) -> Option<String> {
    let program = parse_marked(source).ok()?;
    if !has_marks(&program) {
        return None;
    }
    Some(proved_lines(&program).to_text())
}

pub(crate) fn has_marks(program: &Program) -> bool {
    fn in_stmts(stmts: &[Stmt]) -> bool {
        stmts.iter().any(|s| match s {
            Stmt::Expr {
                expr: Expr::Call { name, .. },
                ..
            } => prove::is_mark(name),
            Stmt::If {
                then_body,
                else_body,
                ..
            } => in_stmts(then_body) || in_stmts(else_body),
            Stmt::While { body, .. } | Stmt::For { body, .. } => in_stmts(body),
            Stmt::Try { body, handler, .. } => in_stmts(body) || in_stmts(handler),
            _ => false,
        })
    }
    program.functions.iter().any(|f| in_stmts(&f.body)) || in_stmts(&program.top_stmts)
}

/// Whether the function has loop lines anywhere in its body.
fn has_loop_lines(stmts: &[Stmt]) -> bool {
    stmts.iter().any(|s| match s {
        Stmt::While { body, .. } | Stmt::For { body, .. } => {
            let (inv, dec, rest) = prove::loop_lines(body);
            !inv.is_empty() || !dec.is_empty() || has_loop_lines(rest)
        }
        Stmt::If {
            then_body,
            else_body,
            ..
        } => has_loop_lines(then_body) || has_loop_lines(else_body),
        Stmt::Try { body, handler, .. } => has_loop_lines(body) || has_loop_lines(handler),
        _ => false,
    })
}

/// Every expression of `stmts` that stands directly in a statement, nested blocks included.
fn each_expr(stmts: &[Stmt], look: &mut dyn FnMut(&Expr)) {
    for s in stmts {
        match s {
            Stmt::Let { value, .. }
            | Stmt::Assign { value, .. }
            | Stmt::CompoundAssign { value, .. }
            | Stmt::Raise { value, .. } => look(value),
            Stmt::IndexAssign {
                target,
                index,
                value,
                ..
            } => {
                look(target);
                look(index);
                look(value);
            }
            Stmt::FieldAssign { target, value, .. } => {
                look(target);
                look(value);
            }
            Stmt::If {
                cond,
                then_body,
                else_body,
                ..
            } => {
                look(cond);
                each_expr(then_body, look);
                each_expr(else_body, look);
            }
            Stmt::While { cond, body, .. } => {
                look(cond);
                each_expr(body, look);
            }
            Stmt::For { iter, body, .. } => {
                look(iter);
                each_expr(body, look);
            }
            Stmt::Return { value, .. } => {
                if let Some(v) = value {
                    look(v);
                }
            }
            Stmt::Expr { expr, .. } => look(expr),
            Stmt::Try { body, handler, .. } => {
                each_expr(body, look);
                each_expr(handler, look);
            }
            Stmt::Break { .. } | Stmt::Continue { .. } => {}
        }
    }
}

/// Functions of the program that are called from a place the analysis does not follow: a
/// list comprehension, the condition of a contract or loop line, or method syntax.
fn unfollowed_calls(program: &Program) -> HashSet<String> {
    let names: HashSet<&str> = program.functions.iter().map(|f| f.name.as_str()).collect();
    let mut out = HashSet::new();
    for f in &program.functions {
        out.extend(unfollowed_in(&f.body, &[], &names));
    }
    out.extend(unfollowed_in(&program.top_stmts, &program.globals, &names));
    out
}

/// The functions named in `names` that `stmts` (and the initial values of `globals`) call
/// from a place the analysis does not follow.
fn unfollowed_in(
    stmts: &[Stmt],
    globals: &[crate::ast::GlobalVarDecl],
    names: &HashSet<&str>,
) -> HashSet<String> {
    let note_inside = |e: &Expr, out: &mut HashSet<String>| {
        prove::visit(e, &mut |inner| {
            if let Expr::Call { name, .. } = inner {
                if names.contains(name.as_str()) {
                    out.insert(name.clone());
                }
            }
        });
    };
    let look = |e: &Expr, out: &mut HashSet<String>| {
        prove::visit(e, &mut |e| match e {
            Expr::ListComp { .. } => note_inside(e, out),
            Expr::Call { name, args, .. } if prove::is_mark(name) => {
                args.iter().for_each(|a| note_inside(a, out));
            }
            Expr::MethodCall { method, .. } if names.contains(method.as_str()) => {
                out.insert(method.clone());
            }
            _ => {}
        });
    };
    let mut found = HashSet::new();
    let mut each = |e: &Expr| look(e, &mut found);
    each_expr(stmts, &mut each);
    for g in globals {
        each(&g.init);
    }
    found
}

/// The functions named in `names` that `stmts` call, wherever the call stands.
fn calls_in(stmts: &[Stmt], names: &HashSet<&str>) -> HashSet<String> {
    let mut found = HashSet::new();
    each_expr(stmts, &mut |e| {
        prove::visit(e, &mut |inner| match inner {
            Expr::Call { name, .. } if names.contains(name.as_str()) => {
                found.insert(name.clone());
            }
            Expr::MethodCall { method, .. } if names.contains(method.as_str()) => {
                found.insert(method.clone());
            }
            _ => {}
        });
    });
    found
}

/// The functions whose proved lines hold whenever they are entered with arguments of the
/// kinds their parameters declare, though the program as a whole does not show that every
/// call passes such arguments.
///
/// A function qualifies when it, and every function it reaches through calls, was followed
/// to the end, passes declared kinds wherever it calls a function, returns its declared kind,
/// and makes no call from a place the analysis does not follow. Entered with arguments of
/// its declared kinds, such a function then calls each of those functions with arguments of
/// their declared kinds, by induction over the calls, and gets back values of the declared
/// kinds; a line its analysis proved holds. Each of them tests its own arguments on entry, so
/// a call from elsewhere with other kinds runs its checks.
fn trusted_functions(program: &Program, units: &[Unit]) -> HashSet<String> {
    let names: HashSet<&str> = program.functions.iter().map(|f| f.name.as_str()).collect();
    let unit_of: HashMap<&str, &Unit> = units.iter().map(|u| (u.name.as_str(), u)).collect();
    let sound = |f: &crate::ast::FnDecl| {
        unit_of.get(f.name.as_str()).is_some_and(|u| {
            u.gave_up.is_none()
                && u.goals
                    .iter()
                    .filter(|g| matches!(g.kind, GoalKind::ArgKinds | GoalKind::RetKind))
                    .all(|g| matches!(g.status, GoalStatus::Proved))
        }) && unfollowed_in(&f.body, &[], &names).is_empty()
    };
    let good: HashSet<&str> = program
        .functions
        .iter()
        .filter(|f| sound(f))
        .map(|f| f.name.as_str())
        .collect();
    let callees: HashMap<&str, HashSet<String>> = program
        .functions
        .iter()
        .map(|f| (f.name.as_str(), calls_in(&f.body, &names)))
        .collect();
    let mut out = HashSet::new();
    for f in &program.functions {
        let mut seen: HashSet<&str> = HashSet::new();
        let mut todo = vec![f.name.as_str()];
        let mut all_good = true;
        while let Some(name) = todo.pop() {
            if !seen.insert(name) {
                continue;
            }
            if !good.contains(name) {
                all_good = false;
                break;
            }
            if let Some(next) = callees.get(name) {
                todo.extend(next.iter().map(String::as_str));
            }
        }
        if all_good {
            out.insert(f.name.clone());
        }
    }
    out
}

/// Every unit of the program, analysed: its functions, then its top-level statements.
fn analyse(program: &Program, overflow: bool, work: Option<u64>) -> Vec<Unit> {
    let mut prover = Prover::new(program);
    prover.overflow_goals = overflow;
    prover.program_left = work;
    let mut units = Vec::with_capacity(program.functions.len() + 1);
    for f in &program.functions {
        units.push(prover.function(f));
    }
    units.push(prover.script(&program.top_stmts));
    units
}

/// The lines of `program` (whose bodies still hold their marker calls) that are proved to
/// hold whenever the program runs.
///
/// A proof reads a parameter as the kind of value it is declared to be, and nothing checks
/// a declared type when the program runs. So lines are given out only for a program in which
/// every call the analysis sees passes values of the declared kinds, every `return` gives the
/// declared kind, and no call is made from a place the analysis does not follow. In such a
/// program the declared kinds hold in every run (by induction over the calls, starting from
/// the script itself, whose values are what they are), and then so does every proved line.
pub(crate) fn proved_lines(program: &Program) -> ProvedLines {
    let mut out = ProvedLines::default();
    if !has_marks(program) || !program.routes.is_empty() || !program.views.is_empty() {
        return out;
    }
    let units = analyse(program, false, Some(RUN_WORK));
    let clean = units.iter().all(|u| {
        u.gave_up.is_none()
            && u.goals
                .iter()
                .filter(|g| matches!(g.kind, GoalKind::ArgKinds | GoalKind::RetKind))
                .all(|g| matches!(g.status, GoalStatus::Proved))
    });
    let whole = clean && unfollowed_calls(program).is_empty();
    // A line is proved when every goal about it is. Goals about a loop line are asked only
    // where the loop stands (a unit that follows a function into a call assumes that
    // function's loop lines: they are proved there or checked when the program runs).
    let mut lines: HashMap<(u8, usize), (bool, String)> = HashMap::new();
    for u in &units {
        for g in &u.goals {
            if g.decl_line == 0 {
                continue;
            }
            let class = match g.kind {
                GoalKind::Ensures => 0u8,
                GoalKind::InvEntry | GoalKind::InvKept => 1,
                GoalKind::Bounded | GoalKind::Decreases => 2,
                _ => continue,
            };
            let entry = lines
                .entry((class, g.decl_line))
                .or_insert_with(|| (true, u.name.clone()));
            entry.0 &= matches!(g.status, GoalStatus::Proved);
        }
    }
    // Checking a line computes its numbers: where they may leave 64 bits the check can stop
    // the program, so it stays.
    let may_overflow: HashSet<usize> = units
        .iter()
        .flat_map(|u| &u.goals)
        .filter(|g| g.kind == GoalKind::LineFits && !matches!(g.status, GoalStatus::Proved))
        .map(|g| g.decl_line)
        .collect();
    if !whole {
        // Not every call in the program is shown to pass the declared kinds: a function whose
        // reach is sound keeps its proved lines, checked only when a call passes other kinds.
        let trusted = trusted_functions(program, &units);
        let mut guarded: HashSet<String> = HashSet::new();
        for ((class, line), (proved, unit)) in lines {
            if !proved || may_overflow.contains(&line) || !trusted.contains(&unit) {
                continue;
            }
            match class {
                0 => {
                    out.guarded_ensures.insert((unit.clone(), line));
                }
                1 => {
                    out.guarded_loops.insert(line);
                }
                _ => continue,
            }
            guarded.insert(unit);
        }
        for u in &units {
            if guarded.contains(&u.name) {
                let tested = u
                    .params
                    .iter()
                    .filter(|(_, kind)| {
                        matches!(
                            kind.as_str(),
                            "Int" | "Bool" | "List" | "List[Int]" | "String"
                        )
                    })
                    .cloned()
                    .collect();
                out.guards.insert(u.name.clone(), tested);
            }
        }
        return out;
    }
    for ((class, line), (proved, unit)) in lines {
        if !proved || may_overflow.contains(&line) {
            continue;
        }
        if class == 0 {
            out.ensures.insert((unit, line));
        } else {
            out.loops.insert(line);
        }
    }
    // A `while` condition runs before the loop lines are checked, at the head of every pass
    // and where the loop ends, but it is read at a head where they are assumed. A call in it
    // is proved to meet its `requires` only as far as those loop lines hold: where one of
    // them is not proved, the calls on the loop's own line keep their checks.
    let unsure_heads: HashSet<(&str, usize)> = units
        .iter()
        .flat_map(|u| {
            u.goals
                .iter()
                .filter(|g| {
                    matches!(g.kind, GoalKind::InvEntry | GoalKind::InvKept)
                        && !matches!(g.status, GoalStatus::Proved)
                })
                .map(move |g| (u.name.as_str(), g.line))
        })
        .collect();
    // A `requires` line needs no check when every call of the function is proved to meet it.
    for f in &program.functions {
        let (lines, _) = prove::split_lines(&f.body);
        for (_, _, decl) in &lines.requires {
            let mut sites = 0usize;
            let mut all = true;
            for u in &units {
                for g in &u.goals {
                    if g.kind == GoalKind::Requires
                        && g.decl_line == *decl
                        && g.callee.as_deref() == Some(f.name.as_str())
                    {
                        sites += 1;
                        all &= matches!(g.status, GoalStatus::Proved)
                            && !unsure_heads.contains(&(u.name.as_str(), g.line));
                    }
                }
            }
            if all && sites > 0 && !may_overflow.contains(decl) {
                out.requires.insert((f.name.clone(), *decl));
            }
        }
    }
    out
}

/// Options of [`prove_source`].
#[derive(Clone, Copy, Debug, Default)]
pub struct ProveOptions {
    /// How the functions that are not proved are called with made-up input.
    pub test: TestOptions,
    /// Whether faults are planted in the proved functions to see what their lines notice.
    pub faults: bool,
}

/// The program with the marker calls of its contract and loop lines left in place.
fn parse_marked(source: &str) -> Result<Program, LangError> {
    desugar::set_marks_kept(true);
    let parsed = crate::lexer::lex(source).and_then(|tokens| crate::parser::parse(&tokens));
    desugar::set_marks_kept(false);
    parsed
}

fn describe_inputs(unit: &Unit) -> String {
    // `Int x, lo, hi; List xs`
    let mut groups: Vec<(String, Vec<String>)> = Vec::new();
    for (name, kind) in &unit.params {
        let kind = if kind.is_empty() { "untyped" } else { kind };
        match groups.last_mut() {
            Some((k, names)) if k == kind => names.push(name.clone()),
            _ => groups.push((kind.to_string(), vec![name.clone()])),
        }
    }
    groups
        .into_iter()
        .map(|(kind, names)| format!("{kind} {}", names.join(", ")))
        .collect::<Vec<_>>()
        .join("; ")
}

/// Proves what can be proved about the functions of `source` and tests the rest: the
/// `example` lines are run, every function with contract or loop lines is analysed, and
/// every function with `requires` or `ensures` lines is also called with made-up input as
/// `ahsare test` does.
pub fn prove_source(source: &str, opts: &ProveOptions) -> ProveReport {
    // The analysis first: what it settles for every input needs no test call.
    let marked = parse_marked(source);
    let mut units: Vec<(String, Unit)> = Vec::new();
    if let Ok(marked) = &marked {
        let mut prover = Prover::new(marked);
        for f in &marked.functions {
            if desugar::generated_fn(&f.name) || desugar::hidden_fn(&f.name) {
                continue;
            }
            let (lines, body) = prove::split_lines(&f.body);
            let has_contract = !lines.requires.is_empty() || !lines.ensures.is_empty();
            if has_contract || has_loop_lines(body) {
                units.push((f.name.clone(), prover.function(f)));
            }
        }
        // A function that calls one declared below it was read before that one was known
        // to be free of errors: read it once more.
        for _ in 0..2 {
            let mut again = false;
            for (name, unit) in &mut units {
                let settled_since = unit
                    .waits_on
                    .iter()
                    .any(|callee| prover.is_error_free(callee) || prover.is_in_range(callee));
                if !settled_since {
                    continue;
                }
                if let Some(f) = marked.functions.iter().find(|f| f.name == *name) {
                    *unit = prover.function(f);
                    again = true;
                }
            }
            if !again {
                break;
            }
        }
    }
    let settled: HashSet<String> = units
        .iter()
        .filter(|(_, u)| {
            let s = summarise(String::new(), 0, u, false, None, 0, None);
            s.status == "proved" && s.no_error
        })
        .map(|(name, _)| name.clone())
        .collect();
    let mut tested = test_source_but(source, &opts.test, &settled);
    // A script that does not end within the test budget cannot be used to try inputs, and
    // says nothing about the functions: what is proved stands, the rest stays open.
    let script_too_long = tested
        .error
        .as_ref()
        .is_some_and(|(e, _)| e.to_string().contains(crate::error::TEST_BUDGET));
    if script_too_long && marked.is_ok() {
        tested.error = None;
    }
    let mut report = ProveReport {
        error: tested.error,
        script_stopped: tested.script_stopped,
        examples: tested.examples,
        functions: Vec::new(),
        seed: opts.test.seed,
    };
    if report.error.is_some() {
        return report;
    }
    let marked = match marked {
        Ok(p) => p,
        Err(e) => {
            report.error = Some((e, crate::error::fault_line()));
            return report;
        }
    };
    if script_too_long {
        for (name, unit) in &units {
            let Some(f) = marked.functions.iter().find(|f| f.name == *name) else {
                continue;
            };
            let (lines, _) = prove::split_lines(&f.body);
            report.functions.push(summarise(
                f.name.clone(),
                f.line,
                unit,
                !lines.requires.is_empty(),
                None,
                0,
                Some(
                    "the script itself takes too long to run here, so no input was tried"
                        .to_string(),
                ),
            ));
        }
        if opts.faults {
            plant_all(&marked, &mut report, opts);
        }
        crate::error::clear_fault();
        return report;
    }
    // The running program, to try what the solver proposes. Its calls are bounded by the
    // step budget, like the calls of `ahsare test`.
    let mut interp = match crate::contracts::start_for_tests(source, opts.test.steps) {
        Ok((interp, _)) => interp,
        Err(error) => {
            report.error = Some(error);
            return report;
        }
    };
    interp.clear_logs();
    let running = interp.program().clone();
    for (name, unit) in &units {
        let Some(f) = marked.functions.iter().find(|f| f.name == *name) else {
            continue;
        };
        let (lines, _) = prove::split_lines(&f.body);
        let test = tested.functions.iter().find(|t| t.name == f.name);
        let mut counterexample = test.and_then(|t| t.counterexample.clone());
        // What the solver proposes counts only once the program has been run on it.
        if counterexample.is_none() && f.capabilities == ahsare_ast::CapabilityMask::PURE {
            let has_pre = running
                .functions
                .iter()
                .any(|p| p.name.strip_prefix(PRE_FN_PREFIX) == Some(f.name.as_str()));
            let mut hunt = Hunt::new(&mut interp, &f.name, has_pre, opts.test.steps);
            'goals: for g in &unit.goals {
                let GoalStatus::Refuted(candidates) = &g.status else {
                    continue;
                };
                // A number that leaves 64 bits stops the program the way a size limit does:
                // it is reported with the claim, not as a failure, so it needs no run.
                if g.kind == GoalKind::Overflow {
                    continue;
                }
                for args in candidates {
                    if !hunt.allowed(args) {
                        continue;
                    }
                    if let found @ Outcome::Broke { .. } = hunt.call(args) {
                        let (args, found) = hunt.shrink(args.clone(), found);
                        if let Outcome::Broke {
                            kind,
                            message,
                            line,
                        } = found
                        {
                            counterexample = Some(Counterexample {
                                call: written_call(&f.name, &args),
                                kind,
                                message,
                                line,
                                file: None,
                                note: None,
                            });
                            break 'goals;
                        }
                    }
                }
            }
        }
        report.functions.push(summarise(
            f.name.clone(),
            f.line,
            unit,
            !lines.requires.is_empty(),
            counterexample,
            test.map_or(0, |t| t.calls),
            test.and_then(|t| t.reason.clone()),
        ));
    }
    if opts.faults {
        // The changed bodies run in a program of their own: without the script's statements
        // where those stopped, as for the functions themselves.
        let bare = report
            .script_stopped
            .is_some()
            .then(|| crate::contracts::without_script(source))
            .flatten()
            .and_then(|bare| parse_marked(&bare).ok());
        plant_all(bare.as_ref().unwrap_or(&marked), &mut report, opts);
    }
    crate::error::clear_fault();
    report
}

/// Most faults planted in one function.
const MOST_FAULTS: usize = 40;
/// Calls tried to tell a changed body from the original.
const WITNESS_CALLS: usize = 400;
/// Steps one such call may take, and all the calls for one fault together: a function that
/// loops long is tried on fewer inputs, not for longer.
const WITNESS_CALL_STEPS: u64 = 20_000;
const WITNESS_STEPS: u64 = 600_000;

/// A planted fault after which every line of the function is still proved.
struct Unnoticed {
    /// Which function of the report (and, by name, of the program).
    function: usize,
    /// The place of the fault.
    fault: crate::prove_faults::Fault,
    /// The changed body.
    body: Vec<crate::ast::Stmt>,
}

/// Plants faults in every proved function of `report`, one at a time, and asks of each
/// changed body what was asked of the original. A fault is noticed when a line is no longer
/// proved (or the "no error" or "in range" claim is gone); for the others a call is looked
/// for on which the changed body does something else than the original.
fn plant_all(marked: &Program, report: &mut ProveReport, opts: &ProveOptions) {
    let free: Vec<String> = report
        .functions
        .iter()
        .filter(|f| f.no_error)
        .map(|f| f.name.clone())
        .collect();
    let ranged: Vec<String> = report
        .functions
        .iter()
        .filter(|f| f.in_range)
        .map(|f| f.name.clone())
        .collect();
    let mut open = Vec::new();
    for at in 0..report.functions.len() {
        let original = &report.functions[at];
        if original.status != "proved" || original.no_input {
            continue;
        }
        let Some(index) = marked
            .functions
            .iter()
            .position(|f| f.name == original.name)
        else {
            continue;
        };
        let places = crate::prove_faults::places(&marked.functions[index].body);
        let chosen = crate::prove_faults::spread(places.len(), MOST_FAULTS);
        let mut found = FaultReport {
            planted: chosen.len(),
            noticed: 0,
            by_example: 0,
            unnoticed: Vec::new(),
        };
        for k in chosen {
            let mut changed = marked.clone();
            crate::prove_faults::plant(&mut changed.functions[index].body, k);
            let mut prover = Prover::new(&changed);
            prover.trust_error_free(free.iter().filter(|n| **n != original.name).cloned());
            prover.trust_in_range(ranged.iter().filter(|n| **n != original.name).cloned());
            let unit = prover.function(&changed.functions[index]);
            let s = summarise(
                String::new(),
                0,
                &unit,
                original.has_requires,
                None,
                0,
                None,
            );
            if s.status == "proved"
                && s.lines.len() == original.lines.len()
                && (s.no_error || !original.no_error)
                && (s.in_range || !original.in_range)
            {
                open.push(Unnoticed {
                    function: at,
                    fault: places[k].clone(),
                    body: std::mem::take(&mut changed.functions[index].body),
                });
            } else {
                found.noticed += 1;
            }
        }
        report.functions[at].faults = Some(found);
    }
    let witnesses = witnesses(marked, report, &open, opts);
    for (u, told) in open.into_iter().zip(witnesses) {
        if let Some(faults) = &mut report.functions[u.function].faults {
            if matches!(told, Told::Example) {
                faults.by_example += 1;
                continue;
            }
            faults.unnoticed.push(UnnoticedFault {
                line: u.fault.line,
                file: None,
                what: u.fault.what,
                tried: !matches!(told, Told::Untried),
                example: match &told {
                    Told::Differs(_, example) => example.clone(),
                    _ => None,
                },
                witness: match told {
                    Told::Differs(call, _) => Some(call),
                    _ => None,
                },
            });
        }
    }
}

/// The name the changed body number `n` runs under, beside the original.
fn fault_name(n: usize) -> String {
    format!("__fault_{n}")
}

/// The name of the function that calls `name` and gives back what it returned together with
/// what it left in its arguments.
fn probe_name(name: &str) -> String {
    format!("__probe_{name}")
}

/// Whether a call of `f` can come back to `f` through another function. The changed body
/// runs beside the original under a name of its own; that is the same program only when the
/// function is reached again through nothing but its own calls of itself.
fn comes_back(program: &Program, f: &crate::ast::FnDecl) -> bool {
    let callees = |f: &crate::ast::FnDecl| -> Vec<String> {
        let mut body = f.body.clone();
        let mut names = Vec::new();
        desugar::walk_stmts(&mut body, &mut |e| {
            if let crate::ast::Expr::Call { name, .. } = e {
                names.push(name.clone());
            }
        });
        names
    };
    let mut seen: HashSet<String> = HashSet::new();
    let mut todo: Vec<String> = callees(f).into_iter().filter(|n| *n != f.name).collect();
    while let Some(name) = todo.pop() {
        if !seen.insert(name.clone()) {
            continue;
        }
        let Some(g) = program.functions.iter().find(|g| g.name == name) else {
            continue;
        };
        for callee in callees(g) {
            if callee == f.name {
                return true;
            }
            todo.push(callee);
        }
    }
    false
}

/// What running a changed body beside the original told about it.
#[derive(Clone, Debug)]
enum Told {
    /// Nothing could be run.
    Untried,
    /// Every call tried gave what the original gives.
    Same,
    /// A call that gives something else, in words, and the `example` line that says so.
    Differs(String, Option<String>),
    /// An `example` line that holds for the original does not hold for the changed body.
    Example,
}

/// For every fault no line notices: whether an `example` line notices it, and otherwise a
/// call on which the changed body does something else than the original.
///
/// All changed bodies run in one program, each under a name of its own beside the original,
/// so the script is run once however many faults there are.
fn witnesses(
    marked: &Program,
    report: &ProveReport,
    open: &[Unnoticed],
    opts: &ProveOptions,
) -> Vec<Told> {
    let mut found = vec![Told::Untried; open.len()];
    let mut arena = marked.clone();
    let mut probes = String::new();
    let mut probed: HashSet<&str> = HashSet::new();
    // Per fault: whether its changed body is in the program, whether calls can be made up
    // for it, and the `example` lines that call the function (as written, and changed).
    let mut twinned = vec![false; open.len()];
    let mut callable = vec![false; open.len()];
    let mut examples: Vec<Vec<(String, String)>> = vec![Vec::new(); open.len()];
    let calls = |f: &crate::ast::FnDecl, callee: &str| {
        let mut body = f.body.clone();
        let mut calls = false;
        desugar::walk_stmts(&mut body, &mut |e| {
            calls |= matches!(e, crate::ast::Expr::Call { name, .. } if name == callee);
        });
        calls
    };
    let renamed = |f: &crate::ast::FnDecl, from: &str, to: &str, name: String| {
        let mut changed = f.clone();
        desugar::walk_stmts(&mut changed.body, &mut |e| {
            if let crate::ast::Expr::Call { name: called, .. } = e {
                if called == from {
                    *called = to.to_string();
                }
            }
        });
        changed.name = name;
        changed
    };
    for (n, u) in open.iter().enumerate() {
        let name = report.functions[u.function].name.as_str();
        let Some(f) = marked.functions.iter().find(|f| f.name == name) else {
            continue;
        };
        if comes_back(marked, f) {
            continue;
        }
        twinned[n] = true;
        let twin = fault_name(n);
        let mut changed = f.clone();
        changed.body = u.body.clone();
        arena
            .functions
            .push(renamed(&changed, name, &twin, twin.clone()));
        for example in &marked.functions {
            if example.name.starts_with(desugar::EXAMPLE_FN_PREFIX) && calls(example, name) {
                let copy = format!("{twin}{}", example.name);
                arena
                    .functions
                    .push(renamed(example, name, &twin, copy.clone()));
                examples[n].push((example.name.clone(), copy));
            }
        }
        if f.capabilities != ahsare_ast::CapabilityMask::PURE
            || crate::contracts::sample_args(f, 1, 0).is_none()
        {
            continue;
        }
        callable[n] = true;
        let params: Vec<String> = (0..f.params.len()).map(|i| format!("p{i}")).collect();
        let params = params.join(", ");
        let mut probe = |called: &str| {
            probes.push_str(&format!(
                "fn {}({params}):\n    r = {called}({params})\n    return [r, {params}]\n",
                probe_name(called)
            ));
        };
        if probed.insert(name) {
            probe(name);
        }
        probe(&twin);
    }
    if !twinned.contains(&true) {
        return found;
    }
    let Ok(parsed) = crate::lexer::lex(&probes).and_then(|t| crate::parser::parse(&t)) else {
        return found;
    };
    arena.functions.extend(parsed.functions);
    desugar::set_steps_counted(true);
    desugar::weave(&mut arena);
    crate::stdlib::set_fuel(opts.test.steps.saturating_mul(50));
    let started = AhsareInterpreter::from_program(arena);
    desugar::set_steps_counted(false);
    crate::stdlib::set_fuel(u64::MAX);
    let Ok(mut interp) = started else {
        return found;
    };
    interp.clear_logs();
    // Whether an `example` function says its line holds.
    let holds = |interp: &mut AhsareInterpreter, name: &str| {
        crate::error::clear_fault();
        crate::stdlib::set_fuel(opts.test.steps);
        let result = interp.eval_fn(name, &[]);
        crate::stdlib::set_fuel(u64::MAX);
        interp.clear_logs();
        matches!(&result, Ok(crate::Value::List(items)) if matches!(items.first(), Some(crate::Value::Bool(true))))
    };
    for (n, u) in open.iter().enumerate() {
        if !twinned[n] {
            continue;
        }
        if examples[n]
            .iter()
            .any(|(written, changed)| holds(&mut interp, written) && !holds(&mut interp, changed))
        {
            found[n] = Told::Example;
            continue;
        }
        if !callable[n] {
            continue;
        }
        let name = report.functions[u.function].name.as_str();
        let Some(f) = marked.functions.iter().find(|f| f.name == name) else {
            continue;
        };
        let twin = fault_name(n);
        // The same arguments twice, as values of their own: a call may change a list.
        let (Some(ours), Some(theirs)) = (
            crate::contracts::sample_args(f, WITNESS_CALLS, opts.test.seed),
            crate::contracts::sample_args(f, WITNESS_CALLS, opts.test.seed),
        ) else {
            continue;
        };
        let (here, there) = (probe_name(name), probe_name(&twin));
        let mut left = WITNESS_STEPS;
        let mut call = |interp: &mut AhsareInterpreter, name: &str, args: &[crate::Value]| {
            crate::error::clear_fault();
            let allowed = left.min(WITNESS_CALL_STEPS).min(opts.test.steps);
            crate::stdlib::set_fuel(allowed);
            let result = interp.eval_fn(name, args);
            left -= allowed - crate::stdlib::fuel().min(allowed);
            crate::stdlib::set_fuel(u64::MAX);
            interp.clear_logs();
            (result, left == 0)
        };
        for (a, b) in ours.iter().zip(&theirs) {
            let (was, spent) = call(&mut interp, &here, a);
            if spent {
                break;
            }
            // An input the `requires` lines turn away says nothing.
            if matches!(&was, Err(LangError::RuntimeError(m)) if m.starts_with(crate::error::REQUIRES_FAILED))
            {
                continue;
            }
            let (is, spent) = call(&mut interp, &there, b);
            if spent {
                break;
            }
            let (Some(was), Some(is)) = (outcome(&was, &twin, name), outcome(&is, &twin, name))
            else {
                continue;
            };
            // From here on a call has been tried.
            found[n] = Told::Same;
            if let Some(differs) = difference(f, &was, &is) {
                let call = written_call(name, a);
                found[n] = Told::Differs(
                    format!("then {call} {differs}"),
                    example_for(&call, &was, &is),
                );
                break;
            }
        }
    }
    found
}

/// How a probed call came out: what the function returned and what it left in its
/// arguments, or the words of how it stopped. `None` when the call says nothing about the
/// function (it ran into the step budget or a size limit).
fn outcome(
    result: &Result<crate::Value, LangError>,
    twin: &str,
    name: &str,
) -> Option<Result<Vec<String>, String>> {
    match result {
        Ok(crate::Value::List(items)) => Some(Ok(items
            .iter()
            .map(|item| crate::contracts::written(&item))
            .collect())),
        Ok(_) => None,
        Err(LangError::Raised(m)) => Some(Err(format!("raises {m:?}"))),
        Err(e) => {
            let message = match e {
                LangError::RuntimeError(m) => m.clone(),
                other => other.to_string(),
            };
            if message.starts_with(crate::error::TEST_BUDGET)
                || (crate::error::unrecoverable_message(&message)
                    && !crate::error::contract_message(&message))
            {
                return None;
            }
            let head = message.split("; here").next().unwrap_or(&message);
            Some(Err(format!("stops with `{}`", head.replace(twin, name))))
        }
    }
}

/// The condition of an `example` line the function as written meets and the changed body
/// does not: the call with the value that comes back. `None` when the function as written
/// stops on the call, returns nothing, or the two differ only in what they leave in a list.
fn example_for(
    call: &str,
    was: &Result<Vec<String>, String>,
    is: &Result<Vec<String>, String>,
) -> Option<String> {
    let value = was.as_ref().ok()?.first()?;
    let differs = match is {
        Ok(is) => is.first() != Some(value),
        Err(_) => true,
    };
    // A value that cannot be written back as it is (nothing, not a number) makes no line.
    let writable = value != "()" && !value.contains("NaN") && !value.contains("inf");
    (differs && writable).then(|| format!("{call} == {value}"))
}

/// What the changed body did differently, in words; `None` when it did the same.
fn difference(
    f: &crate::ast::FnDecl,
    was: &Result<Vec<String>, String>,
    is: &Result<Vec<String>, String>,
) -> Option<String> {
    match (was, is) {
        (Ok(was), Ok(is)) => {
            if was.first() != is.first() {
                return Some(format!("returns {}, not {}", is.first()?, was.first()?));
            }
            let at = (1..was.len().min(is.len())).find(|&i| was[i] != is[i])?;
            Some(format!(
                "leaves `{}` as {}, not {}",
                f.params.get(at - 1)?.name,
                is[at],
                was[at]
            ))
        }
        (Ok(was), Err(is)) => Some(format!("{is}; it returned {}", was.first()?)),
        (Err(was), Ok(is)) => Some(format!("returns {}; the function {was}", is.first()?)),
        (Err(was), Err(is)) => (was != is).then(|| format!("{is}; the function {was}")),
    }
}

/// Most `example` lines [`with_example_lines`] adds to one function.
const EXAMPLES_PER_FUNCTION: usize = 6;

/// `source` (the file that was given to [`prove_source`] with `faults` on) with an `example`
/// line for every fault of `report` that no line notices and a call shows: the line states
/// what the function as written returns on that call, so the fault is noticed from then on.
/// Returns the new text and the lines added, as `(function, condition)`. Functions of
/// imported files are left alone, and so is a line the function already has.
pub fn with_example_lines(source: &str, report: &ProveReport) -> (String, Vec<(String, String)>) {
    const WORDS: &[(&str, bool)] = &[
        ("requires", false),
        ("ensures", false),
        ("example", false),
        ("gerektirir", true),
        ("sağlar", true),
        ("örnek", true),
    ];
    let code = |line: &str| line.split('#').next().unwrap_or("").trim_end().to_string();
    let mut lines: Vec<String> = source.lines().map(str::to_string).collect();
    let mut added = Vec::new();
    // From the last function up, so that the line numbers of the report stay true.
    let mut functions: Vec<&ProvedFunction> = report
        .functions
        .iter()
        .filter(|f| f.file.is_none() && f.line >= 1 && f.line <= lines.len())
        .collect();
    functions.sort_by_key(|f| std::cmp::Reverse(f.line));
    for f in functions {
        let Some(faults) = &f.faults else { continue };
        let mut wanted: Vec<&str> = Vec::new();
        for u in &faults.unnoticed {
            if let (None, Some(e)) = (&u.file, &u.example) {
                if !wanted.contains(&e.as_str()) && wanted.len() < EXAMPLES_PER_FUNCTION {
                    wanted.push(e);
                }
            }
        }
        if wanted.is_empty() {
            continue;
        }
        // The header may run over several lines: it ends with the first `:` at a line's end.
        let Some(head_end) = (f.line - 1..lines.len()).find(|&i| code(&lines[i]).ends_with(':'))
        else {
            continue;
        };
        // The first line of the body that is not empty or a comment.
        let Some(first) = (head_end + 1..lines.len()).find(|&i| !code(&lines[i]).trim().is_empty())
        else {
            continue;
        };
        let indent: String = lines[first]
            .chars()
            .take_while(|c| c.is_whitespace())
            .collect();
        if indent.is_empty() {
            continue;
        }
        let first_word = lines[first].trim_start().split(' ').next().unwrap_or("");
        let turkish = match WORDS.iter().find(|(w, _)| *w == first_word) {
            Some((_, turkish)) => *turkish,
            None => !matches!(
                lines[f.line - 1].trim_start().split(' ').next(),
                Some("fn" | "def" | "pub")
            ),
        };
        let word = if turkish { "örnek" } else { "example" };
        // The head of the body: its contract lines. A line that is there already stays one.
        let head: Vec<String> = (first..lines.len())
            .map(|i| lines[i].trim().to_string())
            .take_while(|l| WORDS.iter().any(|(w, _)| l.starts_with(&format!("{w} "))))
            .collect();
        // After the lines the head has, so that what the function says stays on top.
        let mut at = first + head.len();
        let mut here = Vec::new();
        for e in wanted {
            let has = head.iter().any(|l| {
                WORDS
                    .iter()
                    .any(|(w, _)| l.strip_prefix(&format!("{w} ")) == Some(e))
            });
            if has {
                continue;
            }
            lines.insert(at, format!("{indent}{word} {e}"));
            at += 1;
            here.push((f.name.clone(), e.to_string()));
        }
        // Functions are walked from the last one up; the list reads from the top down.
        here.append(&mut added);
        added = here;
    }
    let mut text = lines.join("\n");
    if source.ends_with('\n') {
        text.push('\n');
    }
    (text, added)
}

/// The verdict on one function from its goals.
fn summarise(
    name: String,
    line: usize,
    unit: &Unit,
    has_requires: bool,
    counterexample: Option<Counterexample>,
    calls: usize,
    test_reason: Option<String>,
) -> ProvedFunction {
    let followed = unit.gave_up.is_none();
    let mut lines: Vec<ProvedLine> = Vec::new();
    let mut seen: Vec<(&'static str, usize)> = Vec::new();
    for g in &unit.goals {
        let kind = match g.kind {
            GoalKind::Ensures => "ensures",
            GoalKind::InvEntry | GoalKind::InvKept => "invariant",
            GoalKind::Bounded | GoalKind::Decreases => "decreases",
            _ => continue,
        };
        if seen.contains(&(kind, g.decl_line)) {
            continue;
        }
        seen.push((kind, g.decl_line));
        let proved = followed
            && unit
                .goals
                .iter()
                .filter(|o| {
                    o.decl_line == g.decl_line
                        && match kind {
                            "ensures" => o.kind == GoalKind::Ensures,
                            "invariant" => matches!(o.kind, GoalKind::InvEntry | GoalKind::InvKept),
                            _ => matches!(o.kind, GoalKind::Bounded | GoalKind::Decreases),
                        }
                })
                .all(|o| matches!(o.status, GoalStatus::Proved));
        lines.push(ProvedLine {
            kind,
            text: g.text.clone(),
            line: g.decl_line,
            file: None,
            status: if proved { "proved" } else { "open" },
        });
    }
    lines.sort_by_key(|l| l.line);
    let errors_ruled_out = unit.error_free();
    let in_range = followed && unit.numbers_fit();
    let lines_proved = lines.iter().all(|l| l.status == "proved");
    let no_error = errors_ruled_out && lines_proved;
    let status = if counterexample.is_some() {
        "failed"
    } else if followed && lines_proved && (!lines.is_empty() || no_error) {
        "proved"
    } else {
        "open"
    };
    let mut hints = unit.hints.clone();
    if status == "open" && followed {
        if lines.iter().any(|l| l.status == "open") {
            if let Some((line, names)) = unit.plain_loops.iter().find(|l| !l.1.is_empty()) {
                let names: Vec<String> = names.iter().take(4).map(|n| format!("`{n}`")).collect();
                hints.push(format!(
                    "the loop on line {line} changes {} and has no `invariant` line: write at the head of its body what every pass keeps true, and the open line can be proved from it",
                    names.join(", ")
                ));
            }
        }
        if unit.may_fail && lines.iter().any(|l| l.status == "open") {
            hints.push(
                "`prove` follows whole numbers, conditions and the lengths and indexes of lists and texts; a line about what a text holds, floats, maps or records stays open and is tested instead".to_string(),
            );
        }
    }
    let reason = unit
        .gave_up
        .clone()
        .or(if status == "open" { test_reason } else { None });
    ProvedFunction {
        name,
        line,
        file: None,
        status,
        inputs: describe_inputs(unit),
        has_requires,
        lines,
        no_error,
        in_range,
        counterexample,
        calls,
        reason,
        hints,
        faults: None,
        no_input: unit.no_input && status == "proved",
        loops_end: if followed {
            unit.found_measures
                .iter()
                .filter(|(l, _)| !unit.open_loops.contains(l))
                .map(|(line, amount)| LoopEnd {
                    line: *line,
                    file: None,
                    amount: amount.clone(),
                })
                .collect()
        } else {
            Vec::new()
        },
    }
}

impl ProveReport {
    /// Functions and examples that failed.
    pub fn failed(&self) -> usize {
        self.examples.iter().filter(|e| !e.ok).count()
            + self
                .functions
                .iter()
                .filter(|f| f.status == "failed")
                .count()
    }

    /// Functions whose every line is proved.
    pub fn proved(&self) -> usize {
        self.functions
            .iter()
            .filter(|f| f.status == "proved")
            .count()
    }

    /// Functions that are neither proved nor broken.
    pub fn open(&self) -> usize {
        self.functions.iter().filter(|f| f.status == "open").count()
    }

    /// Whether the program started and nothing failed.
    pub fn ok(&self) -> bool {
        self.error.is_none() && self.failed() == 0
    }

    /// Turns the lines and names of the joined source of a program with imports into those
    /// of its files.
    pub fn relocate(&mut self, bundle: &crate::SourceBundle) {
        crate::contracts::relocate_stopped(&mut self.script_stopped, bundle);
        let place = |line: usize| {
            let (file, local) = bundle.locate(line);
            (local, (file != bundle.entry()).then(|| file.to_string()))
        };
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
            for l in &mut f.lines {
                (l.line, l.file) = place(l.line);
            }
            for l in &mut f.loops_end {
                (l.line, l.file) = place(l.line);
            }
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
            if let Some(faults) = &mut f.faults {
                for u in &mut faults.unnoticed {
                    (u.line, u.file) = place(u.line);
                    u.witness = u.witness.as_deref().map(|w| bundle.demangle(w));
                }
            }
        }
    }

    /// The report as lines of text.
    pub fn to_text(&self) -> String {
        let locate = |file: &Option<String>, line: usize| match file {
            Some(file) => format!("{file}:{line}"),
            None => format!("line {line}"),
        };
        let mut out = crate::contracts::stopped_note(&self.script_stopped);
        if self.examples.is_empty() && self.functions.is_empty() {
            out.push_str(
                "nothing to prove: no `example` line and no function with `requires`, `ensures`, `invariant` or `decreases` lines\n",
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
        let pad = "                  ";
        for f in &self.functions {
            let every = if f.inputs.is_empty() {
                "every call".to_string()
            } else if f.has_requires {
                format!("every {} that meets `requires`", f.inputs)
            } else {
                format!("every {}", f.inputs)
            };
            match f.status {
                "proved" => {
                    out.push_str(&format!("function  proved  {}: for {every}\n", f.name));
                    for l in &f.lines {
                        out.push_str(&format!(
                            "{pad}{} {}  ({})\n",
                            l.kind,
                            l.text,
                            locate(&l.file, l.line)
                        ));
                    }
                    for l in &f.loops_end {
                        let amount = match l.amount.is_empty() {
                            true => String::new(),
                            false => format!(
                                ": `{}` is 0 or more and smaller after every pass",
                                l.amount
                            ),
                        };
                        out.push_str(&format!(
                            "{pad}the `while` loop on {} ends{amount}\n",
                            locate(&l.file, l.line)
                        ));
                    }
                    if f.no_error {
                        out.push_str(&format!(
                            "{pad}no such input stops it with an error{}\n",
                            if f.in_range {
                                ""
                            } else {
                                " (unless a number leaves 64 bits)"
                            }
                        ));
                    }
                    if f.no_input {
                        out.push_str(&format!(
                            "{pad}but no input meets the `requires` lines together, so this says nothing about any call: check them\n"
                        ));
                    }
                    if let Some(faults) = f.faults.as_ref().filter(|x| x.planted > 0) {
                        let examples = match faults.by_example {
                            0 => String::new(),
                            n => format!(", {n} more by an `example` line"),
                        };
                        if faults.unnoticed.is_empty() && faults.by_example == 0 {
                            out.push_str(&format!(
                                "{pad}faults: all {} planted faults are noticed by a line\n",
                                faults.planted
                            ));
                        } else if faults.unnoticed.is_empty() {
                            out.push_str(&format!(
                                "{pad}faults: all {} planted faults are noticed: {} by a line{examples}\n",
                                faults.planted, faults.noticed
                            ));
                        } else {
                            out.push_str(&format!(
                                "{pad}faults: {} of {} planted faults are noticed by a line{examples}; these are not:\n",
                                faults.noticed, faults.planted
                            ));
                            for u in &faults.unnoticed {
                                let shown = match &u.witness {
                                    Some(w) => w.clone(),
                                    None if u.tried => {
                                        "no call tried gives another result".to_string()
                                    }
                                    None => "no call could be tried on it".to_string(),
                                };
                                out.push_str(&format!(
                                    "{pad}  {}, {}: {shown}\n",
                                    locate(&u.file, u.line),
                                    u.what
                                ));
                                if let Some(e) = &u.example {
                                    out.push_str(&format!("{pad}      add: example {e}\n"));
                                }
                            }
                        }
                    }
                }
                "failed" => {
                    if let Some(c) = &f.counterexample {
                        out.push_str(&format!(
                            "function  FAILED  {}: counterexample {}\n",
                            f.name, c.call
                        ));
                        let at = c
                            .line
                            .map(|l| format!(" ({})", locate(&c.file, l)))
                            .unwrap_or_default();
                        out.push_str(&format!("{pad}{}{at}\n", c.message));
                        if let Some(note) = &c.note {
                            out.push_str(&format!("{pad}{note}\n"));
                        }
                    }
                }
                _ => {
                    let proved = f.lines.iter().filter(|l| l.status == "proved").count();
                    let tested = if f.calls > 0 {
                        format!("; {} test calls found no counterexample", f.calls)
                    } else {
                        String::new()
                    };
                    out.push_str(&format!(
                        "function  open    {}: {proved} of {} lines proved{tested}\n",
                        f.name,
                        f.lines.len()
                    ));
                    for l in &f.lines {
                        out.push_str(&format!(
                            "{pad}{:<7} {} {}  ({})\n",
                            l.status,
                            l.kind,
                            l.text,
                            locate(&l.file, l.line)
                        ));
                    }
                    if let Some(r) = &f.reason {
                        out.push_str(&format!("{pad}not followed: {r}\n"));
                    }
                    for h in &f.hints {
                        out.push_str(&format!("{pad}hint: {h}\n"));
                    }
                }
            }
        }
        out.push_str(&format!(
            "{} proved, {} failed, {} open\n",
            self.proved(),
            self.failed(),
            self.open()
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
                let lines: Vec<serde_json::Value> = f
                    .lines
                    .iter()
                    .map(|l| {
                        let mut o = json!({
                            "kind": l.kind,
                            "text": l.text,
                            "line": l.line,
                            "status": l.status,
                        });
                        if let Some(file) = &l.file {
                            o["file"] = json!(file);
                        }
                        o
                    })
                    .collect();
                let mut o = json!({
                    "name": f.name,
                    "line": f.line,
                    "status": f.status,
                    "for_every": f.inputs,
                    "lines": lines,
                    "no_error": f.no_error,
                    "numbers_in_range": f.in_range,
                    "test_calls": f.calls,
                });
                if let Some(file) = &f.file {
                    o["file"] = json!(file);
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
                if !f.hints.is_empty() {
                    o["hints"] = json!(f.hints);
                }
                if f.no_input {
                    o["no_input"] = json!(true);
                }
                if !f.loops_end.is_empty() {
                    o["loops_end"] = f
                        .loops_end
                        .iter()
                        .map(|l| {
                            let mut e = json!({ "line": l.line, "amount": l.amount });
                            if let Some(file) = &l.file {
                                e["file"] = json!(file);
                            }
                            e
                        })
                        .collect();
                }
                if let Some(faults) = &f.faults {
                    let not_noticed: Vec<serde_json::Value> = faults
                        .unnoticed
                        .iter()
                        .map(|u| {
                            let mut o =
                                json!({ "line": u.line, "change": u.what, "tried": u.tried });
                            if let Some(file) = &u.file {
                                o["file"] = json!(file);
                            }
                            if let Some(w) = &u.witness {
                                o["witness"] = json!(w);
                            }
                            if let Some(e) = &u.example {
                                o["example"] = json!(e);
                            }
                            o
                        })
                        .collect();
                    o["faults"] = json!({
                        "planted": faults.planted,
                        "noticed": faults.noticed,
                        "noticed_by_example": faults.by_example,
                        "not_noticed": not_noticed,
                    });
                }
                o
            })
            .collect();
        let mut out = json!({
            "kind": "prove",
            "prove_report_version": PROVE_REPORT_VERSION,
            "ok": self.ok(),
            "seed": self.seed,
            "proved": self.proved(),
            "failed": self.failed(),
            "open": self.open(),
            "examples": examples,
            "functions": functions,
        });
        if let Some((message, line)) = &self.script_stopped {
            out["script_stopped"] = json!({ "message": message, "line": line });
        }
        out
    }
}
