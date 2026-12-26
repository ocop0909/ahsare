//! The analysis behind `ahsare prove` (see `docs/DESIGN_V15.md`): it reads a function the
//! way the interpreter would run it, but on names instead of values, and asks the solver in
//! [`crate::prove_solver`] whether a contract line can be false.
//!
//! - A whole number is a sum of unknowns ([`Lin`]); a condition is a formula over them. Every
//!   other value (a text, a float, a map, a record) is only a name: nothing is known about it
//!   but which name it is.
//! - A function is followed along every path. Where paths join their states are merged, so
//!   the number of paths does not double with every `if`.
//! - A loop is cut at its head: the names it changes become unknown there, and only what its
//!   `invariant` lines say (and what [`Prover::infer`] can show by itself) is kept.
//! - A call of a function with contract lines is not followed: the caller owes the `requires`
//!   lines and gets the `ensures` lines. A small function without lines is followed.
//!
//! What it claims: [`GoalStatus::Proved`] means the solver found no whole numbers that break
//! the line, on any path; the claim is about inputs of the declared types, and about runs
//! that come back (a run that stops with an error or does not end breaks no `ensures` line).
//! [`GoalStatus::Refuted`] is only a candidate: the caller runs the program on it before
//! showing it. Everything this file does not understand makes a value unknown, which can
//! cost a proof and never makes one.

use crate::ast::{BinOp, CompoundOp, Expr, FnDecl, Program, Stmt, TypeAnn, UnaryOp};
use crate::desugar::{ENSURES_MARK, REQUIRES_MARK};
use crate::prove_solver::{solve_counting, Form, Lin, Sat, Var, VarSet};
use crate::Value;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;

/// Marker call the parser leaves for an `invariant` / `değişmez` line at the head of a loop.
pub(crate) const INVARIANT_MARK: &str = "__invariant";
/// The same for a `decreases` / `azalır` line.
pub(crate) const DECREASES_MARK: &str = "__decreases";

const I64_MIN: i128 = i64::MIN as i128;
const I64_MAX: i128 = i64::MAX as i128;
/// More elements than any list or text can have: a value takes 16 bytes or more, and no
/// machine this runs on addresses more than 2^57 bytes.
const MAX_LEN: i128 = 1 << 52;

/// Work the solver may spend on one question.
const QUERY_BUDGET: u64 = 40_000;
/// The same for a function with lines about every element: such a question carries the
/// rules spelled out at every position read, and takes a few times the work.
const RULE_QUERY_BUDGET: u64 = 200_000;
/// The question with the pair facts that touch a position made up for the goal (see
/// `query_smaller`): the one a sort's loop step needs, and the one that can take this much.
const PAIR_QUERY_BUDGET: u64 = 2_000_000;
/// The question about "the same elements" without what is spelled out about every element.
const COUNT_QUERY_BUDGET: u64 = 600_000;
/// Work the solver may spend on one function: a whole insertion sort, in order and with its
/// elements, takes about this much.
const UNIT_BUDGET: u64 = 8_000_000;
/// Statements one function may take to follow (a loop body counts again for every round of
/// [`Prover::infer`]).
const STEP_BUDGET: u64 = 40_000;
/// Depth to which functions without contract lines are followed.
const INLINE_DEPTH: usize = 3;

/// What a list is known to hold.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Elem {
    Int,
    Any,
    /// Texts of one character each (what `s.chars` gives).
    Char,
    /// Texts no longer than the text named here (the pieces `s.split()`, `s.split(sep)` and
    /// `s.lines()` give).
    Piece(Var),
}

/// A value, as far as it is known.
#[derive(Clone, Debug)]
enum SVal {
    Int(Lin),
    Bool(Form),
    /// A list at one moment: `id` names its contents, `len` is its length.
    List {
        id: u32,
        len: Lin,
        elem: Elem,
    },
    /// Any other value; equal names are the same value.
    Opaque(Var),
}

/// A function of the theory the solver does not know: its results are unknowns, and equal
/// arguments give equal results.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
enum Sym {
    /// An element of the list with this id.
    Sel(u32),
    /// Length of a value that is only a name.
    Len,
    Mul,
    Div,
    Rem,
    /// `a == b` on values that are only names: 1 or 0.
    Same,
    /// How many elements of the list with this id equal the argument.
    Count(u32),
}

/// How a list was made from another, for counting its elements (see [`Prover::count`]).
#[derive(Clone, Debug)]
enum Step {
    /// One element stored at the position.
    Write(u32, Lin),
    /// One element added at the position (the old length).
    Push(u32, Lin),
    /// The element at the position (the last) taken off.
    Pop(u32, Lin),
    /// The same elements in another order (`sort`, `reverse`).
    Same(u32),
}

/// One thing a path assumes, with the unknowns it speaks of.
#[derive(Debug)]
struct Fact {
    form: Form,
    vars: Vec<Var>,
    /// What kind of fact it is ([`TAG_PAIR`], [`TAG_INST`], or 0 for any other): a question
    /// too large for its budget is asked again without some kinds.
    tag: u8,
}

/// Everything a path assumes, in the order it was learned. Paths that split share what they
/// knew before, so copying a path costs its length and not its content.
#[derive(Clone, Debug, Default)]
struct Pc(Vec<Rc<Fact>>);

impl Pc {
    fn push(&mut self, form: Form) {
        self.push_kind(form, 0);
    }

    fn push_kind(&mut self, form: Form, tag: u8) {
        let mut vars = Vec::new();
        form.vars(&mut vars);
        vars.sort_unstable();
        vars.dedup();
        self.0.push(Rc::new(Fact { form, vars, tag }));
    }

    fn extend(&mut self, forms: impl IntoIterator<Item = Form>) {
        for f in forms {
            self.push(f);
        }
    }

    fn len(&self) -> usize {
        self.0.len()
    }

    fn last(&self) -> Option<&Form> {
        self.0.last().map(|f| &f.form)
    }

    fn pop(&mut self) {
        self.0.pop();
    }

    fn forms(&self) -> impl Iterator<Item = &Form> {
        self.0.iter().map(|f| &f.form)
    }

    /// The first `n` facts.
    fn prefix(&self, n: usize) -> Pc {
        Pc(self.0[..n].to_vec())
    }

    /// Takes the fact at `at` out, keeping the others as they are.
    fn remove(&mut self, at: usize) {
        self.0.remove(at);
    }

    /// Takes the facts after the first `n` out.
    fn split_off(&mut self, n: usize) -> Vec<Form> {
        self.0
            .split_off(n)
            .into_iter()
            .map(|f| match Rc::try_unwrap(f) {
                Ok(fact) => fact.form,
                Err(shared) => shared.form.clone(),
            })
            .collect()
    }
}

/// What one path knows.
#[derive(Clone, Debug)]
struct State {
    vars: HashMap<String, SVal>,
    /// Everything assumed on the way here.
    pc: Pc,
    /// Applications of [`Sym`]s whose "equal arguments, equal result" facts are in `pc`.
    apps: Vec<(Sym, Vec<Lin>, Var)>,
    /// Parameters that still hold the value the caller passed: two of them may be one list.
    shared: Vec<String>,
    /// The statements about every element (see [`Rule`]) this path has met, by number.
    rules: Vec<usize>,
    /// Where each of them has been spelled out already: the rule and the position (two
    /// positions for a sorted list).
    insts: Vec<(usize, Lin, Option<Lin>)>,
}

impl State {
    fn empty() -> State {
        State {
            vars: HashMap::new(),
            pc: Pc::default(),
            apps: Vec::new(),
            shared: Vec::new(),
            rules: Vec::new(),
            insts: Vec::new(),
        }
    }
}

/// Fact kinds (see [`Fact`]): "equal arguments, equal results" between two applications,
/// and a statement about every element spelled out at a position.
const TAG_PAIR: u8 = 1;
const TAG_INST: u8 = 2;
/// Set on a fact that holds on every path (made by [`Prover::push_free_kind`]): where paths
/// meet it is kept outside the "one of these paths" fact.
const TAG_FREE: u8 = 4;

/// A statement about every element of a list or every number of a range, met in a contract
/// or loop line: `all([xs[j] < target for j in 0..lo])`, `all([x != t for x in xs])`,
/// `xs == xs.sorted`.
///
/// The solver knows no "for all". The statement gets a 0-or-1 name `q` of its own, and two
/// kinds of facts tie the name to what it says. Where it is false there is a position that
/// shows it: one unknown position is made up for that when the statement is met. Where it is
/// true it holds at every position anyone asks about: the body is spelled out for each
/// position the lists it reads are read at, as those reads turn up. Both are true whatever
/// the path, so nothing is assumed by making a rule; a line only says `q == 1`.
#[derive(Clone)]
struct Rule<'p> {
    /// 1 where the body holds at every position.
    q: Var,
    /// 1 where the body can be read at every position (indexes inside their lists, no
    /// division by zero, numbers inside 64 bits); `None` when nothing in it can fail.
    readable: Option<Var>,
    kind: RuleKind<'p>,
    /// The lists whose reads call for the body: the list and what is added to the position
    /// to get the index read (`xs[j + 1]` reads at 1).
    watch: Vec<(u32, i128)>,
}

#[derive(Clone)]
enum RuleKind<'p> {
    /// `all([body for var in lo..hi])`, or over the elements of a list (`each`).
    All {
        var: &'p str,
        lo: Lin,
        hi: Lin,
        each: Option<(u32, Elem)>,
        body: &'p Expr,
        /// The statement is about the body not holding (`any([..])` is "not every element
        /// fails the body").
        negated: bool,
        /// The names as they were where the statement was met.
        env: Rc<HashMap<String, SVal>>,
    },
    /// The list `id` of length `len` is in ascending order.
    Sorted { id: u32, len: Lin },
    /// The lists `a` and `b` hold the same elements, each as many times (`a.sorted ==
    /// b.sorted`): every value is counted as often in one as in the other. Where it does not
    /// hold, a value made up for it is counted differently; where it holds, the counts are
    /// equal at every value counted in either list.
    Same { a: u32, b: u32 },
}

/// Most rules one function may meet, positions one path spells them out at, and positions a
/// new rule is spelled out at when it is met.
const MAX_RULES: usize = 48;
const MAX_INSTANCES: usize = 160;
const RULE_BACKLOG: usize = 12;

/// Whether `e` is something a statement about every element may read: numbers, names,
/// arithmetic, comparisons, `and`/`or`/`not`, a choice, an element of a named list, `len`,
/// `abs`, `min`, `max`, and such a statement inside it. Nothing in it can change anything.
fn plain_body(e: &Expr, user: &dyn Fn(&str) -> bool) -> bool {
    match e {
        Expr::IntLit(..) | Expr::BoolLit(..) | Expr::Var(..) => true,
        Expr::Unary { expr, .. } => plain_body(expr, user),
        Expr::Binary { left, right, .. } => plain_body(left, user) && plain_body(right, user),
        Expr::Cond {
            cond,
            then_expr,
            else_expr,
            ..
        } => plain_body(cond, user) && plain_body(then_expr, user) && plain_body(else_expr, user),
        Expr::Index { target, index, .. } => {
            matches!(&**target, Expr::Var(..)) && plain_body(index, user)
        }
        Expr::Call { name, args, .. } if !user(name) => match (name.as_str(), args.as_slice()) {
            ("len", [Expr::Var(..)]) => true,
            ("abs", [a]) => plain_body(a, user),
            ("min" | "max", [a, b]) => plain_body(a, user) && plain_body(b, user),
            (
                "all" | "any",
                [Expr::ListComp {
                    item,
                    vars,
                    iter,
                    cond: None,
                    ..
                }],
            ) => vars.len() == 1 && plain_body(item, user) && plain_iter(iter, user),
            _ => false,
        },
        _ => false,
    }
}

/// Whether `e` is what such a statement may run over: a range with plain ends, or a name.
fn plain_iter(e: &Expr, user: &dyn Fn(&str) -> bool) -> bool {
    match e {
        Expr::Range { start, end, .. } => plain_body(start, user) && plain_body(end, user),
        Expr::Var(..) => true,
        _ => false,
    }
}

/// Whether everything `body` does to the list `name` is to push a whole number or to store
/// one at an index: no other method, no assignment to the name, no call that is given it.
/// `ints` are names known to hold whole numbers besides those of `st` (the counters of the
/// loops around).
fn gets_only_ints(body: &[Stmt], name: &str, st: &State, ints: &[&str]) -> bool {
    fn mentions_name(e: &Expr, name: &str) -> bool {
        let mut found = false;
        visit(e, &mut |e| {
            found |= matches!(e, Expr::Var(n, _) if n == name)
        });
        found
    }
    // Reading the list (an element, its length) is fine; handing it to anything is not.
    fn only_read(e: &Expr, name: &str) -> bool {
        let mut ok = true;
        visit(e, &mut |e| match e {
            Expr::Call { name: f, args, .. } if f != "len" => {
                ok &= !args
                    .iter()
                    .any(|a| matches!(a, Expr::Var(n, _) if n == name));
            }
            Expr::MethodCall { target, .. } => {
                ok &= !matches!(&**target, Expr::Var(n, _) if n == name);
            }
            Expr::ListLit(items, _) => {
                ok &= !items
                    .iter()
                    .any(|a| matches!(a, Expr::Var(n, _) if n == name));
            }
            _ => {}
        });
        ok
    }
    // Plain arithmetic on whole numbers, the names of `ints` among them.
    fn whole(e: &Expr, st: &State, ints: &[&str]) -> bool {
        match e {
            Expr::Var(n, _) if ints.contains(&n.as_str()) => true,
            Expr::Unary {
                op: UnaryOp::Neg,
                expr,
                ..
            } => whole(expr, st, ints),
            Expr::Binary {
                op: BinOp::Add | BinOp::Sub | BinOp::Mul,
                left,
                right,
                ..
            } => whole(left, st, ints) && whole(right, st, ints),
            // An element of a list of whole numbers (where the read succeeds, which is all
            // that matters for what is pushed), and a length.
            Expr::Index { target, index, .. } if !matches!(&**index, Expr::Range { .. }) => {
                matches!(&**target, Expr::Var(n, _)
                    if matches!(st.vars.get(n), Some(SVal::List { elem: Elem::Int, .. })))
            }
            Expr::Call { name, args, .. } if name == "len" && args.len() == 1 => true,
            _ => plain_int(e, "", st),
        }
    }
    body.iter().all(|s| match s {
        Stmt::Expr {
            expr:
                Expr::MethodCall {
                    target,
                    method,
                    args,
                    ..
                },
            ..
        } if matches!(&**target, Expr::Var(n, _) if n == name) => {
            matches!(method.as_str(), "push" | "append")
                && matches!(args.as_slice(), [v] if whole(v, st, ints))
        }
        Stmt::IndexAssign {
            target: Expr::Var(n, _),
            index,
            value,
            ..
        } if n == name => whole(value, st, ints) && only_read(index, name),
        Stmt::Let { name: n, value, .. } | Stmt::Assign { name: n, value, .. } => {
            n != name && only_read(value, name) && {
                // The name itself is not handed on under another name.
                !matches!(value, Expr::Var(v, _) if v == name)
            }
        }
        Stmt::CompoundAssign { name: n, value, .. } => n != name && only_read(value, name),
        Stmt::IndexAssign { index, value, .. } => {
            only_read(index, name) && only_read(value, name) && !mentions_bare(value, name)
        }
        Stmt::FieldAssign { value, .. } => !mentions_name(value, name),
        Stmt::If {
            cond,
            then_body,
            else_body,
            ..
        } => {
            only_read(cond, name)
                && gets_only_ints(then_body, name, st, ints)
                && gets_only_ints(else_body, name, st, ints)
        }
        Stmt::While { cond, body, .. } => {
            only_read(cond, name) && gets_only_ints(body, name, st, ints)
        }
        Stmt::For {
            var, iter, body, ..
        } => {
            // The counter of a loop over a range is a whole number in its body.
            let mut inner: Vec<&str> = ints.to_vec();
            if matches!(iter, Expr::Range { .. }) {
                inner.push(var.as_str());
            } else {
                inner.retain(|n| *n != var.as_str());
            }
            only_read(iter, name) && gets_only_ints(body, name, st, &inner)
        }
        Stmt::Return { value, .. } => value.as_ref().is_none_or(|v| only_read(v, name)),
        Stmt::Expr { expr, .. } | Stmt::Raise { value: expr, .. } => only_read(expr, name),
        Stmt::Try { body, handler, .. } => {
            gets_only_ints(body, name, st, ints) && gets_only_ints(handler, name, st, ints)
        }
        Stmt::Break { .. } | Stmt::Continue { .. } => true,
    })
}

/// Whether `e` is the list `name` itself (stored as a value somewhere).
fn mentions_bare(e: &Expr, name: &str) -> bool {
    matches!(e, Expr::Var(n, _) if n == name)
}

/// Whether a line speaks of every element of something: it holds an `all([...])` or a
/// sorted claim.
fn every_element(e: &Expr) -> bool {
    let mut found = false;
    visit(e, &mut |e| match e {
        Expr::Call { name, args, .. } => {
            found |= matches!(name.as_str(), "all" | "any")
                && matches!(args.as_slice(), [Expr::ListComp { .. }]);
        }
        Expr::Binary {
            op: BinOp::Eq,
            left,
            right,
            ..
        } => found |= sorted_claim(left, right).is_some(),
        _ => {}
    });
    found
}

/// The name `xs` in `xs == xs.sorted` or `xs == sorted(xs)` (either way round; the parser
/// turns the first into the second).
fn sorted_claim<'a>(left: &'a Expr, right: &'a Expr) -> Option<&'a str> {
    let side = |plain: &'a Expr, sorted: &'a Expr| match (plain, sorted) {
        (Expr::Var(a, _), Expr::Call { name, args, .. })
            if name == "sorted" && matches!(args.as_slice(), [Expr::Var(b, _)] if a == b) =>
        {
            Some(a.as_str())
        }
        _ => None,
    };
    side(left, right).or_else(|| side(right, left))
}

/// `sorted(a) == sorted(b)` (`a.sorted == b.sorted`), not of the form `xs == xs.sorted`:
/// the two lists inside.
fn same_claim<'a>(left: &'a Expr, right: &'a Expr) -> Option<(&'a Expr, &'a Expr)> {
    let inner = |e: &'a Expr| match e {
        Expr::Call { name, args, .. } if name == "sorted" => match args.as_slice() {
            [x] => Some(x),
            _ => None,
        },
        _ => None,
    };
    Some((inner(left)?, inner(right)?))
}

/// What a block of statements leaves behind.
#[derive(Default)]
struct Out {
    normal: Vec<State>,
    returns: Vec<(State, SVal, usize)>,
    breaks: Vec<State>,
    continues: Vec<State>,
}

/// What kind of claim a goal is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) enum GoalKind {
    /// An `ensures` line holds where the function returns.
    Ensures,
    /// A call meets a `requires` line of the function it calls.
    Requires,
    /// An index is inside the list.
    Index,
    /// A divisor is not zero.
    DivZero,
    /// A list that is popped is not empty.
    Pop,
    /// A whole number stays within 64 bits.
    Overflow,
    /// The numbers a contract or loop line computes when it is checked stay within 64 bits
    /// (the line is the goal's `decl_line`). A line is read over all whole numbers, so this
    /// is asked apart: where it is not proved, checking the line can stop the program, and
    /// the check may not be left out.
    LineFits,
    /// An `invariant` line holds when the loop is reached.
    InvEntry,
    /// An `invariant` line holds again after a pass.
    InvKept,
    /// A `decreases` line: the amount is not negative when a pass starts.
    Bounded,
    /// A `decreases` line: the amount is smaller after a pass.
    Decreases,
    /// A call passes values of the kinds the parameters of the called function declare.
    ArgKinds,
    /// A `return` gives a value of the kind the function declares.
    RetKind,
}

impl GoalKind {
    /// Whether a `try` block or `a else b` takes the error of this goal.
    fn catchable(self) -> bool {
        matches!(self, GoalKind::Index | GoalKind::DivZero | GoalKind::Pop)
    }
}

/// What the solver said about a goal.
#[derive(Clone, Debug)]
pub(crate) enum GoalStatus {
    Proved,
    /// Inputs that may break it (to be run before they are shown).
    Refuted(Vec<Vec<Value>>),
    Unknown,
}

/// One claim about a function, summed over the paths it was met on.
#[derive(Clone, Debug)]
pub(crate) struct Goal {
    pub kind: GoalKind,
    /// The contract or loop line as written (empty for a goal no line states).
    pub text: String,
    /// Source line of that contract or loop line (0 when there is none).
    pub decl_line: usize,
    /// Source line the goal arises on: the `return`, the call, the operation, the loop.
    /// Goals on different lines are different goals; the report itself names the line of
    /// the contract or loop line, so this one is only read when a goal is printed.
    #[allow(dead_code)]
    pub line: usize,
    /// The function whose `requires` line a [`GoalKind::Requires`] goal is about.
    pub callee: Option<String>,
    pub status: GoalStatus,
}

/// What the analysis found for one function (or for the statements of the script).
#[derive(Clone, Debug, Default)]
pub(crate) struct Unit {
    /// Function name; empty for the top level of the script.
    pub name: String,
    pub goals: Vec<Goal>,
    /// Why the analysis stopped, when it did: nothing is claimed then.
    pub gave_up: Option<String>,
    /// An operation was met whose failure cannot be ruled out here (on a value that is only
    /// a name, or in a function that was not followed).
    pub may_fail: bool,
    /// A `raise` can be reached.
    pub raises: bool,
    /// What would let more be proved, in the order it was noticed.
    pub hints: Vec<String>,
    /// `while` loops with no `decreases` line and no amount found that shows they end.
    pub open_loops: Vec<usize>,
    /// `while` loops with no `decreases` line that were shown to end all the same: the
    /// line of each and the amount that is 0 or more and smaller after every pass.
    pub found_measures: Vec<(usize, String)>,
    /// Loops with no `invariant` line: the line of each and the names it changes.
    pub plain_loops: Vec<(usize, Vec<String>)>,
    /// The function calls itself, or a function that was not followed.
    pub calls_unknown: bool,
    /// The parameters and their declared kinds, for the report ("for every Int x").
    pub params: Vec<(String, String)>,
    /// Functions it calls that were not known to be free of errors when it was analysed.
    pub waits_on: HashSet<String>,
    /// It calls, without following it, a function whose numbers were not shown to stay
    /// inside 64 bits: an overflow in there is not ruled out here either.
    pub calls_may_overflow: bool,
    /// The `requires` lines contradict each other: no input meets them, and everything
    /// said about the function is said about no call at all.
    pub no_input: bool,
}

/// How a parameter is told to the solver, so a model can be turned back into arguments.
#[derive(Clone, Debug)]
enum ParamSym {
    Int(Var),
    Bool(Var),
    List {
        id: u32,
        len: Var,
        elem: Elem,
    },
    /// Text: a name, with a length.
    Str(Var),
    Float,
    Map,
    Unknown,
}

/// One enclosing `try` block or `a else b`.
#[derive(Default)]
struct Catch {
    /// The ways the body can fail, as far as they are known.
    fails: Vec<Form>,
    /// The body can also fail in a way that is not known.
    unknown: bool,
}

/// One contract or loop line: its condition, its text as written, its source line.
pub(crate) type Line<'p> = (&'p Expr, &'p str, usize);

/// The contract lines of one function, taken out of its body.
#[derive(Clone, Debug, Default)]
pub(crate) struct Lines<'p> {
    pub requires: Vec<Line<'p>>,
    pub ensures: Vec<Line<'p>>,
}

fn marked<'p>(s: &'p Stmt, a: &str, b: &str) -> Option<(bool, Line<'p>)> {
    let Stmt::Expr {
        expr: Expr::Call { name, args, .. },
        line,
    } = s
    else {
        return None;
    };
    let first = name == a;
    if !first && name != b {
        return None;
    }
    let cond = args.first()?;
    let text = match args.get(1) {
        Some(Expr::StrLit(t, _)) => t.as_str(),
        _ => "",
    };
    Some((first, (cond, text, *line)))
}

/// Splits the marker calls at the head of a function body from its statements.
pub(crate) fn split_lines(body: &[Stmt]) -> (Lines<'_>, &[Stmt]) {
    let mut lines = Lines::default();
    let mut at = 0;
    for s in body {
        let Some((is_requires, line)) = marked(s, REQUIRES_MARK, ENSURES_MARK) else {
            break;
        };
        if is_requires {
            lines.requires.push(line);
        } else {
            lines.ensures.push(line);
        }
        at += 1;
    }
    (lines, &body[at..])
}

/// The `invariant` and `decreases` lines at the head of a loop body, and the rest of it.
pub(crate) fn loop_lines(body: &[Stmt]) -> (Vec<Line<'_>>, Vec<Line<'_>>, &[Stmt]) {
    let mut invariants = Vec::new();
    let mut measures = Vec::new();
    let mut at = 0;
    for s in body {
        let Some((is_invariant, line)) = marked(s, INVARIANT_MARK, DECREASES_MARK) else {
            break;
        };
        if is_invariant {
            invariants.push(line);
        } else {
            measures.push(line);
        }
        at += 1;
    }
    (invariants, measures, &body[at..])
}

/// Whether `e` is plain arithmetic on whole numbers: literals, the name `var`, names that
/// hold whole numbers, `+`, `-`, `*` and a minus sign. Such an expression gives a whole
/// number or stops the program with an overflow; it cannot fail any other way.
fn plain_int(e: &Expr, var: &str, st: &State) -> bool {
    match e {
        Expr::IntLit(..) => true,
        Expr::Var(n, _) => n == var || matches!(st.vars.get(n), Some(SVal::Int(_))),
        Expr::Unary {
            op: UnaryOp::Neg,
            expr,
            ..
        } => plain_int(expr, var, st),
        Expr::Binary {
            op: BinOp::Add | BinOp::Sub | BinOp::Mul,
            left,
            right,
            ..
        } => plain_int(left, var, st) && plain_int(right, var, st),
        _ => false,
    }
}

/// Built-in functions that change none of their arguments and whose result is not followed.
const PURE_CALLS: &[&str] = &[
    "sum",
    "sorted",
    "reversed",
    "int",
    "float",
    "str",
    "round",
    "floor",
    "ceil",
    "sqrt",
    "pow",
    "__pow",
    "fmt",
    "__fmt",
    "gcd",
    "lcm",
    "even",
    "odd",
    "digits",
    "type",
    "counts",
    "zip",
    "enumerate",
    "any",
    "all",
    "contains",
    "keys",
    "values",
    "join",
    "split",
    "trim",
    "upper",
    "lower",
    "replace",
    "starts_with",
    "ends_with",
    "lines",
    "chars",
    "index",
    "find",
    "count",
    "json_encode",
    "json_decode",
    "range",
    "__pairs",
    "__unpack",
    "__by",
    "first",
    "last",
    "has",
    "items",
];

/// Built-in functions this file gives a meaning to.
const KNOWN_CALLS: &[&str] = &["len", "abs", "min", "max", "int"];

/// Methods of a list, map or text that leave it as it was.
const PURE_METHODS: &[&str] = &[
    "len",
    "contains",
    "join",
    "index",
    "find",
    "count",
    "sorted",
    "reversed",
    "sum",
    "keys",
    "values",
    "split",
    "trim",
    "upper",
    "lower",
    "replace",
    "starts_with",
    "ends_with",
    "lines",
    "chars",
    "get",
    "has",
    "first",
    "last",
    "items",
    "copy",
    "abs",
    "min",
    "max",
    "str",
    "int",
    "float",
    "round",
];

/// A candidate fact about a loop: `sum(coef * term) + k <= 0`.
#[derive(Clone, Debug)]
struct Cand {
    terms: Vec<(i128, Term)>,
    k: i128,
}

/// An amount read off the condition of a `while` loop (`hi - lo` for `lo < hi`) that may
/// show the loop ends: `hi - lo + k`, and its value at the start of a pass.
struct Guess<'p> {
    hi: &'p Expr,
    lo: &'p Expr,
    k: i128,
    start: Lin,
}

/// The hidden name of "how many elements the `for var in list` loop has passed".
fn each_position(var: &str) -> String {
    format!("#{var}")
}

#[derive(Clone, Debug)]
enum Term {
    /// The value a name holds at the loop head.
    Name(String),
    /// The length of the list a name holds at the loop head.
    Len(String),
    /// A value that the loop does not change.
    Fixed(Lin),
}

/// The three kinds of loop.
enum LoopKind<'p> {
    While {
        cond: &'p Expr,
    },
    /// `for var in from..to`
    Range {
        var: &'p str,
        from: Lin,
        to: Lin,
    },
    /// `for var in list`; `None` when what is walked is not a list that is known.
    Each {
        var: &'p str,
        list: Option<(u32, Lin, Elem)>,
    },
}

impl<'p> LoopKind<'p> {
    fn var(&self) -> Option<&'p str> {
        match self {
            LoopKind::While { .. } => None,
            LoopKind::Range { var, .. } | LoopKind::Each { var, .. } => Some(var),
        }
    }

    /// Whether the loop variable has a value where the loop ends.
    fn var_at_exit(&self) -> bool {
        !matches!(self, LoopKind::Each { .. })
    }
}

/// The analysis of one program.
pub(crate) struct Prover<'p> {
    program: &'p Program,
    fns: HashMap<&'p str, &'p FnDecl>,
    lines: HashMap<&'p str, Lines<'p>>,
    /// Per function: whether it may change the list, map or record passed as each parameter.
    mutates: HashMap<&'p str, Vec<bool>>,
    /// Per function: the kind of value it returns, when every `return` agrees.
    ret_kinds: HashMap<String, Option<TypeAnn>>,
    next_var: Var,
    next_list: u32,
    app_vars: HashMap<(Sym, Vec<Lin>), Var>,
    /// The unit being analysed.
    unit: Unit,
    goals: BTreeMap<(GoalKind, usize, usize, String), Goal>,
    params: Vec<(String, ParamSym)>,
    /// Above zero: goals are assumed without being asked (a trial run of a loop body, a
    /// contract line that is only read).
    quiet: u32,
    /// Side conditions of the condition being read, when they belong to the goal itself.
    side: Option<Vec<Form>>,
    /// "The numbers the condition being read computes fit 64 bits", collected while it is
    /// read. Never assumed: a line that is proved may not be run at all.
    side_range: Vec<Form>,
    /// The same, for the contract or loop line read last.
    line_range: Form,
    catches: Vec<Catch>,
    solver_left: u64,
    /// What `solver_left` was when the unit began.
    unit_budget: u64,
    steps_left: u64,
    /// Functions being followed (no function is followed inside itself).
    following: Vec<String>,
    /// The values on entry of the function whose contract is being read, for `old(..)`.
    entry: Vec<HashMap<String, SVal>>,
    /// Whether overflow of whole numbers is asked about.
    pub overflow_goals: bool,
    /// Solver work left for the whole program, when the caller bounds it (a run that proves
    /// before it starts must not wait long); a unit takes its own budget out of this.
    pub program_left: Option<u64>,
    /// Functions already analysed that no input stops with an error.
    error_free: HashSet<String>,
    /// The values that are only names and are known to be text, in the unit being read:
    /// their length is `Sym::Len` of the name.
    texts: VarSet,
    /// Texts whose length is a known number (a literal): what `sep.join(..)` needs.
    text_consts: std::collections::HashMap<Var, i128>,
    /// Functions whose numbers, and those of what they call, were shown to fit 64 bits.
    in_range: HashSet<String>,
    /// The statements about every element met in the unit being analysed.
    rules: Vec<Rule<'p>>,
    /// The positions made up for them ("where it is false, this position shows it").
    witnesses: HashSet<Var>,
    /// For a made-up position, the 0-or-1 name of the statement it was made up for.
    witness_of: HashMap<Var, Var>,
    /// Positions that stand for an index that may count from the end, with that index.
    from_index: HashMap<Var, Lin>,
    /// Lists made from another by one write, push or pop: the list they were made from,
    /// the one position where the two may differ, and the kind of the old elements.
    parents: HashMap<u32, (u32, Lin, Elem)>,
    /// How each list made by a change came from the one before, for counting.
    steps: HashMap<u32, Step>,
    /// A list made where paths met: the name that says which path, and the list of each.
    merged_from: HashMap<u32, (Var, Vec<(u32, Elem)>)>,
    count_depth: u32,
    same_depth: u32,
    /// How many lists back a read is being followed.
    frame_depth: u32,
    /// How many [`Prover::guarded`] calls are open, and the facts met inside them that hold
    /// on every path (an element read twice is one value, a rule spelled out at a position):
    /// they leave the guard when the outermost one closes, so a read made first under an
    /// `or` still counts where the `or` is not taken.
    guard_depth: u32,
    free: Vec<(Form, u8)>,
    /// Above zero while the body of such a statement is being spelled out: reads made
    /// there call for no further spelling out (a body that reads `xs[j + 1]` would walk the
    /// whole list).
    rule_depth: u32,
}

impl Unit {
    /// Whether every contract and loop line of the unit is proved.
    pub fn lines_proved(&self) -> bool {
        self.gave_up.is_none()
            && self
                .goals
                .iter()
                .filter(|g| {
                    matches!(
                        g.kind,
                        GoalKind::Ensures
                            | GoalKind::InvEntry
                            | GoalKind::InvKept
                            | GoalKind::Bounded
                            | GoalKind::Decreases
                    )
                })
                .all(|g| matches!(g.status, GoalStatus::Proved))
    }

    /// Whether no input can stop the unit with an error: every index, divisor, `pop` and
    /// call is proved fine, nothing in it fails in a way that is not followed, and every
    /// line of its own is proved (a broken line is an error too).
    /// Whether every number the unit computes, and those of the functions it calls without
    /// following them, is shown to fit 64 bits.
    pub fn numbers_fit(&self) -> bool {
        self.gave_up.is_none()
            && !self.calls_may_overflow
            && self
                .goals
                .iter()
                .filter(|g| matches!(g.kind, GoalKind::Overflow | GoalKind::LineFits))
                .all(|g| matches!(g.status, GoalStatus::Proved))
    }

    pub fn error_free(&self) -> bool {
        self.lines_proved()
            && !self.may_fail
            && !self.raises
            && self
                .goals
                .iter()
                .filter(|g| {
                    matches!(
                        g.kind,
                        GoalKind::Index | GoalKind::DivZero | GoalKind::Pop | GoalKind::Requires
                    )
                })
                .all(|g| matches!(g.status, GoalStatus::Proved))
    }
}

impl<'p> Prover<'p> {
    /// Sets up the analysis of `program`, whose bodies still hold the marker calls of their
    /// contract and loop lines.
    pub fn new(program: &'p Program) -> Self {
        let mut fns = HashMap::new();
        let mut lines = HashMap::new();
        for f in &program.functions {
            fns.insert(f.name.as_str(), f);
            lines.insert(f.name.as_str(), split_lines(&f.body).0);
        }
        let mut prover = Prover {
            program,
            fns,
            lines,
            mutates: HashMap::new(),
            ret_kinds: HashMap::new(),
            next_var: 0,
            next_list: 0,
            app_vars: HashMap::new(),
            unit: Unit::default(),
            goals: BTreeMap::new(),
            params: Vec::new(),
            quiet: 0,
            side: None,
            side_range: Vec::new(),
            line_range: Form::True,
            catches: Vec::new(),
            solver_left: UNIT_BUDGET,
            unit_budget: UNIT_BUDGET,
            steps_left: STEP_BUDGET,
            following: Vec::new(),
            entry: Vec::new(),
            overflow_goals: true,
            program_left: None,
            error_free: HashSet::new(),
            texts: VarSet::default(),
            text_consts: std::collections::HashMap::new(),
            in_range: HashSet::new(),
            rules: Vec::new(),
            witnesses: HashSet::new(),
            witness_of: HashMap::new(),
            from_index: HashMap::new(),
            parents: HashMap::new(),
            steps: HashMap::new(),
            merged_from: HashMap::new(),
            count_depth: 0,
            same_depth: 0,
            frame_depth: 0,
            guard_depth: 0,
            free: Vec::new(),
            rule_depth: 0,
        };
        prover.find_mutators();
        prover
    }

    /// Takes over which functions an earlier analysis of the same program found free of
    /// errors, so that one function can be read again alone.
    pub fn trust_error_free(&mut self, names: impl IntoIterator<Item = String>) {
        self.error_free.extend(names);
    }

    /// The same for the functions whose numbers were shown to fit 64 bits.
    pub fn trust_in_range(&mut self, names: impl IntoIterator<Item = String>) {
        self.in_range.extend(names);
    }

    /// Whether the function has been analysed and its numbers shown to fit 64 bits.
    pub fn is_in_range(&self, name: &str) -> bool {
        self.in_range.contains(name)
    }

    /// Whether the function has been analysed and found free of errors.
    pub fn is_error_free(&self, name: &str) -> bool {
        self.error_free.contains(name)
    }

    /// The contract lines of a function of the program.
    pub fn lines_of(&self, name: &str) -> Lines<'p> {
        self.lines.get(name).cloned().unwrap_or_default()
    }

    // ----- which parameters a function may change -----

    fn find_mutators(&mut self) {
        let program = self.program;
        for f in &program.functions {
            self.mutates
                .insert(f.name.as_str(), vec![false; f.params.len()]);
        }
        loop {
            let mut changed = false;
            for f in &program.functions {
                let mut hit = HashSet::new();
                self.changed_roots(&f.body, &mut hit);
                let Some(flags) = self.mutates.get_mut(f.name.as_str()) else {
                    continue;
                };
                for (i, p) in f.params.iter().enumerate() {
                    if hit.contains(&p.name) && !flags[i] {
                        flags[i] = true;
                        changed = true;
                    }
                }
            }
            if !changed {
                break;
            }
        }
    }

    /// Names whose list, map or record the statements may change in place.
    fn changed_roots(&self, stmts: &[Stmt], out: &mut HashSet<String>) {
        for s in stmts {
            match s {
                Stmt::IndexAssign {
                    target,
                    index,
                    value,
                    ..
                } => {
                    if let Some(r) = root_name(target) {
                        out.insert(r.to_string());
                    }
                    self.changed_in_expr(index, out);
                    self.changed_in_expr(value, out);
                }
                Stmt::FieldAssign { target, value, .. } => {
                    if let Some(r) = root_name(target) {
                        out.insert(r.to_string());
                    }
                    self.changed_in_expr(value, out);
                }
                Stmt::Let { value, .. }
                | Stmt::Assign { value, .. }
                | Stmt::CompoundAssign { value, .. }
                | Stmt::Raise { value, .. } => self.changed_in_expr(value, out),
                Stmt::Expr { expr, .. } => self.changed_in_expr(expr, out),
                Stmt::Return { value, .. } => {
                    if let Some(v) = value {
                        self.changed_in_expr(v, out);
                    }
                }
                Stmt::If {
                    cond,
                    then_body,
                    else_body,
                    ..
                } => {
                    self.changed_in_expr(cond, out);
                    self.changed_roots(then_body, out);
                    self.changed_roots(else_body, out);
                }
                Stmt::While { cond, body, .. } => {
                    self.changed_in_expr(cond, out);
                    self.changed_roots(body, out);
                }
                Stmt::For { iter, body, .. } => {
                    self.changed_in_expr(iter, out);
                    self.changed_roots(body, out);
                }
                Stmt::Try { body, handler, .. } => {
                    self.changed_roots(body, out);
                    self.changed_roots(handler, out);
                }
                Stmt::Break { .. } | Stmt::Continue { .. } => {}
            }
        }
    }

    fn changed_in_expr(&self, e: &Expr, out: &mut HashSet<String>) {
        visit(e, &mut |e| match e {
            Expr::MethodCall { target, method, .. } => {
                if !PURE_METHODS.contains(&method.as_str()) {
                    if let Some(r) = root_name(target) {
                        out.insert(r.to_string());
                    }
                }
            }
            Expr::Call { name, args, .. } => {
                if is_mark(name) || name == "old" || name == "eski" {
                    return;
                }
                let flags = self.mutates.get(name.as_str());
                let builtin_pure = flags.is_none()
                    && (PURE_CALLS.contains(&name.as_str())
                        || KNOWN_CALLS.contains(&name.as_str()));
                for (i, a) in args.iter().enumerate() {
                    let may = match flags {
                        Some(f) => f.get(i).copied().unwrap_or(true),
                        None => !builtin_pure,
                    };
                    if may {
                        if let Some(r) = root_name(a) {
                            out.insert(r.to_string());
                        }
                    }
                }
            }
            _ => {}
        });
    }

    // ----- unknowns -----

    fn fresh(&mut self) -> Var {
        let v = self.next_var;
        self.next_var += 1;
        v
    }

    /// A whole number about which nothing is known but that it fits 64 bits.
    fn fresh_int(&mut self, st: &mut State) -> Lin {
        let v = self.fresh();
        let lin = Lin::var(v);
        self.assume_range(st, &lin);
        lin
    }

    fn assume_range(&mut self, st: &mut State, lin: &Lin) {
        if let (Some(lo), Some(hi)) = (
            Form::le(&Lin::konst(I64_MIN), lin),
            Form::le(lin, &Lin::konst(I64_MAX)),
        ) {
            st.pc.push(lo);
            st.pc.push(hi);
        }
    }

    /// The formula "the 0-or-1 unknown `v` is 1".
    fn is_one(v: Var) -> Form {
        Form::Eq(Lin {
            terms: vec![(v, 1)].into(),
            k: -1,
        })
    }

    fn zero_or_one(st: &mut State, v: Var) {
        st.pc.push(Form::Le(Lin {
            terms: vec![(v, -1)].into(),
            k: 0,
        }));
        st.pc.push(Form::Le(Lin {
            terms: vec![(v, 1)].into(),
            k: -1,
        }));
    }

    /// A condition about which nothing is known.
    fn fresh_bool(&mut self, st: &mut State) -> Form {
        let v = self.fresh();
        Self::zero_or_one(st, v);
        Self::is_one(v)
    }

    fn fresh_opaque(&mut self) -> SVal {
        SVal::Opaque(self.fresh())
    }

    /// The length of the text named `c`: between 0 and the largest length.
    fn text_len(&mut self, st: &mut State, c: Var) -> Lin {
        let v = Lin::var(self.app(st, Sym::Len, vec![Lin::var(c)]));
        if let (Some(lo), Some(hi)) = (
            Form::le(&Lin::konst(0), &v),
            Form::le(&v, &Lin::konst(MAX_LEN)),
        ) {
            st.pc.push(lo);
            st.pc.push(hi);
        }
        v
    }

    /// A text about which only its length may be known.
    fn fresh_text(&mut self, st: &mut State, len: Option<Lin>) -> SVal {
        let c = self.fresh();
        self.texts.insert(c);
        if let Some(k) = len.as_ref().and_then(Lin::as_const) {
            self.text_consts.insert(c, k);
        }
        let n = self.text_len(st, c);
        if let Some(f) = len.and_then(|len| Form::eq(&n, &len)) {
            st.pc.push(f);
        }
        SVal::Opaque(c)
    }

    /// A text no longer than the text named `c`.
    fn shorter_text(&mut self, st: &mut State, c: Var) -> SVal {
        let n = self.text_len(st, c);
        let out = self.fresh_text(st, None);
        if let Some(o) = self.text_of(&out) {
            let m = self.text_len(st, o);
            if let Some(f) = Form::le(&m, &n) {
                st.pc.push(f);
            }
        }
        out
    }

    /// The name of `v` when it is known to be text.
    fn text_of(&self, v: &SVal) -> Option<Var> {
        match v {
            SVal::Opaque(c) if self.texts.contains(c) => Some(*c),
            _ => None,
        }
    }

    /// A list about which only the kind of its elements is known.
    fn fresh_list(&mut self, st: &mut State, elem: Elem) -> SVal {
        let len = Lin::var(self.fresh());
        if let (Some(lo), Some(hi)) = (
            Form::le(&Lin::konst(0), &len),
            Form::le(&len, &Lin::konst(MAX_LEN)),
        ) {
            st.pc.push(lo);
            st.pc.push(hi);
        }
        let id = self.next_list;
        self.next_list += 1;
        SVal::List { id, len, elem }
    }

    /// A value of unknown content and the same kind as `like`.
    fn havoc_like(&mut self, st: &mut State, like: &SVal) -> SVal {
        match like {
            SVal::Int(_) => SVal::Int(self.fresh_int(st)),
            SVal::Bool(_) => SVal::Bool(self.fresh_bool(st)),
            SVal::List { elem, .. } => self.fresh_list(st, *elem),
            SVal::Opaque(c) if self.texts.contains(c) => self.fresh_text(st, None),
            SVal::Opaque(_) => self.fresh_opaque(),
        }
    }

    /// The result of applying `sym` to `args`, with the fact that equal arguments give
    /// equal results against every application this path already has.
    fn app(&mut self, st: &mut State, sym: Sym, args: Vec<Lin>) -> Var {
        if let Some((_, _, v)) = st.apps.iter().find(|(s, a, _)| *s == sym && *a == args) {
            return *v;
        }
        let key = (sym.clone(), args.clone());
        let v = match self.app_vars.get(&key) {
            Some(v) => *v,
            None => {
                let v = self.fresh();
                self.app_vars.insert(key, v);
                v
            }
        };
        let mut facts = Vec::new();
        let mut seen = 0;
        for (s, other_args, other) in &st.apps {
            if *s != sym || other_args.len() != args.len() {
                continue;
            }
            seen += 1;
            if seen > 24 {
                break;
            }
            // The arguments differ somewhere, or the results are the same.
            let mut parts = Vec::new();
            let mut ok = true;
            for (a, b) in args.iter().zip(other_args) {
                match a.sub(b) {
                    Some(d) => parts.push(Form::Ne(d)),
                    None => ok = false,
                }
            }
            if !ok {
                continue;
            }
            if let Some(same) = Form::eq(&Lin::var(v), &Lin::var(*other)) {
                parts.push(same);
                facts.push(Form::or(parts));
            }
        }
        for f in facts {
            self.push_free_kind(st, f, TAG_PAIR);
        }
        st.apps.push((sym, args, v));
        v
    }

    /// Assumes `f`, a fact true on every path: under a guard it waits for the guard to close.
    fn push_free(&mut self, st: &mut State, f: Form) {
        self.push_free_kind(st, f, 0);
    }

    fn push_free_kind(&mut self, st: &mut State, f: Form, tag: u8) {
        let tag = tag | TAG_FREE;
        if self.guard_depth == 0 {
            st.pc.push_kind(f, tag);
        } else {
            self.free.push((f, tag));
        }
    }

    // ----- goals -----

    fn give_up(&mut self, why: impl Into<String>) {
        if self.unit.gave_up.is_none() {
            self.unit.gave_up = Some(why.into());
        }
    }

    fn hint(&mut self, text: impl Into<String>) {
        let text = text.into();
        if self.quiet == 0 && !self.unit.hints.contains(&text) && self.unit.hints.len() < 6 {
            self.unit.hints.push(text);
        }
    }

    /// An operation that may fail in a way that is not followed.
    fn may_fail(&mut self) {
        if let Some(c) = self.catches.last_mut() {
            c.unknown = true;
        } else if self.quiet == 0 && self.side.is_none() {
            self.unit.may_fail = true;
        }
    }

    /// The work one question may take.
    fn query_budget(&self) -> u64 {
        match self.rules.is_empty() {
            true => QUERY_BUDGET,
            false => RULE_QUERY_BUDGET,
        }
    }

    /// Whether `pc` and the negation of `goal` can hold together.
    fn query(&mut self, pc: &Pc, goal: &Form) -> Sat {
        if pc.forms().any(|f| matches!(f, Form::False)) {
            return Sat::Unsat;
        }
        let negated = goal.not();
        if matches!(negated, Form::False) {
            return Sat::Unsat;
        }
        // Only what shares an unknown with the goal, directly or through other facts, can
        // matter to it.
        let mut wanted = VarSet::default();
        let mut buf = Vec::new();
        negated.vars(&mut buf);
        wanted.extend(buf.drain(..));
        // Which facts are reached (1) from the goal through shared unknowns, and which not
        // (0). A fact taken makes its unknowns wanted at once, so a pass over the facts takes
        // whole chains of them; passes go on until one takes nothing.
        let mut taken = vec![0u32; pc.len()];
        loop {
            let mut more = false;
            for (i, fact) in pc.0.iter().enumerate() {
                if taken[i] == 0 && fact.vars.iter().any(|v| wanted.contains(v)) {
                    taken[i] = 1;
                    wanted.extend(fact.vars.iter().copied());
                    more = true;
                }
            }
            if !more {
                break;
            }
        }
        let budget = self.query_budget().min(self.solver_left);
        if budget == 0 {
            return Sat::Unknown;
        }
        let mut forms: Vec<Form> = pc
            .forms()
            .zip(&taken)
            .filter(|(_, t)| **t > 0)
            .map(|(f, _)| f.clone())
            .collect();
        let whole = forms.len() == pc.len();
        forms.push(negated.clone());
        let budget = self.query_budget().min(self.solver_left);
        if budget == 0 {
            return Sat::Unknown;
        }
        let (answer, used) = solve_counting(&forms, budget);
        self.solver_left = self.solver_left.saturating_sub(used.max(1));
        match answer {
            Sat::Unknown => self.query_smaller(pc, &taken, &negated),
            Sat::Sat(model) if whole => Sat::Sat(model),
            Sat::Sat(_) => {
                // The rest of the path may rule the model out, or the path may be impossible.
                let mut all: Vec<Form> = pc.forms().cloned().collect();
                all.push(negated);
                let budget = self.query_budget().min(self.solver_left);
                let (answer, used) = solve_counting(&all, budget);
                self.solver_left = self.solver_left.saturating_sub(used.max(1));
                answer
            }
            other => other,
        }
    }

    /// A question the whole of which was too large for its budget, asked again with less
    /// (a contradiction among some of the facts is one among all of them).
    fn query_smaller(&mut self, pc: &Pc, taken: &[u32], negated: &Form) -> Sat {
        // "Equal positions, equal elements" between every two reads of a list is a choice
        // the solver has to make for every pair, and few proofs need it: the frames of
        // writes and the statements spelled out say what elements are. Asked without those
        // first, a question that does not need them is answered in a fraction of the work.
        //
        // Left out too: what is said at the position made up for a statement the path
        // assumes to hold. That position stands for nothing ("where it does not hold, here"),
        // and without the pair facts nothing ties it to a position the program reads.
        if !self.rules.is_empty() && self.solver_left > 0 {
            let one = |q: Var| {
                let one = Self::is_one(q);
                pc.forms().any(|f| match f {
                    Form::And(parts) => parts.contains(&one),
                    other => *other == one,
                })
            };
            let idle: VarSet = self
                .witness_of
                .iter()
                .filter(|(_, q)| one(**q))
                .map(|(w, _)| *w)
                .collect();
            // Counting needs none of what is spelled out about every element: a question
            // about "the same elements" in a loop full of such statements is answered without
            // them, where with them it may take millions of steps.
            // What is said at a made-up position of a statement the path assumes is left out
            // here too, but not all of it: its bounds and its cases are what tie it to the
            // loop's positions. Left out is only what every path said of it (whether a store
            // or a read was at that position), which the count of a loop step does not need.
            let bare: Vec<Form> =
                pc.0.iter()
                    .zip(taken)
                    .filter(|(f, t)| {
                        **t > 0
                            && f.tag & (TAG_PAIR | TAG_INST) == 0
                            && (f.tag & TAG_FREE == 0 || !f.vars.iter().any(|v| idle.contains(v)))
                    })
                    .map(|(f, _)| f.form.clone())
                    .chain(std::iter::once(negated.clone()))
                    .collect();
            let about_counts = {
                let mut vs = Vec::new();
                negated.vars(&mut vs);
                self.rules
                    .iter()
                    .any(|r| matches!(r.kind, RuleKind::Same { .. }) && vs.contains(&r.q))
            };
            if about_counts {
                let small = COUNT_QUERY_BUDGET.min(self.solver_left);
                let (answer, used) = solve_counting(&bare, small);
                self.solver_left = self.solver_left.saturating_sub(used.max(1));
                if matches!(answer, Sat::Unsat) {
                    return Sat::Unsat;
                }
            }
            let lean: Vec<Form> =
                pc.0.iter()
                    .zip(taken)
                    .filter(|(f, t)| {
                        **t > 0 && f.tag & TAG_PAIR == 0 && !f.vars.iter().any(|v| idle.contains(v))
                    })
                    .map(|(f, _)| f.form.clone())
                    .chain(std::iter::once(negated.clone()))
                    .collect();
            {
                let small = self.query_budget().min(self.solver_left);
                let (answer, used) = solve_counting(&lean, small);
                self.solver_left = self.solver_left.saturating_sub(used.max(1));
                if matches!(answer, Sat::Unsat) {
                    return Sat::Unsat;
                }
            }
            // Then with the pair facts, still without the idle positions: a position made up
            // for the goal can be one the program read (`k + 1` and `j + 1`), and only a
            // pair fact says that their elements are then the same.
            let standing: VarSet = self
                .witness_of
                .keys()
                .filter(|w| !idle.contains(w))
                .copied()
                .collect();
            if !standing.is_empty() {
                let mid: Vec<Form> = pc
                    .0
                    .iter()
                    .zip(taken)
                    .filter(|(f, t)| {
                        **t > 0
                            && !f.vars.iter().any(|v| idle.contains(v))
                            && (f.tag & TAG_PAIR == 0
                                || (f.vars.iter().filter(|v| standing.contains(v)).count() == 1
                                    && !f.vars.iter().any(|v| {
                                        self.witnesses.contains(v) && !standing.contains(v)
                                    })))
                    })
                    .map(|(f, _)| f.form.clone())
                    .chain(std::iter::once(negated.clone()))
                    .collect();
                if mid.len() > lean.len() {
                    let small = PAIR_QUERY_BUDGET.min(self.solver_left);
                    let (answer, used) = solve_counting(&mid, small);
                    self.solver_left = self.solver_left.saturating_sub(used.max(1));
                    if matches!(answer, Sat::Unsat) {
                        return Sat::Unsat;
                    }
                }
            }
        }
        // Last, the whole question once more with the larger budget: some loop steps (a
        // partition that swaps under an `if`) need facts the smaller questions leave out.
        if !self.rules.is_empty() && self.solver_left > 0 {
            let forms: Vec<Form> = pc
                .forms()
                .zip(taken)
                .filter(|(_, t)| **t > 0)
                .map(|(f, _)| f.clone())
                .chain(std::iter::once(negated.clone()))
                .collect();
            let small = PAIR_QUERY_BUDGET.min(self.solver_left);
            let (answer, used) = solve_counting(&forms, small);
            self.solver_left = self.solver_left.saturating_sub(used.max(1));
            match answer {
                Sat::Unsat => return Sat::Unsat,
                Sat::Sat(model) if forms.len() == pc.len() + 1 => return Sat::Sat(model),
                _ => {}
            }
        }
        Sat::Unknown
    }

    /// Whether `goal` follows from what the path knows.
    fn holds(&mut self, st: &State, goal: &Form) -> bool {
        matches!(self.query(&st.pc, goal), Sat::Unsat)
    }

    /// A goal of the function: asked, recorded, and assumed from here on (the run that goes
    /// on is the one in which it held).
    #[allow(clippy::too_many_arguments)]
    fn oblige(
        &mut self,
        st: &mut State,
        kind: GoalKind,
        goal: Form,
        text: &str,
        decl_line: usize,
        line: usize,
        callee: Option<&str>,
    ) {
        if let Some(side) = &mut self.side {
            // Part of the condition being read: whoever reads it assumes or asks the whole
            // of it, so nothing is assumed here. The line is read over all whole numbers;
            // whether its own sums fit 64 bits is asked apart. Where the line is checked
            // inside a `try` or an `else`, failing to read it is one more way into the
            // fallback.
            if !matches!(goal, Form::True) {
                if kind.catchable() {
                    if let Some(c) = self.catches.last_mut() {
                        c.fails.push(goal.not());
                    }
                }
                if kind == GoalKind::Overflow {
                    self.side_range.push(goal);
                } else {
                    side.push(goal);
                }
            }
            return;
        }
        if kind.catchable() && !self.catches.is_empty() {
            if let Some(c) = self.catches.last_mut() {
                if !matches!(goal, Form::True) {
                    c.fails.push(goal.not());
                }
            }
            st.pc.push(goal);
            return;
        }
        // The loop lines of a function that is being followed are the business of that
        // function's own analysis, which reads them for every input.
        let loop_line = matches!(
            kind,
            GoalKind::InvEntry | GoalKind::InvKept | GoalKind::Bounded | GoalKind::Decreases
        );
        if self.quiet > 0
            || (kind == GoalKind::Overflow && !self.overflow_goals)
            || (loop_line && self.following.len() > 1)
        {
            st.pc.push(goal);
            return;
        }
        let status = match self.query(&st.pc, &goal) {
            Sat::Unsat => GoalStatus::Proved,
            Sat::Sat(model) => match self.inputs(&model, st) {
                Some(args) => GoalStatus::Refuted(vec![args]),
                None => GoalStatus::Unknown,
            },
            Sat::Unknown => GoalStatus::Unknown,
        };
        self.record(kind, status, text, decl_line, line, callee);
        st.pc.push(goal);
    }

    /// Adds what was found about a goal to what is known of it from other paths.
    fn record(
        &mut self,
        kind: GoalKind,
        status: GoalStatus,
        text: &str,
        decl_line: usize,
        line: usize,
        callee: Option<&str>,
    ) {
        let key = (kind, decl_line, line, text.to_string());
        match self.goals.get_mut(&key) {
            Some(g) => {
                let old = std::mem::replace(&mut g.status, GoalStatus::Unknown);
                g.status = match (old, status) {
                    (GoalStatus::Refuted(mut a), GoalStatus::Refuted(b)) => {
                        if a.len() < 4 {
                            a.extend(b);
                        }
                        GoalStatus::Refuted(a)
                    }
                    (GoalStatus::Refuted(a), _) | (_, GoalStatus::Refuted(a)) => {
                        GoalStatus::Refuted(a)
                    }
                    (GoalStatus::Proved, GoalStatus::Proved) => GoalStatus::Proved,
                    _ => GoalStatus::Unknown,
                };
            }
            None => {
                self.goals.insert(
                    key,
                    Goal {
                        kind,
                        text: text.to_string(),
                        decl_line,
                        line,
                        callee: callee.map(str::to_string),
                        status,
                    },
                );
            }
        }
    }

    /// Arguments for the function being analysed, read from a model of the solver.
    fn inputs(&self, model: &crate::prove_solver::Model, st: &State) -> Option<Vec<Value>> {
        let int =
            |v: &Var| -> Option<i64> { i64::try_from(model.get(v).copied().unwrap_or(0)).ok() };
        let mut args = Vec::with_capacity(self.params.len());
        for (_, sym) in &self.params {
            args.push(match sym {
                ParamSym::Int(v) => Value::Int(int(v)?),
                ParamSym::Bool(v) => Value::Bool(model.get(v).copied().unwrap_or(0) == 1),
                ParamSym::List { id, len, elem } => {
                    let n = int(len)?;
                    if !(0..=48).contains(&n) {
                        return None;
                    }
                    let mut items = vec![Value::Int(0); n as usize];
                    if *elem == Elem::Int {
                        for (sym, args, v) in &st.apps {
                            if *sym != Sym::Sel(*id) {
                                continue;
                            }
                            let Some(at) = args.first().and_then(|a| a.eval(model)) else {
                                continue;
                            };
                            if (0..i128::from(n)).contains(&at) {
                                items[at as usize] = Value::Int(int(v)?);
                            }
                        }
                    }
                    Value::list(items)
                }
                ParamSym::Str(code) => {
                    let mut n = 0;
                    for (sym, args, v) in &st.apps {
                        if *sym == Sym::Len && args.first() == Some(&Lin::var(*code)) {
                            n = int(v)?;
                        }
                    }
                    if !(0..=48).contains(&n) {
                        return None;
                    }
                    Value::Str(crate::Text::from("a".repeat(n as usize)))
                }
                ParamSym::Float => Value::Float(0.0),
                ParamSym::Map => Value::map(crate::Dict::new()),
                ParamSym::Unknown => Value::Int(0),
            });
        }
        Some(args)
    }

    // ----- one unit -----

    /// Analyses one function. Its `requires` lines are assumed, its `ensures` lines are the
    /// goals at every `return`.
    pub fn function(&mut self, f: &'p FnDecl) -> Unit {
        self.begin(&f.name);
        let (lines, body) = split_lines(&f.body);
        let has_lines = !lines.requires.is_empty() || !lines.ensures.is_empty();
        let mut st = State::empty();
        for p in &f.params {
            let (val, sym, kind) = self.param(&mut st, p.ty.as_ref());
            if matches!(sym, ParamSym::Unknown) && p.ty.is_none() && has_lines {
                self.hint(format!(
                    "parameter `{0}` has no type, so nothing is known about it: write `{0}: Int` (or `Bool`, `List`, `List[Int]`)",
                    p.name
                ));
            }
            self.unit.params.push((p.name.clone(), kind));
            if matches!(val, SVal::List { .. } | SVal::Opaque(_)) {
                st.shared.push(p.name.clone());
            }
            st.vars.insert(p.name.clone(), val);
            self.params.push((p.name.clone(), sym));
        }
        self.entry.push(st.vars.clone());
        // The caller owes the `requires` lines: here they are known.
        self.quiet += 1;
        for (cond, _, _) in &lines.requires {
            let c = self.contract_cond(cond, &mut st, None);
            st.pc.push(c);
        }
        self.quiet -= 1;
        if !lines.requires.is_empty() && matches!(self.query(&st.pc, &Form::False), Sat::Unsat) {
            self.unit.no_input = true;
        }
        self.following.push(f.name.clone());
        let out = self.block(body, st);
        self.following.pop();
        let mut returns = out.returns;
        // Reaching the end of the body returns `()`.
        for st in out.normal {
            let unit = self.fresh_opaque();
            returns.push((st, unit, f.line));
        }
        for (mut st, value, line) in returns {
            if let Some(declared) = &f.return_type {
                let status = if self.kind_fits(declared, &value) {
                    GoalStatus::Proved
                } else {
                    GoalStatus::Unknown
                };
                self.record(GoalKind::RetKind, status, "", 0, line, None);
            }
            for (cond, text, decl) in &lines.ensures {
                if every_element(cond) {
                    let mut alone = st.clone();
                    let goal = self.contract_cond(cond, &mut alone, Some(&value));
                    self.owe_range(&alone, *decl, line);
                    self.oblige(&mut alone, GoalKind::Ensures, goal, text, *decl, line, None);
                    continue;
                }
                let goal = self.contract_cond(cond, &mut st, Some(&value));
                self.owe_range(&st, *decl, line);
                self.oblige(&mut st, GoalKind::Ensures, goal, text, *decl, line, None);
            }
        }
        self.entry.pop();
        self.finish()
    }

    /// Analyses statements that belong to no function (the script itself).
    pub fn script(&mut self, stmts: &'p [Stmt]) -> Unit {
        self.begin("");
        let mut st = State::empty();
        let program = self.program;
        for g in &program.globals {
            let v = self.eval(&g.init, &mut st);
            st.vars.insert(g.name.clone(), v);
        }
        self.entry.push(HashMap::new());
        // The script is a unit like a function: what it calls is followed from it.
        self.following.push(String::new());
        let _ = self.block(stmts, st);
        self.following.pop();
        self.entry.pop();
        self.finish()
    }

    fn begin(&mut self, name: &str) {
        self.unit = Unit {
            name: name.to_string(),
            ..Unit::default()
        };
        self.goals.clear();
        self.params.clear();
        self.texts.clear();
        self.text_consts.clear();
        self.quiet = 0;
        self.side = None;
        self.catches.clear();
        self.solver_left = UNIT_BUDGET.min(self.program_left.unwrap_or(u64::MAX));
        self.unit_budget = self.solver_left;
        self.steps_left = STEP_BUDGET;
        self.following.clear();
        self.entry.clear();
        self.rules.clear();
        self.witnesses.clear();
        self.witness_of.clear();
        self.from_index.clear();
        self.parents.clear();
        self.steps.clear();
        self.merged_from.clear();
        self.frame_depth = 0;
        self.rule_depth = 0;
    }

    fn finish(&mut self) -> Unit {
        if self.solver_left == 0 || self.steps_left == 0 {
            self.give_up("it is too large to follow in the work `prove` allows itself");
        }
        if let Some(left) = &mut self.program_left {
            *left = left.saturating_sub(self.unit_budget - self.solver_left);
        }
        let mut unit = std::mem::take(&mut self.unit);
        unit.goals = std::mem::take(&mut self.goals).into_values().collect();
        if !unit.name.is_empty() {
            if unit.error_free() {
                self.error_free.insert(unit.name.clone());
            } else {
                self.error_free.remove(&unit.name);
            }
            if unit.numbers_fit() {
                self.in_range.insert(unit.name.clone());
            } else {
                self.in_range.remove(&unit.name);
            }
        }
        unit
    }

    /// The value of a parameter of the given declared type.
    fn param(&mut self, st: &mut State, ty: Option<&TypeAnn>) -> (SVal, ParamSym, String) {
        match ty {
            Some(TypeAnn::Int64) => {
                let lin = self.fresh_int(st);
                let v = lin.terms[0].0;
                (SVal::Int(lin), ParamSym::Int(v), "Int".into())
            }
            Some(TypeAnn::Bool) => {
                let v = self.fresh();
                Self::zero_or_one(st, v);
                (
                    SVal::Bool(Self::is_one(v)),
                    ParamSym::Bool(v),
                    "Bool".into(),
                )
            }
            Some(TypeAnn::List | TypeAnn::ListOf(_)) => {
                let elem = match ty {
                    Some(TypeAnn::ListOf(inner)) if **inner == TypeAnn::Int64 => Elem::Int,
                    _ => Elem::Any,
                };
                let len_var = self.next_var;
                let val = self.fresh_list(st, elem);
                let id = match &val {
                    SVal::List { id, .. } => *id,
                    _ => 0,
                };
                let sym = ParamSym::List {
                    id,
                    len: len_var,
                    elem,
                };
                let kind = if elem == Elem::Int {
                    "List[Int]"
                } else {
                    "List"
                };
                (val, sym, kind.into())
            }
            Some(TypeAnn::Str) => {
                let v = self.fresh();
                self.texts.insert(v);
                (SVal::Opaque(v), ParamSym::Str(v), "String".into())
            }
            Some(TypeAnn::Float64) => (self.fresh_opaque(), ParamSym::Float, "Float".into()),
            Some(TypeAnn::Map) => (self.fresh_opaque(), ParamSym::Map, "Map".into()),
            Some(_) => (self.fresh_opaque(), ParamSym::Unknown, "value".into()),
            None => (self.fresh_opaque(), ParamSym::Unknown, String::new()),
        }
    }

    // ----- statements -----

    /// One statement read on one path. It costs more where much is known already: every
    /// branch copies what is known, so a very long function would otherwise take time that
    /// grows with the square of its length.
    fn step(&mut self, known: usize) -> bool {
        if self.steps_left == 0 || self.solver_left == 0 || self.unit.gave_up.is_some() {
            return false;
        }
        self.steps_left = self.steps_left.saturating_sub(1 + known as u64 / 128);
        true
    }

    fn block(&mut self, stmts: &'p [Stmt], st: State) -> Out {
        let mut out = Out::default();
        let mut live = vec![st];
        for s in stmts {
            if live.is_empty() {
                break;
            }
            let mut next = Vec::new();
            for st in live {
                let base = st.pc.len();
                let o = self.stmt(s, st);
                out.returns.extend(o.returns);
                out.breaks.extend(o.breaks);
                out.continues.extend(o.continues);
                if let Some(merged) = self.merge(base, o.normal) {
                    next.push(merged);
                }
            }
            live = next;
        }
        out.normal = live;
        out
    }

    /// One state for several that left the same statement. `base` is how much of their
    /// assumptions they share.
    fn merge(&mut self, base: usize, mut states: Vec<State>) -> Option<State> {
        if states.len() <= 1 {
            return states.pop();
        }
        let shortest = states.iter().map(|s| s.pc.len()).min().unwrap_or(0);
        let base = base.min(shortest);
        let mut merged = State {
            vars: HashMap::new(),
            pc: states[0].pc.prefix(base),
            apps: Vec::new(),
            shared: states[0].shared.clone(),
            rules: states[0].rules.clone(),
            insts: states[0].insts.clone(),
        };
        // A rule every state has met stays; where it was spelled out counts only if every
        // state did so (what one branch learned is inside its own case below).
        merged
            .rules
            .retain(|r| states.iter().all(|s| s.rules.contains(r)));
        merged
            .insts
            .retain(|i| states.iter().all(|s| s.insts.contains(i)));
        // The applications every state has known since before they split.
        let common = states.iter().map(|s| s.apps.len()).min().unwrap_or(0);
        for i in 0..common {
            let a = &states[0].apps[i];
            if states.iter().all(|s| s.apps[i] == *a) {
                merged.apps.push(a.clone());
            } else {
                break;
            }
        }
        merged
            .shared
            .retain(|n| states.iter().all(|s| s.shared.contains(n)));
        // What a path learned that holds on every path (an element read twice is one value, a
        // store's frame, a count) is kept as it is; only the rest is "one of these paths".
        let mut cases: Vec<Vec<Form>> = Vec::with_capacity(states.len());
        for s in &states {
            let mut case = Vec::new();
            for f in &s.pc.0[base..] {
                if f.tag & TAG_FREE != 0 {
                    merged.pc.0.push(f.clone());
                } else {
                    case.push(f.form.clone());
                }
            }
            cases.push(case);
        }
        let mut names: Vec<String> = states[0]
            .vars
            .keys()
            .filter(|n| states.iter().all(|s| s.vars.contains_key(*n)))
            .cloned()
            .collect();
        names.sort();
        for name in names {
            let vals: Vec<SVal> = states.iter().map(|s| s.vars[&name].clone()).collect();
            let joined = self.join(&mut merged, &vals, &mut cases);
            merged.vars.insert(name, joined);
        }
        let either = Form::or(cases.into_iter().map(Form::and).collect());
        merged.pc.push(either);
        Some(merged)
    }

    /// One value for the values a name has in several states; `cases[i]` gets what ties the
    /// new value to the one of state `i`.
    fn join(&mut self, merged: &mut State, vals: &[SVal], cases: &mut [Vec<Form>]) -> SVal {
        match &vals[0] {
            SVal::Int(first) => {
                let mut lins = Vec::new();
                for v in vals {
                    match v {
                        SVal::Int(l) => lins.push(l),
                        _ => return self.fresh_opaque(),
                    }
                }
                if lins.iter().all(|l| *l == first) {
                    return SVal::Int(first.clone());
                }
                let m = Lin::var(self.fresh());
                let mut ties = Vec::new();
                for l in &lins {
                    match Form::eq(&m, l) {
                        Some(f) => ties.push(f),
                        None => return SVal::Int(self.fresh_int(merged)),
                    }
                }
                for (f, case) in ties.into_iter().zip(cases.iter_mut()) {
                    case.push(f);
                }
                SVal::Int(m)
            }
            SVal::Bool(first) => {
                let mut forms = Vec::new();
                for v in vals {
                    match v {
                        SVal::Bool(f) => forms.push(f),
                        _ => return self.fresh_opaque(),
                    }
                }
                if forms.iter().all(|f| *f == first) {
                    return SVal::Bool(first.clone());
                }
                let v = self.fresh();
                let is = Self::is_one(v);
                let is_not = Form::Eq(Lin::var(v));
                for (f, case) in forms.iter().zip(cases.iter_mut()) {
                    case.push(Form::or(vec![
                        Form::and(vec![is.clone(), (*f).clone()]),
                        Form::and(vec![is_not.clone(), f.not()]),
                    ]));
                }
                SVal::Bool(is)
            }
            SVal::List { id, len, elem } => {
                let mut same = true;
                let mut elems = *elem;
                let mut lens = Vec::new();
                for v in vals {
                    match v {
                        SVal::List {
                            id: i,
                            len: l,
                            elem: e,
                        } => {
                            same &= i == id && l == len;
                            if e != elem {
                                elems = Elem::Any;
                            }
                            lens.push(l);
                        }
                        _ => return self.fresh_opaque(),
                    }
                }
                if same {
                    return vals[0].clone();
                }
                let joined = self.fresh_list(merged, elems);
                if let SVal::List {
                    len: m, id: new, ..
                } = &joined
                {
                    for (l, case) in lens.iter().zip(cases.iter_mut()) {
                        if let Some(f) = Form::eq(m, l) {
                            case.push(f);
                        }
                    }
                    // Which state it came from: the list is that state's list, element for
                    // element (see `select` and `count`).
                    let which = self.fresh();
                    let mut from = Vec::new();
                    for (i, (v, case)) in vals.iter().zip(cases.iter_mut()).enumerate() {
                        if let SVal::List { id, elem, .. } = v {
                            case.push(Form::Eq(Lin {
                                terms: vec![(which, 1)].into(),
                                k: -(i as i128),
                            }));
                            from.push((*id, *elem));
                        }
                    }
                    self.merged_from.insert(*new, (which, from));
                }
                joined
            }
            SVal::Opaque(first) => {
                let mut codes = Vec::new();
                for v in vals {
                    match v {
                        SVal::Opaque(c) => codes.push(*c),
                        _ => return self.fresh_opaque(),
                    }
                }
                if codes.iter().all(|c| c == first) {
                    return SVal::Opaque(*first);
                }
                let m = self.fresh();
                for (c, case) in codes.iter().zip(cases.iter_mut()) {
                    if let Some(f) = Form::eq(&Lin::var(m), &Lin::var(*c)) {
                        case.push(f);
                    }
                }
                SVal::Opaque(m)
            }
        }
    }

    fn stmt(&mut self, s: &'p Stmt, mut st: State) -> Out {
        let mut out = Out::default();
        if !self.step(st.pc.len()) {
            return out;
        }
        match s {
            Stmt::Let { name, value, .. } | Stmt::Assign { name, value, .. } => {
                let v = self.eval(value, &mut st);
                self.bind(&mut st, name, v, matches!(s, Stmt::Let { .. }));
                out.normal.push(st);
            }
            Stmt::CompoundAssign {
                name,
                op,
                value,
                line,
            } => {
                let right = self.eval(value, &mut st);
                let left = match st.vars.get(name) {
                    Some(v) => v.clone(),
                    None => self.fresh_opaque(),
                };
                let v = self.binary(op.bin_op(), left, right, &mut st, *line);
                self.bind(&mut st, name, v, false);
                out.normal.push(st);
            }
            Stmt::IndexAssign {
                target,
                index,
                op,
                value,
                line,
            } => {
                self.index_assign(target, index, *op, value, *line, &mut st);
                out.normal.push(st);
            }
            Stmt::FieldAssign { target, value, .. } => {
                let _ = self.eval(value, &mut st);
                if let Some(root) = root_name(target) {
                    self.changed(&mut st, root);
                }
                out.normal.push(st);
            }
            Stmt::If {
                cond,
                then_body,
                else_body,
                ..
            } => {
                let c = self.cond(cond, &mut st);
                let mut yes = st.clone();
                yes.pc.push(c.clone());
                let mut no = st;
                no.pc.push(c.not());
                for (branch, body) in [(yes, then_body), (no, else_body)] {
                    if matches!(branch.pc.last(), Some(Form::False)) {
                        continue;
                    }
                    let o = self.block(body, branch);
                    out.normal.extend(o.normal);
                    out.returns.extend(o.returns);
                    out.breaks.extend(o.breaks);
                    out.continues.extend(o.continues);
                }
            }
            Stmt::While { cond, body, line } => {
                let (invariants, measures, rest) = loop_lines(body);
                self.cut_loop(
                    LoopKind::While { cond },
                    rest,
                    *line,
                    st,
                    &mut out,
                    invariants,
                    measures,
                );
            }
            Stmt::For {
                var,
                iter,
                body,
                line,
            } => {
                let (invariants, measures, rest) = loop_lines(body);
                let kind = match iter {
                    Expr::Range { start, end, .. } => {
                        let a = self.eval(start, &mut st);
                        let b = self.eval(end, &mut st);
                        // A range of anything but whole numbers stops the program, so where
                        // the loop runs both ends are whole numbers, if unknown ones.
                        let whole = |v: SVal, me: &mut Self, st: &mut State| match v {
                            SVal::Int(l) => l,
                            _ => {
                                me.may_fail();
                                me.fresh_int(st)
                            }
                        };
                        let from = whole(a, self, &mut st);
                        let to = whole(b, self, &mut st);
                        LoopKind::Range { var, from, to }
                    }
                    _ => match self.eval(iter, &mut st) {
                        SVal::List { id, len, elem } => LoopKind::Each {
                            var,
                            list: Some((id, len, elem)),
                        },
                        // `for ch in s`: the characters of the text, as `s.chars` gives them.
                        SVal::Opaque(c) if self.texts.contains(&c) => {
                            match self.text_method(&mut st, c, "chars", &[], &[]) {
                                Some(SVal::List { id, len, elem }) => LoopKind::Each {
                                    var,
                                    list: Some((id, len, elem)),
                                },
                                _ => {
                                    self.may_fail();
                                    LoopKind::Each { var, list: None }
                                }
                            }
                        }
                        _ => {
                            self.may_fail();
                            LoopKind::Each { var, list: None }
                        }
                    },
                };
                self.cut_loop(kind, rest, *line, st, &mut out, invariants, measures);
            }
            Stmt::Return { value, line } => {
                let v = match value {
                    Some(e) => self.eval(e, &mut st),
                    None => self.fresh_opaque(),
                };
                out.returns.push((st, v, *line));
            }
            Stmt::Expr { expr, .. } => {
                if let Expr::Call { name, .. } = expr {
                    if is_mark(name) {
                        // A contract or loop line that is not at a head has no meaning; the
                        // parser refuses it.
                        out.normal.push(st);
                        return out;
                    }
                }
                let _ = self.eval(expr, &mut st);
                out.normal.push(st);
            }
            Stmt::Try { body, handler, .. } => {
                self.catches.push(Catch::default());
                let mut names = HashSet::new();
                assigned(body, &mut names);
                self.changed_roots(body, &mut names);
                let before = st.clone();
                let o = self.block(body, st);
                let caught = self.catches.pop().unwrap_or_default();
                out.normal.extend(o.normal);
                out.returns.extend(o.returns);
                out.breaks.extend(o.breaks);
                out.continues.extend(o.continues);
                // The handler starts from wherever the body failed: what the body may have
                // changed by then is not known.
                let mut h = before;
                let mut names: Vec<String> = names.into_iter().collect();
                names.sort();
                for n in names {
                    if let Some(old) = h.vars.get(&n).cloned() {
                        let v = self.havoc_like(&mut h, &old);
                        h.vars.insert(n, v);
                    }
                }
                let reachable = caught.unknown || !caught.fails.is_empty();
                if !caught.unknown {
                    h.pc.push(Form::or(caught.fails));
                }
                if reachable {
                    let o = self.block(handler, h);
                    out.normal.extend(o.normal);
                    out.returns.extend(o.returns);
                    out.breaks.extend(o.breaks);
                    out.continues.extend(o.continues);
                }
            }
            Stmt::Raise { value, .. } => {
                let _ = self.eval(value, &mut st);
                if let Some(c) = self.catches.last_mut() {
                    c.unknown = true;
                } else if self.quiet == 0 {
                    self.unit.raises = true;
                }
            }
            Stmt::Break { .. } => out.breaks.push(st),
            Stmt::Continue { .. } => out.continues.push(st),
        }
        out
    }

    fn bind(&mut self, st: &mut State, name: &str, v: SVal, declares: bool) {
        if !declares && !st.vars.contains_key(name) {
            // A name of the script: what it holds is never relied on.
            return;
        }
        st.shared.retain(|n| n != name);
        st.vars.insert(name.to_string(), v);
    }

    /// The list, map or record `name` holds was changed in place, in a way that is not
    /// followed: its contents are unknown now, and so are those of every parameter that may
    /// be the same object.
    fn changed(&mut self, st: &mut State, name: &str) {
        let Some(old) = st.vars.get(name).cloned() else {
            return;
        };
        let v = self.havoc_like(st, &old);
        st.vars.insert(name.to_string(), v);
        self.shared_changed(st, name);
    }

    fn shared_changed(&mut self, st: &mut State, name: &str) {
        if !st.shared.iter().any(|n| n == name) {
            return;
        }
        for other in st.shared.clone() {
            if other == name {
                continue;
            }
            if let Some(old) = st.vars.get(&other).cloned() {
                let v = self.havoc_like(st, &old);
                st.vars.insert(other, v);
            }
        }
    }

    fn index_assign(
        &mut self,
        target: &'p Expr,
        index: &'p Expr,
        op: Option<CompoundOp>,
        value: &'p Expr,
        line: usize,
        st: &mut State,
    ) {
        let Expr::Var(name, _) = target else {
            let _ = self.eval(index, st);
            let _ = self.eval(value, st);
            if let Some(root) = root_name(target) {
                self.changed(st, root);
            }
            self.may_fail();
            return;
        };
        let idx = self.eval(index, st);
        let mut val = self.eval(value, st);
        let cur = st.vars.get(name).cloned();
        let (Some(SVal::List { id, len, elem }), SVal::Int(i)) = (cur, &idx) else {
            self.changed(st, name);
            self.may_fail();
            return;
        };
        let at = self.list_index(st, &len, i, line);
        if let Some(op) = op {
            let old = self.select(st, id, elem, &at);
            val = self.binary(op.bin_op(), old, val, st, line);
        }
        let new_id = self.next_list;
        self.next_list += 1;
        // What was read of the old list holds for the new one away from `at`.
        let known: Vec<(Vec<Lin>, Var)> = st
            .apps
            .iter()
            .filter(|(s, _, _)| *s == Sym::Sel(id))
            .take(12)
            .map(|(_, a, v)| (a.clone(), *v))
            .collect();
        for (args, old) in known {
            let Some(j) = args.first().cloned() else {
                continue;
            };
            let new = self.app(st, Sym::Sel(new_id), vec![j.clone()]);
            if let (Some(d), Some(same)) = (j.sub(&at), Form::eq(&Lin::var(new), &Lin::var(old))) {
                st.pc.push(Form::or(vec![Form::Eq(d), same]));
            }
        }
        let new_elem = match (&val, elem) {
            (SVal::Int(_), Elem::Int) => Elem::Int,
            _ => Elem::Any,
        };
        self.parents.insert(new_id, (id, at.clone(), elem));
        self.steps.insert(new_id, Step::Write(id, at.clone()));
        let slot = self.app(st, Sym::Sel(new_id), vec![at]);
        self.tie(st, slot, &val, new_elem);
        st.vars.insert(
            name.clone(),
            SVal::List {
                id: new_id,
                len,
                elem: new_elem,
            },
        );
        self.shared_changed(st, name);
    }

    /// The element slot `slot` holds `val`.
    fn tie(&mut self, st: &mut State, slot: Var, val: &SVal, elem: Elem) {
        let f = match val {
            SVal::Int(v) if elem == Elem::Int => Form::eq(&Lin::var(slot), v),
            SVal::Opaque(c) => Form::eq(&Lin::var(slot), &Lin::var(*c)),
            _ => None,
        };
        if let Some(f) = f {
            st.pc.push(f);
        }
    }

    /// The position `i` means in a list of length `len` (a negative index counts from the
    /// end), with the goal that it is inside the list.
    fn list_index(&mut self, st: &mut State, len: &Lin, i: &Lin, line: usize) -> Lin {
        let inside = match (
            i.add(len).and_then(|s| Form::le(&Lin::konst(0), &s)),
            Form::lt(i, len),
        ) {
            (Some(lo), Some(hi)) => Form::and(vec![lo, hi]),
            _ => self.fresh_bool(st),
        };
        self.oblige(st, GoalKind::Index, inside, "", 0, line, None);
        match Form::le(&Lin::konst(0), i) {
            Some(Form::True) => i.clone(),
            Some(f) if self.holds(st, &f) => i.clone(),
            Some(f) => {
                let position = self.fresh();
                self.from_index.insert(position, i.clone());
                let at = Lin::var(position);
                let from_end = i.add(len);
                if let (Some(same), Some(shifted)) =
                    (Form::eq(&at, i), from_end.and_then(|e| Form::eq(&at, &e)))
                {
                    st.pc.push(Form::or(vec![
                        Form::and(vec![f.clone(), same]),
                        Form::and(vec![f.not(), shifted]),
                    ]));
                }
                at
            }
            None => Lin::var(self.fresh()),
        }
    }

    /// The element at position `at` of the list `id`.
    fn select(&mut self, st: &mut State, id: u32, elem: Elem, at: &Lin) -> SVal {
        let known = st.apps.len();
        let v = self.app(st, Sym::Sel(id), vec![at.clone()]);
        if st.apps.len() > known && !self.rules.is_empty() {
            // A list made from another by one change has the other's element everywhere
            // but at the place of the change: what is known of every element of the old
            // list reaches the new one through this.
            if let Some((old, changed, kind)) = self.parents.get(&id).cloned() {
                if self.frame_depth < 6 {
                    self.frame_depth += 1;
                    let before = match self.select(st, old, kind, at) {
                        SVal::Int(l) => Some(l),
                        SVal::Opaque(c) => Some(Lin::var(c)),
                        _ => None,
                    };
                    self.frame_depth -= 1;
                    if let (Some(before), Some(there)) = (before, Form::eq(at, &changed)) {
                        if let Some(same) = Form::eq(&Lin::var(v), &before) {
                            self.push_free(st, Form::or(vec![there.clone(), same]));
                        }
                        // At the place of the change it is what was written there: kept
                        // with the frame, where a question asked without the "equal
                        // positions, equal elements" facts still sees it.
                        let slot = self.app(st, Sym::Sel(id), vec![changed.clone()]);
                        if let Some(written) = Form::eq(&Lin::var(v), &Lin::var(slot)) {
                            self.push_free(st, Form::or(vec![there.not(), written]));
                        }
                    }
                }
            }
            if let Some((which, from)) = self.merged_from.get(&id).cloned() {
                if self.frame_depth < 6 {
                    self.frame_depth += 1;
                    for (i, (list, kind)) in from.into_iter().enumerate() {
                        let before = match self.select(st, list, kind, at) {
                            SVal::Int(l) => Some(l),
                            SVal::Opaque(c) => Some(Lin::var(c)),
                            _ => None,
                        };
                        if let Some(same) = before.and_then(|b| Form::eq(&Lin::var(v), &b)) {
                            let other = Form::Ne(Lin {
                                terms: vec![(which, 1)].into(),
                                k: -(i as i128),
                            });
                            self.push_free(st, Form::or(vec![other, same]));
                        }
                    }
                    self.frame_depth -= 1;
                }
            }
            if self.rule_depth == 0 && !st.rules.is_empty() {
                self.on_read(st, id, at, known);
            }
        }
        match elem {
            Elem::Int => {
                let lin = Lin::var(v);
                self.assume_range(st, &lin);
                SVal::Int(lin)
            }
            Elem::Any => SVal::Opaque(v),
            Elem::Char => {
                self.texts.insert(v);
                let n = self.text_len(st, v);
                if let Some(f) = Form::eq(&n, &Lin::konst(1)) {
                    st.pc.push(f);
                }
                SVal::Opaque(v)
            }
            Elem::Piece(whole) => {
                self.texts.insert(v);
                let n = self.text_len(st, v);
                let w = self.text_len(st, whole);
                if let Some(f) = Form::le(&n, &w) {
                    st.pc.push(f);
                }
                SVal::Opaque(v)
            }
        }
    }

    // ----- statements about every element -----

    /// A list was read at `at` for the first time on this path: every rule that watches the
    /// list is spelled out there. `before` is how many reads were known before this one.
    fn on_read(&mut self, st: &mut State, id: u32, at: &Lin, before: usize) {
        for r in st.rules.clone() {
            let rule = self.rules[r].clone();
            match &rule.kind {
                RuleKind::All { .. } => {
                    for (list, off) in &rule.watch {
                        if *list == id {
                            if let Some(t) = at.add_const(-off) {
                                self.spell_out(r, &t, st);
                            }
                        }
                    }
                }
                RuleKind::Sorted { id: list, .. } if *list == id => {
                    let others: Vec<Lin> = st.apps[..before.min(st.apps.len())]
                        .iter()
                        .rev()
                        .filter(|(s, a, _)| *s == Sym::Sel(id) && a.len() == 1)
                        .take(RULE_BACKLOG)
                        .map(|(_, a, _)| a[0].clone())
                        .collect();
                    for other in others {
                        // Two positions made up for different rules say nothing a proof
                        // here has needed, and every pair costs the solver two
                        // alternatives. Two beside each other (`k` and `k + 1`, the pair a
                        // "not sorted" makes up) are what a list built from this one needs.
                        let beside = at.terms.iter().any(|(v, _)| {
                            self.witnesses.contains(v) && other.terms.iter().any(|(w, _)| w == v)
                        });
                        if self.made_up(at) && self.made_up(&other) && !beside {
                            continue;
                        }
                        self.in_order(r, at, &other, st);
                        self.in_order(r, &other, at, st);
                    }
                }
                RuleKind::Sorted { .. } | RuleKind::Same { .. } => {}
            }
        }
    }

    /// A position made up for a rule.
    fn witness(&mut self) -> Lin {
        let k = self.fresh();
        self.witnesses.insert(k);
        Lin::var(k)
    }

    /// Whether `at` is a position made up for some rule (or one beside it).
    fn made_up(&self, at: &Lin) -> bool {
        at.terms.iter().any(|(v, _)| self.witnesses.contains(v))
    }

    /// The body of rule `r` at position `t`: "the position is one the rule speaks of", what
    /// reading the body there needs (already under that), and the body itself.
    fn rule_at(&mut self, r: usize, t: &Lin, st: &mut State) -> Option<(Form, Form, Form)> {
        let RuleKind::All {
            var,
            lo,
            hi,
            each,
            body,
            negated,
            env,
        } = self.rules[r].kind.clone()
        else {
            return None;
        };
        let inside = Form::and(vec![Form::le(&lo, t)?, Form::lt(t, &hi)?]);
        let now = std::mem::replace(&mut st.vars, (*env).clone());
        let outer = self.side.replace(Vec::new());
        let range_from = self.side_range.len();
        let catches = std::mem::take(&mut self.catches);
        self.rule_depth += 1;
        let read = |me: &mut Self, st: &mut State| {
            let value = match each {
                Some((list, elem)) => me.select(st, list, elem, t),
                None => SVal::Int(t.clone()),
            };
            st.vars.insert(var.to_string(), value);
            let holds = me.cond(body, st);
            match negated {
                true => holds.not(),
                false => holds,
            }
        };
        let mut divides = false;
        visit(body, &mut |e| {
            divides |= matches!(
                e,
                Expr::Binary {
                    op: BinOp::Div | BinOp::Rem,
                    ..
                }
            );
        });
        let (holds, side) = if divides {
            // What a division adds to the path is known only where it can be made.
            let holds = self.guarded(st, inside.clone(), read);
            let mut side = std::mem::replace(&mut self.side, outer).unwrap_or_default();
            side.extend(self.side_range.split_off(range_from));
            (holds, Form::and(side))
        } else {
            // Everything else a body adds to the path is true whatever the position: what
            // an element is called, that it is a 64-bit number, which position an index
            // means. It is read as at a position the rule speaks of, and kept as it is.
            let n = st.pc.len();
            st.pc.push(inside.clone());
            let holds = read(self, st);
            st.pc.remove(n);
            let mut side = std::mem::replace(&mut self.side, outer).unwrap_or_default();
            side.extend(self.side_range.split_off(range_from));
            (holds, Form::or(vec![inside.not(), Form::and(side)]))
        };
        self.rule_depth -= 1;
        self.catches = catches;
        st.vars = now;
        Some((inside, side, holds))
    }

    /// Whether the path has assumed outright that the 0-or-1 name `q` is 1.
    fn known_one(st: &State, q: Var) -> bool {
        let one = Self::is_one(q);
        st.pc.forms().any(|f| match f {
            Form::And(parts) => parts.contains(&one),
            other => *other == one,
        })
    }

    /// Whether `at` is a position the path knows to be there: one the program read, or the
    /// position made up for a statement the path has assumed to be false (some element
    /// really is the one that breaks it, and a later statement has to answer for it).
    fn stands(&self, st: &State, at: &Lin) -> bool {
        at.terms.iter().all(|(v, _)| {
            !self.witnesses.contains(v)
                || self.witness_of.get(v).is_some_and(|q| {
                    let not_one = Self::is_one(*q).not();
                    st.pc.forms().any(|f| match f {
                        Form::And(parts) => parts.contains(&not_one),
                        other => *other == not_one,
                    })
                })
        })
    }

    /// Spells rule `r` out at position `t`: where the rule holds and `t` is a position it
    /// speaks of, the body holds there (and can be read there).
    fn spell_out(&mut self, r: usize, t: &Lin, st: &mut State) {
        if st.insts.len() >= MAX_INSTANCES
            || st.insts.iter().any(|(rule, at, _)| *rule == r && at == t)
        {
            return;
        }
        st.insts.push((r, t.clone(), None));
        let Some((inside, side, holds)) = self.rule_at(r, t, st) else {
            return;
        };
        let (q, readable) = (self.rules[r].q, self.rules[r].readable);
        // Where the path has assumed the rule, its instances need no "if the rule holds".
        // Under a guard the instance is kept for every path, so it keeps its "if".
        let free = self.guard_depth > 0;
        let unless = |st: &State, q: Var| match !free && Self::known_one(st, q) {
            true => Form::False,
            false => Self::is_one(q).not(),
        };
        // An instance without its "if" holds only where the path assumed the rule.
        let assumed = |st: &State, q: Var| !free && Self::known_one(st, q);
        let fact = Form::or(vec![unless(st, q), inside.not(), holds]);
        match assumed(st, q) {
            true => st.pc.push_kind(fact, TAG_INST),
            false => self.push_free_kind(st, fact, TAG_INST),
        }
        if let Some(readable) = readable {
            let fact = Form::or(vec![unless(st, readable), side]);
            match assumed(st, readable) {
                true => st.pc.push_kind(fact, TAG_INST),
                false => self.push_free_kind(st, fact, TAG_INST),
            }
        }
    }

    /// For the sorted list of rule `r`: where `a <= b` are both positions of the list, the
    /// element at `a` is not above the one at `b`.
    fn in_order(&mut self, r: usize, a: &Lin, b: &Lin, st: &mut State) {
        let RuleKind::Sorted { id, len } = self.rules[r].kind.clone() else {
            return;
        };
        if a == b
            || st.insts.len() >= MAX_INSTANCES
            || st
                .insts
                .iter()
                .any(|(rule, x, y)| *rule == r && x == a && y.as_ref() == Some(b))
        {
            return;
        }
        st.insts.push((r, a.clone(), Some(b.clone())));
        let (x, y) = (
            Lin::var(self.app(st, Sym::Sel(id), vec![a.clone()])),
            Lin::var(self.app(st, Sym::Sel(id), vec![b.clone()])),
        );
        let parts = (
            Form::le(&Lin::konst(0), a),
            Form::le(a, b),
            Form::lt(b, &len),
            Form::le(&x, &y),
        );
        if let (Some(first), Some(order), Some(last), Some(elements)) = parts {
            let q = self.rules[r].q;
            let assumed = self.guard_depth == 0 && Self::known_one(st, q);
            let unless = match assumed {
                true => Form::False,
                false => Self::is_one(q).not(),
            };
            let fact = Form::or(vec![unless, first.not(), order.not(), last.not(), elements]);
            match assumed {
                true => st.pc.push_kind(fact, TAG_INST),
                false => self.push_free_kind(st, fact, TAG_INST),
            }
        }
    }

    /// `all([body for var in iter])` in a line: the 0-or-1 name that says whether it holds,
    /// tied to the body by a rule. `None` where the statement is not one this file reads.
    fn all_elements(
        &mut self,
        body: &'p Expr,
        negated: bool,
        var: &'p str,
        iter: &'p Expr,
        line: usize,
        st: &mut State,
    ) -> Option<SVal> {
        if self.rules.len() >= MAX_RULES || self.rule_depth > 2 {
            return None;
        }
        let (lo, hi, each) = match iter {
            Expr::Range { start, end, .. } => match (self.eval(start, st), self.eval(end, st)) {
                (SVal::Int(a), SVal::Int(b)) => (a, b, None),
                _ => return None,
            },
            Expr::Var(name, _) => match st.vars.get(name) {
                Some(SVal::List { id, len, elem }) => {
                    (Lin::konst(0), len.clone(), Some((*id, *elem)))
                }
                _ => return None,
            },
            _ => return None,
        };
        self.rule_over(body, negated, var, lo, hi, each, line, st)
    }

    /// The rule "`body` holds at every position from `lo` up to `hi`" (of the list `each`,
    /// with `var` its element there; otherwise `var` is the position), and the 0-or-1 name
    /// that says whether it holds.
    #[allow(clippy::too_many_arguments)]
    fn rule_over(
        &mut self,
        body: &'p Expr,
        negated: bool,
        var: &'p str,
        lo: Lin,
        hi: Lin,
        each: Option<(u32, Elem)>,
        line: usize,
        st: &mut State,
    ) -> Option<SVal> {
        if self.rules.len() >= MAX_RULES || self.rule_depth > 2 {
            return None;
        }
        let q = self.fresh();
        Self::zero_or_one(st, q);
        let r = self.rules.len();
        self.rules.push(Rule {
            q,
            readable: None,
            kind: RuleKind::All {
                var,
                lo,
                hi,
                each,
                body,
                negated,
                env: Rc::new(st.vars.clone()),
            },
            watch: Vec::new(),
        });
        let before = st.apps.len();
        // Where it does not hold, some position shows that.
        let k = self.witness();
        if let [(v, _)] = k.terms.as_slice() {
            self.witness_of.insert(*v, q);
        }
        let (inside, side, holds) = self.rule_at(r, &k, st)?;
        st.pc.push(Form::or(vec![
            Self::is_one(q),
            Form::and(vec![inside, holds.not()]),
        ]));
        // The reads the body made at that position say which reads call for the body.
        let mut watch: Vec<(u32, i128)> = Vec::new();
        for (sym, args, _) in &st.apps[before..] {
            if let (Sym::Sel(list), [at]) = (sym, args.as_slice()) {
                // A position that stands for an index is watched as that index.
                let index = match at.terms.as_slice() {
                    [(v, 1)] if at.k == 0 => self.from_index.get(v).unwrap_or(at),
                    _ => at,
                };
                if let Some(off) = index.sub(&k).and_then(|d| d.as_const()) {
                    if !watch.contains(&(*list, off)) {
                        watch.push((*list, off));
                    }
                }
            }
        }
        self.rules[r].watch = watch;
        // The same for "it can be read everywhere", when something in the body can fail
        // at a position the rule speaks of, as far as this path knows.
        if !matches!(side, Form::True) && !self.holds(st, &side) {
            let readable = self.fresh();
            Self::zero_or_one(st, readable);
            self.rules[r].readable = Some(readable);
            let k = self.witness();
            let (_, side, _) = self.rule_at(r, &k, st)?;
            st.pc
                .push(Form::or(vec![Self::is_one(readable), side.not()]));
            self.oblige(
                st,
                GoalKind::Index,
                Self::is_one(readable),
                "",
                0,
                line,
                None,
            );
        }
        // The positions made up here are positions the rules met before speak of too, and
        // this rule speaks of the positions read before it.
        let made: Vec<(u32, Lin)> = st.apps[before..]
            .iter()
            .filter_map(|(s, a, _)| match (s, a.as_slice()) {
                (Sym::Sel(list), [at]) => Some((*list, at.clone())),
                _ => None,
            })
            .collect();
        if self.rule_depth == 0 {
            for (list, at) in made {
                self.on_read(st, list, &at, before);
            }
        }
        let earlier: Vec<Lin> = st.apps[..before]
            .iter()
            .rev()
            .filter_map(|(s, a, _)| match (s, a.as_slice()) {
                (Sym::Sel(list), [at]) if self.stands(st, at) => Some(
                    self.rules[r]
                        .watch
                        .iter()
                        .filter(|(l, _)| l == list)
                        .filter_map(|(_, off)| at.add_const(-off))
                        .collect::<Vec<_>>(),
                ),
                _ => None,
            })
            .flatten()
            .take(RULE_BACKLOG)
            .collect();
        st.rules.push(r);
        for t in earlier {
            self.spell_out(r, &t, st);
        }
        Some(SVal::Bool(Self::is_one(q)))
    }

    /// `xs == xs.sorted` in a line, for a list of whole numbers: the 0-or-1 name that says
    /// whether the list is in ascending order.
    fn sorted(&mut self, name: &str, st: &mut State) -> Option<SVal> {
        let Some(SVal::List {
            id,
            len,
            elem: Elem::Int,
        }) = st.vars.get(name).cloned()
        else {
            return None;
        };
        if self.rules.len() >= MAX_RULES {
            return None;
        }
        // One name per list and path: the same statement met twice is the same statement.
        if let Some(r) = st.rules.iter().copied().find(
            |r| matches!(&self.rules[*r].kind, RuleKind::Sorted { id: list, .. } if *list == id),
        ) {
            return Some(SVal::Bool(Self::is_one(self.rules[r].q)));
        }
        let q = self.fresh();
        Self::zero_or_one(st, q);
        let r = self.rules.len();
        self.rules.push(Rule {
            q,
            readable: None,
            kind: RuleKind::Sorted {
                id,
                len: len.clone(),
            },
            watch: Vec::new(),
        });
        let before = st.apps.len();
        // Where it is not sorted, two neighbours are the wrong way round.
        let k = self.witness();
        let next = k.add_const(1)?;
        // Read like any element: a list made from another by one change brings what is
        // known of the other along, and the rules that watch either list see the two.
        let (SVal::Int(x), SVal::Int(y)) = (
            self.select(st, id, Elem::Int, &k),
            self.select(st, id, Elem::Int, &next),
        ) else {
            return None;
        };
        st.pc.push(Form::or(vec![
            Self::is_one(q),
            Form::and(vec![
                Form::le(&Lin::konst(0), &k)?,
                Form::lt(&next, &len)?,
                Form::lt(&y, &x)?,
            ]),
        ]));
        let earlier: Vec<Lin> = st.apps[..before]
            .iter()
            .rev()
            .filter(|(s, a, _)| *s == Sym::Sel(id) && a.len() == 1 && !self.made_up(&a[0]))
            .take(RULE_BACKLOG)
            .map(|(_, a, _)| a[0].clone())
            .collect();
        st.rules.push(r);
        for (i, a) in earlier.iter().enumerate() {
            for b in [&k, &next] {
                self.in_order(r, a, b, st);
                self.in_order(r, b, a, st);
            }
            for b in &earlier[i + 1..] {
                self.in_order(r, a, b, st);
                self.in_order(r, b, a, st);
            }
        }
        Some(SVal::Bool(Self::is_one(q)))
    }

    // ----- counting elements -----

    /// How many elements of the list `id` equal `v`. A list made from another by one
    /// change counts as the other, give or take the element written, added or taken off, and
    /// the statements "same elements" that the path has met about the list are spelled out
    /// at `v`.
    fn count(&mut self, st: &mut State, id: u32, elem: Elem, v: &Lin) -> Lin {
        let known = st.apps.len();
        let c = self.app(st, Sym::Count(id), vec![v.clone()]);
        if st.apps.len() == known {
            return Lin::var(c);
        }
        if let Some(f) = Form::le(&Lin::konst(0), &Lin::var(c)) {
            self.push_free(st, f);
        }
        if self.count_depth < 12 {
            self.count_depth += 1;
            if let Some((which, from)) = self.merged_from.get(&id).cloned() {
                for (i, (list, _)) in from.into_iter().enumerate() {
                    let before = self.count(st, list, elem, v);
                    if let Some(same) = Form::eq(&Lin::var(c), &before) {
                        let other = Form::Ne(Lin {
                            terms: vec![(which, 1)].into(),
                            k: -(i as i128),
                        });
                        self.push_free(st, Form::or(vec![other, same]));
                    }
                }
            }
            if let Some(step) = self.steps.get(&id).cloned() {
                let (old, gone, added) = match step {
                    Step::Write(old, at) => (old, Some((old, at.clone())), Some((id, at))),
                    Step::Push(old, at) => (old, None, Some((id, at))),
                    Step::Pop(old, at) => (old, Some((old, at)), None),
                    Step::Same(old) => (old, None, None),
                };
                let before = self.count(st, old, elem, v);
                let mut sum = before;
                let mut ok = true;
                for (sign, part) in [(-1, gone), (1, added)] {
                    let Some((list, at)) = part else {
                        continue;
                    };
                    let e = self.equals(st, list, elem, &at, v);
                    match sum.add_scaled(&Lin::var(e), sign) {
                        Some(next) => sum = next,
                        None => ok = false,
                    }
                }
                if ok {
                    if let Some(f) = Form::eq(&Lin::var(c), &sum) {
                        self.push_free(st, f);
                    }
                }
            }
            // Statements about this list are spelled out at the value.
            for r in st.rules.clone() {
                if let RuleKind::Same { a, b } = self.rules[r].kind {
                    if a == id || b == id {
                        self.spell_same(r, v, elem, st);
                    }
                }
            }
            self.count_depth -= 1;
        }
        Lin::var(c)
    }

    /// A 0-or-1 name that is 1 exactly where the element at `at` of the list `id` is `v`.
    fn equals(&mut self, st: &mut State, id: u32, elem: Elem, at: &Lin, v: &Lin) -> Var {
        let x = match self.select(st, id, elem, at) {
            SVal::Int(l) => l,
            SVal::Opaque(c) => Lin::var(c),
            _ => Lin::var(self.fresh()),
        };
        let e = self.fresh();
        Self::zero_or_one_free(self, st, e);
        if let Some(d) = x.sub(v) {
            self.push_free(st, Form::or(vec![Form::Ne(d.clone()), Self::is_one(e)]));
            self.push_free(st, Form::or(vec![Form::Eq(d), Form::Eq(Lin::var(e))]));
        }
        e
    }

    /// [`Prover::zero_or_one`], kept for every path.
    fn zero_or_one_free(&mut self, st: &mut State, v: Var) {
        let low = Form::Le(Lin {
            terms: vec![(v, -1)].into(),
            k: 0,
        });
        let high = Form::Le(Lin {
            terms: vec![(v, 1)].into(),
            k: -1,
        });
        self.push_free(st, low);
        self.push_free(st, high);
    }

    /// The "same elements" rule `r` at the value `v`: where it holds, both lists count `v`
    /// as often.
    fn spell_same(&mut self, r: usize, v: &Lin, elem: Elem, st: &mut State) {
        let RuleKind::Same { a, b } = self.rules[r].kind else {
            return;
        };
        if st.insts.len() >= MAX_INSTANCES
            || st.insts.iter().any(|(rule, at, _)| *rule == r && at == v)
        {
            return;
        }
        st.insts.push((r, v.clone(), None));
        let (ca, cb) = (self.count(st, a, elem, v), self.count(st, b, elem, v));
        let q = self.rules[r].q;
        let assumed = self.guard_depth == 0 && Self::known_one(st, q);
        let unless = match assumed {
            true => Form::False,
            false => Self::is_one(q).not(),
        };
        if let Some(same) = Form::eq(&ca, &cb) {
            match assumed {
                true => st.pc.push(Form::or(vec![unless, same])),
                false => self.push_free(st, Form::or(vec![unless, same])),
            }
        }
    }

    /// `a.sorted == b.sorted` in a line, for two lists: the 0-or-1 name that says whether
    /// they hold the same elements.
    fn same_elements(&mut self, a: &SVal, b: &SVal, st: &mut State) -> Option<SVal> {
        let (
            SVal::List {
                id: a, elem: ea, ..
            },
            SVal::List {
                id: b, elem: eb, ..
            },
        ) = (a, b)
        else {
            return None;
        };
        let (a, b) = (*a, *b);
        if a == b {
            return Some(SVal::Bool(Form::True));
        }
        if self.rules.len() >= MAX_RULES {
            return None;
        }
        let elem = if *ea == Elem::Int && *eb == Elem::Int {
            Elem::Int
        } else {
            Elem::Any
        };
        if let Some(r) = st.rules.iter().copied().find(|r| {
            matches!(self.rules[*r].kind, RuleKind::Same { a: x, b: y } if (x, y) == (a, b) || (x, y) == (b, a))
        }) {
            return Some(SVal::Bool(Self::is_one(self.rules[r].q)));
        }
        let q = self.fresh();
        Self::zero_or_one(st, q);
        let r = self.rules.len();
        self.rules.push(Rule {
            q,
            readable: None,
            kind: RuleKind::Same { a, b },
            watch: Vec::new(),
        });
        // Where it does not hold, some value is counted differently.
        let w = self.fresh();
        self.witness_of.insert(w, q);
        let wl = Lin::var(w);
        if elem == Elem::Int {
            self.assume_range(st, &wl);
        }
        let (ca, cb) = (self.count(st, a, elem, &wl), self.count(st, b, elem, &wl));
        if let Some(diff) = ca.sub(&cb) {
            st.pc.push(Form::or(vec![Self::is_one(q), Form::Ne(diff)]));
        }
        // Where it holds, the counts agree at every value counted in either list so far.
        let values: Vec<Lin> = st
            .apps
            .iter()
            .filter(|(s, _, _)| matches!(s, Sym::Count(x) if *x == a || *x == b))
            .filter_map(|(_, args, _)| args.first().cloned())
            .filter(|v| *v != wl)
            .take(RULE_BACKLOG)
            .collect();
        st.rules.push(r);
        self.spell_same(r, &wl, elem, st);
        for v in values {
            self.spell_same(r, &v, elem, st);
        }
        Some(SVal::Bool(Self::is_one(q)))
    }

    // ----- loops -----

    /// The lists among `changes` that every pass of the loop leaves with the elements they
    /// had before the loop, each as many times (a sort that only swaps): found the way the
    /// other loop facts are, by assuming it at the head of a pass and asking at its end,
    /// dropping what is not kept, until what is left is kept. Only lists the body changes by
    /// storing at an index are tried.
    #[allow(clippy::too_many_arguments)]
    fn same_kept(
        &mut self,
        kind: &LoopKind<'p>,
        body: &'p [Stmt],
        st: &State,
        changes: &[String],
        first: Option<&Lin>,
        invariants: &[Line<'p>],
        found: &[Cand],
        none_yet: &[&'p Expr],
    ) -> Vec<String> {
        let mut cands: Vec<String> = changes
            .iter()
            .filter(|n| matches!(st.vars.get(*n), Some(SVal::List { .. })))
            .filter(|n| self.stores_only(body, n))
            .take(2)
            .cloned()
            .collect();
        if cands.is_empty() || self.same_depth > 1 || self.rules.len() + 8 >= MAX_RULES {
            return Vec::new();
        }
        self.same_depth += 1;
        let rules = self.rules.len();
        let mut result = Vec::new();
        for _ in 0..3 {
            let (mut head, counter) = self.loop_head(kind, st, changes, first);
            for c in found {
                if let Some(f) = self.instantiate(c, &head) {
                    head.pc.push(f);
                }
            }
            for c in none_yet {
                if let Some(f) = self.none_so_far(kind, c, &mut head) {
                    head.pc.push(f);
                }
            }
            self.quiet += 1;
            let guard = Self::in_pass(kind, counter.as_ref());
            for l in invariants {
                let c = self.invariant_at(kind, l, &mut head, guard.as_ref());
                head.pc.push(c);
            }
            for n in &cands {
                if let (Some(h), Some(p)) = (head.vars.get(n).cloned(), st.vars.get(n).cloned()) {
                    if let Some(SVal::Bool(f)) = self.same_elements(&h, &p, &mut head) {
                        head.pc.push(f);
                    }
                }
            }
            let mut pass = head;
            match kind {
                LoopKind::While { cond } => {
                    let c = self.cond(cond, &mut pass);
                    pass.pc.push(c);
                }
                _ => {
                    if let Some(more) = Self::in_pass(kind, counter.as_ref()) {
                        pass.pc.push(more);
                    }
                }
            }
            let o = self.block(body, pass);
            self.quiet -= 1;
            let mut ends = o.normal;
            ends.extend(o.continues);
            let mut kept = Vec::new();
            for n in &cands {
                let mut all = true;
                for end in &mut ends {
                    let held = match (end.vars.get(n).cloned(), st.vars.get(n).cloned()) {
                        (Some(e), Some(p)) => match self.same_elements(&e, &p, end) {
                            Some(SVal::Bool(f)) => self.holds(end, &f),
                            _ => false,
                        },
                        _ => false,
                    };
                    if !held {
                        all = false;
                        break;
                    }
                }
                if all {
                    kept.push(n.clone());
                }
            }
            if kept.len() == cands.len() {
                result = kept;
                break;
            }
            cands = kept;
            if cands.is_empty() {
                break;
            }
        }
        // What the trial passes made up is of no use to the passes that count.
        self.rules.truncate(rules);
        self.same_depth -= 1;
        result
    }

    /// Whether everything `body` does to the list `name` is to store at an index: no
    /// assignment to the name, no method that changes it, no call that is given it.
    fn stores_only(&self, body: &[Stmt], name: &str) -> bool {
        let mut whole = HashSet::new();
        assigned(body, &mut whole);
        if whole.contains(name) {
            return false;
        }
        fn walk(me: &Prover<'_>, stmts: &[Stmt], name: &str, stores: &mut bool) -> bool {
            for s in stmts {
                let mut other = HashSet::new();
                match s {
                    Stmt::IndexAssign {
                        target,
                        index,
                        value,
                        ..
                    } => {
                        if matches!(target, Expr::Var(n, _) if n == name) {
                            *stores = true;
                        } else if root_name(target) == Some(name) {
                            return false;
                        }
                        me.changed_in_expr(index, &mut other);
                        me.changed_in_expr(value, &mut other);
                    }
                    Stmt::If {
                        cond,
                        then_body,
                        else_body,
                        ..
                    } => {
                        me.changed_in_expr(cond, &mut other);
                        if !walk(me, then_body, name, stores) || !walk(me, else_body, name, stores)
                        {
                            return false;
                        }
                    }
                    Stmt::While { cond, body, .. } => {
                        me.changed_in_expr(cond, &mut other);
                        if !walk(me, body, name, stores) {
                            return false;
                        }
                    }
                    Stmt::For { iter, body, .. } => {
                        me.changed_in_expr(iter, &mut other);
                        if !walk(me, body, name, stores) {
                            return false;
                        }
                    }
                    Stmt::Let { value, .. }
                    | Stmt::Assign { value, .. }
                    | Stmt::CompoundAssign { value, .. } => me.changed_in_expr(value, &mut other),
                    Stmt::Expr { expr, .. } => me.changed_in_expr(expr, &mut other),
                    Stmt::Return { value: Some(v), .. } => me.changed_in_expr(v, &mut other),
                    Stmt::Return { value: None, .. }
                    | Stmt::Break { .. }
                    | Stmt::Continue { .. } => {}
                    _ => return false,
                }
                if other.contains(name) {
                    return false;
                }
            }
            true
        }
        let mut stores = false;
        walk(self, body, name, &mut stores) && stores
    }

    /// Names of the enclosing function that the statements may change.
    fn loop_changes(&self, body: &'p [Stmt], st: &State) -> Vec<String> {
        let mut names = HashSet::new();
        assigned(body, &mut names);
        self.changed_roots(body, &mut names);
        let mut names: Vec<String> = names
            .into_iter()
            .filter(|n| st.vars.contains_key(n))
            .collect();
        // A parameter that may be the same object as a changed one changes with it.
        if names.iter().any(|n| st.shared.contains(n)) {
            for n in &st.shared {
                if !names.contains(n) {
                    names.push(n.clone());
                }
            }
        }
        names.sort();
        names
    }

    /// The condition of an `invariant` line at a loop head. In a `for x in list` loop a line
    /// that names `x` is about the passes only: it is owed and known where `in_pass` holds.
    fn invariant_at(
        &mut self,
        kind: &LoopKind<'p>,
        line: &Line<'p>,
        st: &mut State,
        in_pass: Option<&Form>,
    ) -> Form {
        let names_var = match kind.var() {
            Some(v) if !kind.var_at_exit() => mentions(line.0, v),
            _ => false,
        };
        match (names_var, in_pass) {
            (true, Some(g)) => {
                let g = g.clone();
                let inner =
                    self.guarded(st, g.clone(), |me, st| me.contract_cond(line.0, st, None));
                Form::or(vec![g.not(), inner])
            }
            // Where a pass starts is not known (a `for` over something that is not a list
            // this file reads): the line holds where it does, and that is all.
            (true, None) => {
                let g = self.fresh_bool(st);
                let inner =
                    self.guarded(st, g.clone(), |me, st| me.contract_cond(line.0, st, None));
                Form::or(vec![g.not(), inner])
            }
            _ => self.contract_cond(line.0, st, None),
        }
    }

    /// "The counter `c` is inside the loop's range": a pass starts there.
    fn in_pass(kind: &LoopKind<'p>, c: Option<&Lin>) -> Option<Form> {
        match (kind, c) {
            (LoopKind::Range { to, .. }, Some(c)) => Form::lt(c, to),
            (
                LoopKind::Each {
                    list: Some((_, len, _)),
                    ..
                },
                Some(c),
            ) => Form::lt(c, len),
            _ => None,
        }
    }

    /// A loop, cut at its head.
    #[allow(clippy::too_many_arguments)]
    fn cut_loop(
        &mut self,
        kind: LoopKind<'p>,
        body: &'p [Stmt],
        line: usize,
        mut st: State,
        out: &mut Out,
        invariants: Vec<Line<'p>>,
        measures: Vec<Line<'p>>,
    ) {
        let saved_var = kind.var().and_then(|v| st.vars.get(v).cloned());
        let changes = self.loop_changes(body, &st);
        // An empty list the loop only ever gives whole numbers to is a list of whole
        // numbers from the start: nothing is in it yet, so nothing in it is anything else.
        for n in &changes {
            let empty = matches!(
                st.vars.get(n),
                Some(SVal::List { len, elem: Elem::Any, .. }) if len.as_const() == Some(0)
            );
            let ints: Vec<&str> = match &kind {
                LoopKind::Range { var, .. }
                | LoopKind::Each {
                    var,
                    list: Some((_, _, Elem::Int)),
                } => vec![*var],
                _ => Vec::new(),
            };
            if empty && gets_only_ints(body, n, &st, &ints) {
                if let Some(SVal::List { elem, .. }) = st.vars.get_mut(n) {
                    *elem = Elem::Int;
                }
            }
        }
        // The counter of a `for` loop: its value at the head of the first pass.
        let first = match &kind {
            LoopKind::Range { from, .. } => Some(from.clone()),
            LoopKind::Each { list: Some(_), .. } => Some(Lin::konst(0)),
            _ => None,
        };
        // 1. The `invariant` lines hold when the loop is reached.
        {
            let mut at_entry = st.clone();
            self.bind_loop_var(&kind, &mut at_entry, first.as_ref());
            let guard = Self::in_pass(&kind, first.as_ref());
            for l in &invariants {
                let goal = self.invariant_at(&kind, l, &mut at_entry, guard.as_ref());
                self.owe_range(&at_entry, l.2, line);
                self.oblige(
                    &mut at_entry,
                    GoalKind::InvEntry,
                    goal,
                    l.1,
                    l.2,
                    line,
                    None,
                );
            }
        }
        // 2. Facts the loop keeps without being told.
        let (found, none_yet) = self.infer(&kind, body, &st, &changes, first.as_ref(), &invariants);
        // 2b. Lists the loop only stores elements in that keep the elements they had.
        let same = self.same_kept(
            &kind,
            body,
            &st,
            &changes,
            first.as_ref(),
            &invariants,
            &found,
            &none_yet,
        );
        // 3. The head of some pass: what the loop changes is unknown, the facts hold.
        let before: HashMap<String, SVal> = st.vars.clone();
        let (mut head, counter) = self.loop_head(&kind, &st, &changes, first.as_ref());
        // The found facts first: a written line about every element is cheaper to read
        // where its range is already known to lie inside the list.
        for c in &found {
            if let Some(f) = self.instantiate(c, &head) {
                head.pc.push(f);
            }
        }
        for c in &none_yet {
            if let Some(f) = self.none_so_far(&kind, c, &mut head) {
                head.pc.push(f);
            }
        }
        self.quiet += 1;
        let guard = Self::in_pass(&kind, counter.as_ref());
        for l in &invariants {
            let c = self.invariant_at(&kind, l, &mut head, guard.as_ref());
            head.pc.push(c);
        }
        for n in &same {
            if let (Some(h), Some(p)) = (head.vars.get(n).cloned(), before.get(n).cloned()) {
                if let Some(SVal::Bool(f)) = self.same_elements(&h, &p, &mut head) {
                    head.pc.push(f);
                }
            }
        }
        self.quiet -= 1;
        // 4. The loop ends here...
        let (mut pass, mut exit) = (head.clone(), head);
        match &kind {
            LoopKind::While { cond } => {
                let c = self.cond(cond, &mut pass);
                // The condition is read the same way on the way out.
                exit.pc = pass.pc.clone();
                exit.apps = pass.apps.clone();
                exit.insts = pass.insts.clone();
                exit.pc.push(c.not());
                pass.pc.push(c);
            }
            _ => {
                if let Some(more) = Self::in_pass(&kind, counter.as_ref()) {
                    exit.pc.push(more.not());
                    pass.pc.push(more);
                }
            }
        }
        // 5. ...or one more pass runs and must leave the facts as it found them.
        let mut starts: Vec<(Lin, Line<'p>)> = Vec::new();
        for m in &measures {
            match self.amount(m.0, &mut pass) {
                Some((at_start, side)) => {
                    self.owe_range(&pass, m.2, line);
                    if let Some(low) = Form::le(&Lin::konst(0), &at_start) {
                        let goal = Form::and(vec![side, low]);
                        self.oblige(&mut pass, GoalKind::Bounded, goal, m.1, m.2, line, None);
                    }
                    starts.push((at_start, *m));
                }
                None => self.hint(format!(
                    "the `decreases` line of the loop on line {line} is not a whole number here"
                )),
            }
        }
        // A `while` loop with no `decreases` line: an amount read off its condition that is 0
        // or more where a pass starts and smaller where it ends shows the loop ends.
        let mut guesses: Vec<Guess<'p>> = Vec::new();
        if let LoopKind::While { cond } = &kind {
            if measures.is_empty() && self.quiet == 0 && self.following.len() <= 1 {
                guesses = self.guess_measures(cond, &mut pass);
            }
        }
        let o = self.block(body, pass);
        out.returns.extend(o.returns);
        let mut ends = o.normal;
        ends.extend(o.continues);
        for end in &mut ends {
            let mut kept = Vec::with_capacity(guesses.len());
            for g in guesses {
                let smaller = self
                    .measure_of(g.hi, g.lo, g.k, end)
                    .and_then(|now| Form::lt(&now, &g.start))
                    .is_some_and(|less| self.holds(end, &less));
                if smaller {
                    kept.push(g);
                }
            }
            guesses = kept;
        }
        let found_end = guesses.first().map(|g| {
            let shown = match (show_amount(g.hi), show_amount(g.lo), g.lo) {
                // `n >= 10` gives `n - 9`, not `n - 10 + 1`.
                (Some(h), _, Expr::IntLit(c, _)) => match i128::from(*c) - g.k {
                    0 => h,
                    d if d > 0 => format!("{h} - {d}"),
                    d => format!("{h} + {}", -d),
                },
                (Some(h), Some(l), _) => match g.k {
                    0 => format!("{h} - {l}"),
                    k if k > 0 => format!("{h} - {l} + {k}"),
                    k => format!("{h} - {l} - {}", -k),
                },
                _ => String::new(),
            };
            (line, shown)
        });
        for mut end in ends {
            // Every name the pass changed must still be of the kind it had: the head assumed so.
            for n in &changes {
                let kept = match (before.get(n), end.vars.get(n)) {
                    (Some(SVal::Int(_)), Some(SVal::Int(_)))
                    | (Some(SVal::Bool(_)), Some(SVal::Bool(_)))
                    | (Some(SVal::Opaque(_)), _)
                    | (None, _) => true,
                    (Some(SVal::List { elem: was, .. }), Some(SVal::List { elem: is, .. })) => {
                        *was == Elem::Any || was == is
                    }
                    _ => false,
                };
                if !kept {
                    self.give_up(format!(
                        "`{n}` changes its kind of value inside the loop on line {line}"
                    ));
                }
            }
            let next = counter.as_ref().and_then(|c| c.add_const(1));
            self.bind_loop_var(&kind, &mut end, next.as_ref());
            let guard = Self::in_pass(&kind, next.as_ref());
            for l in &invariants {
                if every_element(l.0) {
                    // Asked on a copy of its own: what such a line adds to the path (a
                    // made-up position, the other rules spelled out there) is of no use
                    // to the next line and would stand in its way.
                    let mut alone = end.clone();
                    let goal = self.invariant_at(&kind, l, &mut alone, guard.as_ref());
                    self.owe_range(&alone, l.2, line);
                    self.oblige(&mut alone, GoalKind::InvKept, goal, l.1, l.2, line, None);
                    continue;
                }
                let goal = self.invariant_at(&kind, l, &mut end, guard.as_ref());
                self.owe_range(&end, l.2, line);
                self.oblige(&mut end, GoalKind::InvKept, goal, l.1, l.2, line, None);
            }
            for (at_start, m) in &starts {
                if let Some((now, side)) = self.amount(m.0, &mut end) {
                    self.owe_range(&end, m.2, line);
                    if let Some(less) = Form::lt(&now, at_start) {
                        let goal = Form::and(vec![side, less]);
                        self.oblige(&mut end, GoalKind::Decreases, goal, m.1, m.2, line, None);
                    }
                }
            }
        }
        if matches!(kind, LoopKind::While { .. }) && measures.is_empty() && self.quiet == 0 {
            match found_end {
                Some(found) if self.following.len() <= 1 => {
                    if !self.unit.found_measures.iter().any(|(l, _)| *l == line) {
                        self.unit.found_measures.push(found);
                    }
                }
                _ => self.unit.open_loops.push(line),
            }
        }
        if invariants.is_empty()
            && self.quiet == 0
            && self.following.len() <= 1
            && !self.unit.plain_loops.iter().any(|l| l.0 == line)
        {
            let counter = kind.var();
            let names: Vec<String> = changes
                .iter()
                .filter(|n| Some(n.as_str()) != counter)
                .cloned()
                .collect();
            self.unit.plain_loops.push((line, names));
        }
        // 6. After the loop: it ended at its head, or a `break` left it.
        let mut after = vec![exit];
        after.extend(o.breaks);
        for mut s in after {
            match (kind.var(), &saved_var) {
                (Some(v), Some(old)) => {
                    s.vars.insert(v.to_string(), old.clone());
                }
                (Some(v), None) => {
                    s.vars.remove(v);
                }
                _ => {}
            }
            out.normal.push(s);
        }
    }

    /// The state at the head of some pass: every name the loop changes holds an unknown
    /// value of its kind, and the counter of a `for` loop is somewhere in its range.
    fn loop_head(
        &mut self,
        kind: &LoopKind<'p>,
        st: &State,
        changes: &[String],
        first: Option<&Lin>,
    ) -> (State, Option<Lin>) {
        let mut head = st.clone();
        for n in changes {
            if let Some(old) = head.vars.get(n).cloned() {
                let v = self.havoc_like(&mut head, &old);
                head.vars.insert(n.clone(), v);
            }
        }
        let counter = first.map(|_| Lin::var(self.fresh()));
        if let Some(c) = &counter {
            let (from, to) = match kind {
                LoopKind::Range { from, to, .. } => (from.clone(), to.clone()),
                LoopKind::Each {
                    list: Some((_, len, _)),
                    ..
                } => (Lin::konst(0), len.clone()),
                LoopKind::Each { list: None, .. } | LoopKind::While { .. } => {
                    (Lin::konst(0), Lin::konst(0))
                }
            };
            // from <= c, and c <= to unless the loop never runs (then c == from).
            if let (Some(lo), Some(hi), Some(same)) =
                (Form::le(&from, c), Form::le(c, &to), Form::eq(c, &from))
            {
                head.pc.push(lo);
                head.pc.push(Form::or(vec![hi, same]));
            }
        }
        self.bind_loop_var(kind, &mut head, counter.as_ref());
        (head, counter)
    }

    fn bind_loop_var(&mut self, kind: &LoopKind<'p>, st: &mut State, counter: Option<&Lin>) {
        match kind {
            LoopKind::Range { var, .. } => {
                let v = match counter {
                    Some(c) => SVal::Int(c.clone()),
                    None => SVal::Int(self.fresh_int(st)),
                };
                st.vars.insert((*var).to_string(), v);
            }
            LoopKind::Each { var, list } => {
                let v = match (list, counter) {
                    (Some((id, _, elem)), Some(c)) => self.select(st, *id, *elem, c),
                    _ => self.fresh_opaque(),
                };
                st.vars.insert((*var).to_string(), v);
                // How many elements have been passed: no program can write this name, and
                // the facts a loop is found to keep may speak of it.
                if let (Some(_), Some(c)) = (list, counter) {
                    st.vars.insert(each_position(var), SVal::Int(c.clone()));
                }
            }
            LoopKind::While { .. } => {}
        }
    }

    /// Amounts read off the condition of a `while` loop that are 0 or more where a pass
    /// starts (`st` holds the condition): `hi - lo` for `lo < hi`, `hi - lo + 1` for
    /// `lo <= hi`, either way round for `!=`, for each part of an `and`.
    fn guess_measures(&mut self, cond: &'p Expr, st: &mut State) -> Vec<Guess<'p>> {
        fn parts<'a>(e: &'a Expr, out: &mut Vec<&'a Expr>) {
            match e {
                Expr::Binary {
                    op: BinOp::And,
                    left,
                    right,
                    ..
                } => {
                    parts(left, out);
                    parts(right, out);
                }
                other => out.push(other),
            }
        }
        let mut conds = Vec::new();
        parts(cond, &mut conds);
        let mut out = Vec::new();
        for c in conds {
            let Expr::Binary {
                op, left, right, ..
            } = c
            else {
                continue;
            };
            let (l, r): (&'p Expr, &'p Expr) = (left, right);
            let pairs = match op {
                BinOp::Lt => vec![(r, l, 0)],
                BinOp::Le => vec![(r, l, 1)],
                BinOp::Gt => vec![(l, r, 0)],
                BinOp::Ge => vec![(l, r, 1)],
                BinOp::Ne => vec![(l, r, 0), (r, l, 0)],
                _ => Vec::new(),
            };
            for (hi, lo, k) in pairs {
                if out.len() >= 4 {
                    break;
                }
                let Some(start) = self.measure_of(hi, lo, k, st) else {
                    continue;
                };
                let bounded = Form::le(&Lin::konst(0), &start).is_some_and(|f| self.holds(st, &f));
                if bounded {
                    out.push(Guess { hi, lo, k, start });
                }
            }
        }
        out
    }

    /// `hi - lo + k` at `st`, read without a goal; `None` when a side is not a whole number.
    fn measure_of(&mut self, hi: &'p Expr, lo: &'p Expr, k: i128, st: &mut State) -> Option<Lin> {
        self.quiet += 1;
        let a = self.amount(hi, st);
        let b = self.amount(lo, st);
        self.quiet -= 1;
        // Nothing here is a line of the program: no goal about its numbers is owed.
        self.line_range = Form::True;
        let ((a, _), (b, _)) = (a?, b?);
        a.sub(&b)?.add_const(k)
    }

    /// "None of the elements a `for var in list` loop has passed met `cond`", at `st`: a
    /// rule over the positions from 0 up to the number passed. `None` where the loop is not
    /// such a loop or no more rules can be made.
    fn none_so_far(&mut self, kind: &LoopKind<'p>, cond: &'p Expr, st: &mut State) -> Option<Form> {
        let LoopKind::Each {
            var,
            list: Some((id, _, elem)),
        } = kind
        else {
            return None;
        };
        let Some(SVal::Int(passed)) = st.vars.get(&each_position(var)).cloned() else {
            return None;
        };
        self.quiet += 1;
        let made = self.rule_over(
            cond,
            true,
            var,
            Lin::konst(0),
            passed,
            Some((*id, *elem)),
            0,
            st,
        );
        self.quiet -= 1;
        match made {
            Some(SVal::Bool(f)) => Some(f),
            _ => None,
        }
    }

    fn instantiate(&self, c: &Cand, st: &State) -> Option<Form> {
        let mut sum = Lin::konst(c.k);
        for (coef, term) in &c.terms {
            let lin = match term {
                Term::Fixed(l) => l.clone(),
                Term::Name(n) => match st.vars.get(n) {
                    Some(SVal::Int(l)) => l.clone(),
                    _ => return None,
                },
                Term::Len(n) => match st.vars.get(n) {
                    Some(SVal::List { len, .. }) => len.clone(),
                    _ => return None,
                },
            };
            sum = sum.add_scaled(&lin, *coef)?;
        }
        Some(Form::Le(sum))
    }

    /// Facts about the whole numbers a loop changes that hold at the head of every pass,
    /// found by trying a fixed set of shapes: every candidate that holds when the loop is
    /// reached is assumed at the head, the body is followed once, and the candidates it does
    /// not keep are dropped, until none is dropped (the "Houdini" scheme of Flanagan and
    /// Leino). What is left is proved, not guessed: each one holds on entry and is kept by
    /// every pass that starts with all of them.
    fn infer(
        &mut self,
        kind: &LoopKind<'p>,
        body: &'p [Stmt],
        st: &State,
        changes: &[String],
        first: Option<&Lin>,
        invariants: &[Line<'p>],
    ) -> (Vec<Cand>, Vec<&'p Expr>) {
        // The conditions on which a `for x in xs` loop leaves early: that none of the
        // elements passed met one of them is a fact such a loop may keep.
        let mut conds: Vec<&'p Expr> = Vec::new();
        if let LoopKind::Each { var, list: Some(_) } = kind {
            let mut exits = Vec::new();
            early_exits(body, &mut exits);
            let fns = &self.fns;
            let is_user = |n: &str| fns.contains_key(n);
            for c in exits {
                let mut names = HashSet::new();
                let mut nested = false;
                visit(c, &mut |e| match e {
                    Expr::Var(n, _) => {
                        names.insert(n.clone());
                    }
                    Expr::ListComp { .. } => nested = true,
                    _ => {}
                });
                let settled = names
                    .iter()
                    .all(|n| n == var || (st.vars.contains_key(n) && !changes.contains(n)));
                if !nested
                    && settled
                    && names.contains(*var)
                    && plain_body(c, &is_user)
                    && conds.len() < 4
                {
                    conds.push(c);
                }
            }
        }
        let mut moving: Vec<(String, Lin)> = Vec::new();
        for n in changes {
            if let Some(SVal::Int(l)) = st.vars.get(n) {
                moving.push((n.clone(), l.clone()));
            }
        }
        let counter_name = match kind {
            LoopKind::Range { var, .. } => Some((*var).to_string()),
            LoopKind::Each { var, list: Some(_) } => Some(each_position(var)),
            _ => None,
        };
        if let (Some(n), Some(f)) = (&counter_name, first) {
            moving.retain(|(m, _)| m != n);
            moving.push((n.clone(), f.clone()));
        }
        // Lists the loop changes: their lengths when the loop is reached.
        let mut lists: Vec<(String, Lin)> = Vec::new();
        for n in changes {
            if let Some(SVal::List { len, .. }) = st.vars.get(n) {
                if lists.len() < 3 {
                    lists.push((n.clone(), len.clone()));
                }
            }
        }
        if (moving.is_empty() && lists.is_empty()) || moving.len() > 6 {
            if conds.is_empty() {
                return (Vec::new(), Vec::new());
            }
            moving.clear();
            lists.clear();
        }
        // Values the loop leaves alone.
        let mut fixed: Vec<Lin> = vec![Lin::konst(0), Lin::konst(1)];
        let add_fixed = |l: Lin, fixed: &mut Vec<Lin>| {
            if !fixed.contains(&l) && fixed.len() < 12 {
                fixed.push(l);
            }
        };
        match kind {
            LoopKind::Range { from, to, .. } => {
                add_fixed(from.clone(), &mut fixed);
                add_fixed(to.clone(), &mut fixed);
            }
            LoopKind::Each {
                list: Some((_, len, _)),
                ..
            } => add_fixed(len.clone(), &mut fixed),
            _ => {}
        }
        let mut names: Vec<&String> = st.vars.keys().collect();
        names.sort();
        for n in names {
            if changes.contains(n) || Some(n) == counter_name.as_ref() {
                continue;
            }
            match &st.vars[n] {
                SVal::Int(l) => add_fixed(l.clone(), &mut fixed),
                SVal::List { len, .. } => add_fixed(len.clone(), &mut fixed),
                _ => {}
            }
        }
        for (_, at_entry) in &moving {
            add_fixed(at_entry.clone(), &mut fixed);
        }
        let name = |n: &String| Term::Name(n.clone());
        let fix = |l: &Lin| Term::Fixed(l.clone());
        let mut cands: Vec<Cand> = Vec::new();
        for (n, _) in &moving {
            for f in &fixed {
                for sign in [1i128, -1] {
                    // n <= f  and  n >= f
                    cands.push(Cand {
                        terms: vec![(sign, name(n)), (-sign, fix(f))],
                        k: 0,
                    });
                }
            }
        }
        for (i, (a, a0)) in moving.iter().enumerate() {
            for (b, b0) in moving.iter().skip(i + 1) {
                for sign in [1i128, -1] {
                    // a <= b, a >= b
                    cands.push(Cand {
                        terms: vec![(sign, name(a)), (-sign, name(b))],
                        k: 0,
                    });
                    // a - a0 <= b - b0 and the reverse: the two move together.
                    cands.push(Cand {
                        terms: vec![
                            (sign, name(a)),
                            (-sign, fix(a0)),
                            (-sign, name(b)),
                            (sign, fix(b0)),
                        ],
                        k: 0,
                    });
                    // a - a0 <= -(b - b0) and the reverse: what one gains the other loses.
                    cands.push(Cand {
                        terms: vec![
                            (sign, name(a)),
                            (-sign, fix(a0)),
                            (sign, name(b)),
                            (-sign, fix(b0)),
                        ],
                        k: 0,
                    });
                }
            }
        }
        cands.truncate(240);
        for (n, len0) in &lists {
            for sign in [1i128, -1] {
                // The list is no longer, and no shorter, than when the loop was reached.
                cands.push(Cand {
                    terms: vec![(sign, Term::Len(n.clone())), (-sign, fix(len0))],
                    k: 0,
                });
                // It grows as a number moves: one element a pass, say.
                for (m, m0) in moving.iter().take(4) {
                    cands.push(Cand {
                        terms: vec![
                            (sign, Term::Len(n.clone())),
                            (-sign, fix(len0)),
                            (-sign, name(m)),
                            (sign, fix(m0)),
                        ],
                        k: 0,
                    });
                }
            }
        }
        self.quiet += 1;
        let reserve = self.unit_budget / 3;
        // Those that hold when the loop is reached.
        let mut at_entry = st.clone();
        self.bind_loop_var(kind, &mut at_entry, first);
        let mut kept: Vec<Cand> = Vec::new();
        for c in cands {
            if self.solver_left < reserve {
                break;
            }
            if let Some(f) = self.instantiate(&c, &at_entry) {
                if self.holds(&at_entry, &f) {
                    kept.push(c);
                }
            }
        }
        // Those that every pass keeps.
        let mut settled = false;
        for _round in 0..8 {
            if (kept.is_empty() && conds.is_empty())
                || self.solver_left < reserve
                || self.steps_left < 500
            {
                break;
            }
            let (mut head, counter) = self.loop_head(kind, st, changes, first);
            let guard = Self::in_pass(kind, counter.as_ref());
            for l in invariants {
                let c = self.invariant_at(kind, l, &mut head, guard.as_ref());
                head.pc.push(c);
            }
            for c in &kept {
                if let Some(f) = self.instantiate(c, &head) {
                    head.pc.push(f);
                }
            }
            for c in &conds {
                if let Some(f) = self.none_so_far(kind, c, &mut head) {
                    head.pc.push(f);
                }
            }
            match kind {
                LoopKind::While { cond } => {
                    let c = self.cond(cond, &mut head);
                    head.pc.push(c);
                }
                _ => {
                    if let Some(more) = guard {
                        head.pc.push(more);
                    }
                }
            }
            let o = self.block(body, head);
            let mut ends = o.normal;
            ends.extend(o.continues);
            let next = counter.as_ref().and_then(|c| c.add_const(1));
            let before = kept.len() + conds.len();
            for mut end in ends {
                self.bind_loop_var(kind, &mut end, next.as_ref());
                let mut still = Vec::with_capacity(kept.len());
                for c in kept {
                    let ok = match self.instantiate(&c, &end) {
                        Some(f) => self.holds(&end, &f),
                        None => false,
                    };
                    if ok {
                        still.push(c);
                    }
                }
                kept = still;
                let mut still = Vec::with_capacity(conds.len());
                for c in conds {
                    let ok = match self.none_so_far(kind, c, &mut end) {
                        Some(f) => self.holds(&end, &f),
                        None => false,
                    };
                    if ok {
                        still.push(c);
                    }
                }
                conds = still;
            }
            if kept.len() + conds.len() == before {
                settled = true;
                break;
            }
        }
        self.quiet -= 1;
        if settled {
            (kept, conds)
        } else {
            (Vec::new(), Vec::new())
        }
    }

    // ----- expressions -----

    /// A condition as a formula.
    fn cond(&mut self, e: &'p Expr, st: &mut State) -> Form {
        match self.eval(e, st) {
            SVal::Bool(f) => f,
            _ => {
                self.may_fail();
                self.fresh_bool(st)
            }
        }
    }

    /// Asks whether the numbers the line read last computes fit 64 bits where it is checked.
    /// Nothing is assumed from it.
    fn owe_range(&mut self, st: &State, decl_line: usize, line: usize) {
        let goal = std::mem::replace(&mut self.line_range, Form::True);
        if matches!(goal, Form::True) || self.quiet > 0 || self.following.len() > 1 {
            return;
        }
        let status = match self.query(&st.pc, &goal) {
            Sat::Unsat => GoalStatus::Proved,
            _ => GoalStatus::Unknown,
        };
        self.record(GoalKind::LineFits, status, "", decl_line, line, None);
    }

    /// The amount of a `decreases` line, with what reading it needs. Read like a condition:
    /// nothing is assumed, because a proved line may not be run.
    fn amount(&mut self, e: &'p Expr, st: &mut State) -> Option<(Lin, Form)> {
        let outer = self.side.replace(Vec::new());
        let range_from = self.side_range.len();
        let v = self.eval(e, st);
        let side = std::mem::replace(&mut self.side, outer).unwrap_or_default();
        self.line_range = Form::and(self.side_range.split_off(range_from));
        match v {
            SVal::Int(a) => Some((a, Form::and(side))),
            _ => None,
        }
    }

    /// The condition of a contract or loop line. What reading it needs (an index inside its
    /// list, a divisor that is not zero) is part of the condition. `result` is the value an
    /// `ensures` line calls `result`.
    fn contract_cond(&mut self, e: &'p Expr, st: &mut State, result: Option<&SVal>) -> Form {
        let saved = (st.vars.remove("result"), st.vars.remove("sonuç"));
        if let Some(r) = result {
            st.vars.insert("result".to_string(), r.clone());
            st.vars.insert("sonuç".to_string(), r.clone());
        }
        let outer = self.side.replace(Vec::new());
        let range_from = self.side_range.len();
        let c = self.cond(e, st);
        let side = std::mem::replace(&mut self.side, outer).unwrap_or_default();
        self.line_range = Form::and(self.side_range.split_off(range_from));
        st.vars.remove("result");
        st.vars.remove("sonuç");
        if let Some(v) = saved.0 {
            st.vars.insert("result".to_string(), v);
        }
        if let Some(v) = saved.1 {
            st.vars.insert("sonuç".to_string(), v);
        }
        let mut parts = side;
        parts.push(c);
        Form::and(parts)
    }

    /// Runs `inner` with `guard` assumed; what it adds to the path is kept only under the
    /// guard.
    fn guarded<T>(
        &mut self,
        st: &mut State,
        guard: Form,
        inner: impl FnOnce(&mut Self, &mut State) -> T,
    ) -> T {
        let n = st.pc.len();
        st.pc.push(guard.clone());
        let side_from = self.side.as_ref().map(Vec::len);
        let range_from = self.side_range.len();
        let catch_from = self.catches.last().map(|c| c.fails.len());
        self.guard_depth += 1;
        let result = inner(self, st);
        self.guard_depth -= 1;
        let extras = st.pc.split_off(n + 1);
        st.pc.pop();
        if !extras.is_empty() {
            st.pc.push(Form::or(vec![guard.not(), Form::and(extras)]));
        }
        if self.guard_depth == 0 {
            for (f, tag) in std::mem::take(&mut self.free) {
                st.pc.push_kind(f, tag);
            }
        }
        // A side condition met under the guard is owed only where the guard holds, and a
        // failure met under it happens only there.
        if let (Some(from), Some(side)) = (side_from, &mut self.side) {
            for s in side.iter_mut().skip(from) {
                *s = Form::or(vec![guard.not(), s.clone()]);
            }
        }
        for s in self.side_range.iter_mut().skip(range_from) {
            *s = Form::or(vec![guard.not(), s.clone()]);
        }
        if let (Some(from), Some(c)) = (catch_from, self.catches.last_mut()) {
            for f in c.fails.iter_mut().skip(from) {
                *f = Form::and(vec![guard.clone(), f.clone()]);
            }
        }
        result
    }

    fn eval(&mut self, e: &'p Expr, st: &mut State) -> SVal {
        match e {
            Expr::IntLit(n, _) => SVal::Int(Lin::konst(i128::from(*n))),
            Expr::BoolLit(b, _) => SVal::Bool(if *b { Form::True } else { Form::False }),
            Expr::StrLit(text, _) => {
                let n = text.chars().count() as i128;
                self.fresh_text(st, Some(Lin::konst(n)))
            }
            Expr::FloatLit(..) | Expr::UnitLit(_) | Expr::QtyLit { .. } => self.fresh_opaque(),
            Expr::StrInterp(parts, _) => {
                for p in parts {
                    if let crate::ast::InterpPart::Expr(inner) = p {
                        let _ = self.eval(inner, st);
                    }
                }
                self.fresh_text(st, None)
            }
            Expr::Var(name, _) => match st.vars.get(name) {
                Some(v) => v.clone(),
                // A name of the script: it may hold anything, and something else next time.
                None => self.fresh_opaque(),
            },
            Expr::Unary { op, expr, line } => {
                let v = self.eval(expr, st);
                match (op, v) {
                    (UnaryOp::Neg, SVal::Int(l)) => {
                        let zero = SVal::Int(Lin::konst(0));
                        self.binary(BinOp::Sub, zero, SVal::Int(l), st, *line)
                    }
                    (UnaryOp::Not, SVal::Bool(f)) => SVal::Bool(f.not()),
                    (UnaryOp::Not, _) => {
                        self.may_fail();
                        SVal::Bool(self.fresh_bool(st))
                    }
                    (UnaryOp::Neg, _) => {
                        self.may_fail();
                        self.fresh_opaque()
                    }
                }
            }
            Expr::Binary {
                op: op @ (BinOp::And | BinOp::Or),
                left,
                right,
                ..
            } => {
                let l = self.cond(left, st);
                let guard = if *op == BinOp::And {
                    l.clone()
                } else {
                    l.not()
                };
                let r = self.guarded(st, guard, |me, st| me.cond(right, st));
                SVal::Bool(if *op == BinOp::And {
                    Form::and(vec![l, r])
                } else {
                    Form::or(vec![l, r])
                })
            }
            Expr::Binary {
                op,
                left,
                right,
                line,
            } => {
                if *op == BinOp::Eq && self.side.is_some() && !self.fns.contains_key("sorted") {
                    if let Some(claim) =
                        sorted_claim(left, right).and_then(|name| self.sorted(name, st))
                    {
                        return claim;
                    }
                    if let Some((a, b)) = same_claim(left, right) {
                        let (a, b) = (self.eval(a, st), self.eval(b, st));
                        if let Some(claim) = self.same_elements(&a, &b, st) {
                            return claim;
                        }
                        let _ = (a, b);
                    }
                }
                let l = self.eval(left, st);
                let r = self.eval(right, st);
                self.binary(*op, l, r, st, *line)
            }
            Expr::Cond {
                cond,
                then_expr,
                else_expr,
                ..
            } => {
                let c = self.cond(cond, st);
                let a = self.guarded(st, c.clone(), |me, st| me.eval(then_expr, st));
                let b = self.guarded(st, c.not(), |me, st| me.eval(else_expr, st));
                self.choose(st, &c, a, b)
            }
            Expr::Call { name, args, line } => self.call(name, args, *line, st),
            Expr::MethodCall {
                target,
                method,
                args,
                line,
            } => self.method(target, method, args, *line, st),
            Expr::Index {
                target,
                index,
                line,
            } => {
                if let Expr::Range { start, end, .. } = &**index {
                    let t = self.eval(target, st);
                    let a = self.eval(start, st);
                    let b = self.eval(end, st);
                    if let (Some(c), SVal::Int(_), SVal::Int(_)) = (self.text_of(&t), &a, &b) {
                        // A slice of a text keeps to the text (its ends are clamped): it
                        // cannot fail and is no longer than the text.
                        return self.shorter_text(st, c);
                    }
                    self.may_fail();
                    return self.fresh_list(st, Elem::Any);
                }
                let t = self.eval(target, st);
                let i = self.eval(index, st);
                match (t, i) {
                    (SVal::List { id, len, elem }, SVal::Int(i)) => {
                        let at = self.list_index(st, &len, &i, *line);
                        self.select(st, id, elem, &at)
                    }
                    (SVal::Opaque(c), SVal::Int(i)) if self.texts.contains(&c) => {
                        // One character of a text: a text of length 1.
                        let n = self.text_len(st, c);
                        let _ = self.list_index(st, &n, &i, *line);
                        self.fresh_text(st, Some(Lin::konst(1)))
                    }
                    _ => {
                        self.may_fail();
                        self.fresh_opaque()
                    }
                }
            }
            Expr::ListLit(items, _) => {
                let vals: Vec<SVal> = items.iter().map(|i| self.eval(i, st)).collect();
                let elem = if !vals.is_empty() && vals.iter().all(|v| matches!(v, SVal::Int(_))) {
                    Elem::Int
                } else {
                    Elem::Any
                };
                let id = self.next_list;
                self.next_list += 1;
                if vals.len() <= 16 {
                    for (k, v) in vals.iter().enumerate() {
                        let slot = self.app(st, Sym::Sel(id), vec![Lin::konst(k as i128)]);
                        self.tie(st, slot, v, elem);
                    }
                }
                SVal::List {
                    id,
                    len: Lin::konst(vals.len() as i128),
                    elem,
                }
            }
            Expr::ListComp {
                item,
                vars,
                iter,
                cond: None,
                line,
            } if self.side.is_none()
                && matches!(&**iter, Expr::Range { .. })
                && vars.len() == 1
                && plain_int(item, &vars[0], st) =>
            {
                // `[item for i in a..b]` with plain arithmetic as the item: a list of whole
                // numbers, as long as the range. Nothing in it can fail; a number that
                // leaves 64 bits stops the program.
                let Expr::Range { start, end, .. } = &**iter else {
                    return self.fresh_opaque();
                };
                let (from, to) = (self.eval(start, st), self.eval(end, st));
                let out = self.fresh_list(st, Elem::Int);
                match (&from, &to, &out) {
                    (SVal::Int(a), SVal::Int(b), SVal::List { len, .. }) => {
                        let zero = Lin::konst(0);
                        if let Some(span) = b.sub(a) {
                            let parts = (
                                Form::le(&span, &zero),
                                Form::eq(len, &zero),
                                Form::le(&zero, &span),
                                Form::eq(len, &span),
                            );
                            if let (Some(none), Some(empty), Some(some), Some(full)) = parts {
                                st.pc.push(Form::or(vec![
                                    Form::and(vec![none, empty]),
                                    Form::and(vec![some, full]),
                                ]));
                            }
                        }
                    }
                    _ => self.may_fail(),
                }
                if self.overflow_goals
                    && self.quiet == 0
                    && !matches!(&**item, Expr::IntLit(..) | Expr::Var(..))
                {
                    self.record(GoalKind::Overflow, GoalStatus::Unknown, "", 0, *line, None);
                }
                out
            }
            Expr::ListComp { iter, .. } => {
                // The item and the filter are not followed: whatever they call may fail or
                // change what it is given.
                let len = match &**iter {
                    Expr::Range { .. } => None,
                    other => match self.eval(other, st) {
                        SVal::List { len, .. } => Some(len),
                        _ => None,
                    },
                };
                self.forget_mentions(e, st);
                self.may_fail();
                let out = self.fresh_list(st, Elem::Any);
                if let (Some(len), SVal::List { len: n, .. }) = (len, &out) {
                    if let Some(f) = Form::le(n, &len) {
                        st.pc.push(f);
                    }
                }
                out
            }
            Expr::Print { args, .. } => {
                for a in args {
                    let _ = self.eval(a, st);
                }
                self.fresh_opaque()
            }
            Expr::Secret { expr, .. } => {
                let _ = self.eval(expr, st);
                self.fresh_opaque()
            }
            Expr::MapLit(entries, _) => {
                for (k, v) in entries {
                    let _ = self.eval(k, st);
                    let _ = self.eval(v, st);
                }
                self.fresh_opaque()
            }
            Expr::Range { start, end, .. } => {
                let _ = self.eval(start, st);
                let _ = self.eval(end, st);
                self.fresh_opaque()
            }
            Expr::FieldAccess { target, .. } => {
                let _ = self.eval(target, st);
                self.may_fail();
                self.fresh_opaque()
            }
            Expr::ModelInit { fields, .. } => {
                for (_, v) in fields {
                    let _ = self.eval(v, st);
                }
                self.fresh_opaque()
            }
        }
    }

    /// Every list, map or record named in `e` may have been changed by what `e` calls.
    fn forget_mentions(&mut self, e: &Expr, st: &mut State) {
        let mut calls = false;
        let mut names = Vec::new();
        visit(e, &mut |e| match e {
            Expr::Call { name, .. } => {
                if !PURE_CALLS.contains(&name.as_str()) && !KNOWN_CALLS.contains(&name.as_str()) {
                    calls = true;
                }
            }
            Expr::MethodCall { method, .. } => {
                if !PURE_METHODS.contains(&method.as_str()) {
                    calls = true;
                }
            }
            Expr::Var(n, _) => names.push(n.clone()),
            _ => {}
        });
        if calls {
            for n in names {
                if matches!(st.vars.get(&n), Some(SVal::List { .. } | SVal::Opaque(_))) {
                    self.changed(st, &n);
                }
            }
        }
    }

    /// `a` where `c` holds, `b` where it does not.
    fn choose(&mut self, st: &mut State, c: &Form, a: SVal, b: SVal) -> SVal {
        let either = |st: &mut State, fa: Option<Form>, fb: Option<Form>| {
            if let (Some(fa), Some(fb)) = (fa, fb) {
                st.pc.push(Form::or(vec![
                    Form::and(vec![c.clone(), fa]),
                    Form::and(vec![c.not(), fb]),
                ]));
                true
            } else {
                false
            }
        };
        match (a, b) {
            (SVal::Int(a), SVal::Int(b)) => {
                if a == b {
                    return SVal::Int(a);
                }
                let m = Lin::var(self.fresh());
                if either(st, Form::eq(&m, &a), Form::eq(&m, &b)) {
                    SVal::Int(m)
                } else {
                    SVal::Int(self.fresh_int(st))
                }
            }
            (SVal::Bool(a), SVal::Bool(b)) => SVal::Bool(Form::or(vec![
                Form::and(vec![c.clone(), a]),
                Form::and(vec![c.not(), b]),
            ])),
            (SVal::Opaque(a), SVal::Opaque(b)) => {
                let m = self.fresh();
                either(
                    st,
                    Form::eq(&Lin::var(m), &Lin::var(a)),
                    Form::eq(&Lin::var(m), &Lin::var(b)),
                );
                SVal::Opaque(m)
            }
            (
                SVal::List {
                    id: i1,
                    len: l1,
                    elem: e1,
                },
                SVal::List {
                    id: i2,
                    len: l2,
                    elem: e2,
                },
            ) => {
                if i1 == i2 && l1 == l2 {
                    return SVal::List {
                        id: i1,
                        len: l1,
                        elem: e1,
                    };
                }
                let elem = if e1 == e2 { e1 } else { Elem::Any };
                let out = self.fresh_list(st, elem);
                if let SVal::List { len: m, .. } = &out {
                    either(st, Form::eq(m, &l1), Form::eq(m, &l2));
                }
                out
            }
            _ => self.fresh_opaque(),
        }
    }

    /// The number that stands for a value in [`Sym::Same`].
    fn code(v: &SVal) -> Option<Lin> {
        match v {
            SVal::Int(l) => Some(l.clone()),
            SVal::Opaque(c) => Some(Lin::var(*c)),
            _ => None,
        }
    }

    fn binary(&mut self, op: BinOp, l: SVal, r: SVal, st: &mut State, line: usize) -> SVal {
        match (op, &l, &r) {
            (BinOp::Add | BinOp::Sub, SVal::Int(a), SVal::Int(b)) => {
                let sum = if op == BinOp::Add { a.add(b) } else { a.sub(b) };
                match sum {
                    Some(s) => self.in_range(st, s, line),
                    None => SVal::Int(self.fresh_int(st)),
                }
            }
            (BinOp::Mul, SVal::Int(a), SVal::Int(b)) => {
                let product = match (a.as_const(), b.as_const()) {
                    (Some(c), _) => b.scale(c),
                    (_, Some(c)) => a.scale(c),
                    _ => self.product(st, a, b),
                };
                match product {
                    Some(p) => self.in_range(st, p, line),
                    None => SVal::Int(self.fresh_int(st)),
                }
            }
            (BinOp::Div | BinOp::Rem, SVal::Int(a), SVal::Int(b)) => {
                self.divide(op == BinOp::Rem, a, b, st, line)
            }
            (BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge, SVal::Int(a), SVal::Int(b)) => {
                let f = match op {
                    BinOp::Lt => Form::lt(a, b),
                    BinOp::Le => Form::le(a, b),
                    BinOp::Gt => Form::lt(b, a),
                    _ => Form::le(b, a),
                };
                SVal::Bool(f.unwrap_or_else(|| self.fresh_bool(st)))
            }
            (BinOp::Eq | BinOp::Ne, SVal::Int(a), SVal::Int(b)) => {
                let f = Form::eq(a, b).unwrap_or_else(|| self.fresh_bool(st));
                SVal::Bool(if op == BinOp::Eq { f } else { f.not() })
            }
            (BinOp::Eq | BinOp::Ne, SVal::Bool(a), SVal::Bool(b)) => {
                let same = Form::or(vec![
                    Form::and(vec![a.clone(), b.clone()]),
                    Form::and(vec![a.not(), b.not()]),
                ]);
                SVal::Bool(if op == BinOp::Eq { same } else { same.not() })
            }
            (BinOp::Eq | BinOp::Ne, _, _) => {
                // Values that are only names: the same two names compare the same way every
                // time, and nothing more is known (a float may differ from itself).
                let f = match (Self::code(&l), Self::code(&r)) {
                    (Some(a), Some(b)) => {
                        let v = self.app(st, Sym::Same, vec![a, b]);
                        Self::zero_or_one(st, v);
                        Self::is_one(v)
                    }
                    _ => self.fresh_bool(st),
                };
                SVal::Bool(if op == BinOp::Eq { f } else { f.not() })
            }
            (BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge, _, _) => {
                self.may_fail();
                SVal::Bool(self.fresh_bool(st))
            }
            (BinOp::And | BinOp::Or, _, _) => SVal::Bool(self.fresh_bool(st)),
            (BinOp::Add, SVal::Opaque(a), SVal::Opaque(b))
                if self.texts.contains(a) && self.texts.contains(b) =>
            {
                let (a, b) = (*a, *b);
                let (la, lb) = (self.text_len(st, a), self.text_len(st, b));
                let sum = la.add(&lb);
                self.fresh_text(st, sum)
            }
            (
                BinOp::Add,
                SVal::List {
                    len: a, elem: e1, ..
                },
                SVal::List {
                    len: b, elem: e2, ..
                },
            ) => {
                let elem = if e1 == e2 { *e1 } else { Elem::Any };
                let sum = a.add(b);
                let out = self.fresh_list(st, elem);
                if let (SVal::List { len, .. }, Some(sum)) = (&out, sum) {
                    if let Some(f) = Form::eq(len, &sum) {
                        st.pc.push(f);
                    }
                }
                out
            }
            _ => {
                self.may_fail();
                self.fresh_opaque()
            }
        }
    }

    /// `a * b` multiplied out: every product of two unknowns becomes one unknown of its own
    /// (the same one for the same two), so `i * (i + 1)` and `(i + 1) * (i + 2)` are told
    /// apart by sums the solver knows, and a square is known not to be negative.
    fn product(&mut self, st: &mut State, a: &Lin, b: &Lin) -> Option<Lin> {
        if a.terms.len() * b.terms.len() > 16 {
            let (x, y) = if a <= b { (a, b) } else { (b, a) };
            let v = self.app(st, Sym::Mul, vec![x.clone(), y.clone()]);
            return Some(Lin::var(v));
        }
        // (sum(ai*xi) + ka) * (sum(bj*yj) + kb)
        let mut out = Lin::konst(a.k.checked_mul(b.k)?);
        out = out.add_scaled(
            &Lin {
                terms: a.terms.clone(),
                k: 0,
            },
            b.k,
        )?;
        out = out.add_scaled(
            &Lin {
                terms: b.terms.clone(),
                k: 0,
            },
            a.k,
        )?;
        for &(x, ca) in &a.terms {
            for &(y, cb) in &b.terms {
                let (lo, hi) = if x <= y { (x, y) } else { (y, x) };
                let known = st
                    .apps
                    .iter()
                    .any(|(s, args, _)| *s == Sym::Mul && args[..] == [Lin::var(lo), Lin::var(hi)]);
                let m = self.app(st, Sym::Mul, vec![Lin::var(lo), Lin::var(hi)]);
                if !known {
                    self.product_facts(st, lo, hi, m);
                }
                out = out.add_scaled(&Lin::var(m), ca.checked_mul(cb)?)?;
            }
        }
        Some(out)
    }

    /// What is known of `m = x * y` whatever the two are: its sign follows theirs, and it is
    /// no closer to zero than either unless one of them is zero.
    fn product_facts(&mut self, st: &mut State, x: Var, y: Var, m: Var) {
        let (x, y, m, zero) = (Lin::var(x), Lin::var(y), Lin::var(m), Lin::konst(0));
        let mut push = |when: Vec<Option<Form>>, then: Vec<Option<Form>>| {
            let mut parts = Vec::new();
            for w in when {
                match w {
                    Some(w) => parts.push(w.not()),
                    None => return,
                }
            }
            let mut all = Vec::new();
            for t in then {
                match t {
                    Some(t) => all.push(t),
                    None => return,
                }
            }
            parts.push(Form::and(all));
            st.pc.push(Form::or(parts));
        };
        if x == y {
            // A square: not negative, and at least as far from zero as its root.
            let neg = x.neg();
            push(
                vec![],
                vec![
                    Form::le(&zero, &m),
                    Form::le(&x, &m),
                    neg.as_ref().and_then(|n| Form::le(n, &m)),
                ],
            );
            return;
        }
        let one = Lin::konst(1);
        push(
            vec![Form::le(&zero, &x), Form::le(&zero, &y)],
            vec![Form::le(&zero, &m)],
        );
        push(
            vec![Form::le(&x, &zero), Form::le(&y, &zero)],
            vec![Form::le(&zero, &m)],
        );
        push(
            vec![Form::le(&zero, &x), Form::le(&y, &zero)],
            vec![Form::le(&m, &zero)],
        );
        push(
            vec![Form::le(&x, &zero), Form::le(&zero, &y)],
            vec![Form::le(&m, &zero)],
        );
        push(
            vec![Form::le(&one, &x), Form::le(&one, &y)],
            vec![Form::le(&x, &m), Form::le(&y, &m)],
        );
    }

    /// A whole number that has just been computed: it fits 64 bits, or the program stopped.
    fn in_range(&mut self, st: &mut State, value: Lin, line: usize) -> SVal {
        if let Some(k) = value.as_const() {
            if (I64_MIN..=I64_MAX).contains(&k) {
                return SVal::Int(value);
            }
        }
        if let (Some(lo), Some(hi)) = (
            Form::le(&Lin::konst(I64_MIN), &value),
            Form::le(&value, &Lin::konst(I64_MAX)),
        ) {
            let fits = Form::and(vec![lo, hi]);
            self.oblige(st, GoalKind::Overflow, fits, "", 0, line, None);
        }
        SVal::Int(value)
    }

    /// `a / b` or `a % b` on whole numbers: the quotient is cut toward zero and the
    /// remainder has the sign of `a`.
    fn divide(&mut self, rem: bool, a: &Lin, b: &Lin, st: &mut State, line: usize) -> SVal {
        let nonzero = match b.as_const() {
            Some(0) => Form::False,
            Some(_) => Form::True,
            None => Form::Ne(b.clone()),
        };
        self.oblige(st, GoalKind::DivZero, nonzero, "", 0, line, None);
        if let (Some(x), Some(y)) = (a.as_const(), b.as_const()) {
            if y != 0 && !(x == I64_MIN && y == -1) {
                let v = if rem { x % y } else { x / y };
                return SVal::Int(Lin::konst(v));
            }
        }
        if rem && b.as_const().is_none_or(|c| c == -1) {
            // The smallest number has no remainder by -1 either: the run stops there.
            let lowest = a.add_const(-I64_MIN).map(Form::Ne);
            let minus_one = b.add_const(1).map(Form::Ne);
            let fits = match (lowest, minus_one) {
                (Some(x), Some(y)) => Form::or(vec![x, y]),
                _ => Form::False,
            };
            self.oblige(st, GoalKind::Overflow, fits, "", 0, line, None);
        }
        let zero = Lin::konst(0);
        if let Some(c) = b.as_const().filter(|c| *c != 0 && c.abs() < (1 << 40)) {
            // a == c*q + r, with r between 0 and |c|-1 on the side of a's sign.
            let q = Lin::var(self.fresh());
            let r = Lin::var(self.fresh());
            let m = c.abs() - 1;
            let whole = q
                .scale(c)
                .and_then(|cq| cq.add(&r))
                .and_then(|s| Form::eq(a, &s));
            let pos = (
                Form::le(&zero, a),
                Form::le(&zero, &r),
                Form::le(&r, &Lin::konst(m)),
            );
            let neg = (
                Form::lt(a, &zero),
                Form::le(&r, &zero),
                Form::le(&Lin::konst(-m), &r),
            );
            if let (Some(w), (Some(p1), Some(p2), Some(p3)), (Some(n1), Some(n2), Some(n3))) =
                (whole, pos, neg)
            {
                st.pc.push(w);
                st.pc.push(Form::or(vec![
                    Form::and(vec![p1, p2, p3]),
                    Form::and(vec![n1, n2, n3]),
                ]));
            }
            if rem {
                return SVal::Int(r);
            }
            return if c == -1 {
                self.in_range(st, q, line)
            } else {
                SVal::Int(q)
            };
        }
        // The quotient and the remainder of the same two numbers are unknowns of their own,
        // tied by `a == q * b + r`.
        let q = Lin::var(self.app(st, Sym::Div, vec![a.clone(), b.clone()]));
        let r = Lin::var(self.app(st, Sym::Rem, vec![a.clone(), b.clone()]));
        let mut facts = Vec::new();
        let imply = |when: Option<Form>, then: Vec<Option<Form>>, facts: &mut Vec<Form>| {
            let Some(when) = when else { return };
            let mut all = Vec::new();
            for t in then {
                match t {
                    Some(t) => all.push(t),
                    None => return,
                }
            }
            facts.push(Form::or(vec![when.not(), Form::and(all)]));
        };
        // What holds whatever the divisor: neither is further from zero than `a`; the
        // remainder is on a's side of zero and closer to it than `b`; the quotient of two
        // numbers that are not negative is not negative.
        let neg_a = a.neg();
        for v in [&q, &r] {
            imply(
                Form::le(&zero, a),
                vec![
                    neg_a.as_ref().and_then(|na| Form::le(na, v)),
                    Form::le(v, a),
                ],
                &mut facts,
            );
            imply(
                Form::le(a, &zero),
                vec![
                    Form::le(a, v),
                    neg_a.as_ref().and_then(|na| Form::le(v, na)),
                ],
                &mut facts,
            );
        }
        let neg_b = b.neg();
        imply(Form::le(&zero, a), vec![Form::le(&zero, &r)], &mut facts);
        imply(Form::le(a, &zero), vec![Form::le(&r, &zero)], &mut facts);
        imply(
            Form::lt(&zero, b),
            vec![
                Form::lt(&r, b),
                neg_b.as_ref().and_then(|nb| Form::lt(nb, &r)),
            ],
            &mut facts,
        );
        imply(
            Form::lt(b, &zero),
            vec![
                neg_b.as_ref().and_then(|nb| Form::lt(&r, nb)),
                Form::lt(b, &r),
            ],
            &mut facts,
        );
        let both = match (Form::le(&zero, a), Form::lt(&zero, b)) {
            (Some(x), Some(y)) => Some(Form::and(vec![x, y])),
            _ => None,
        };
        imply(both, vec![Form::le(&zero, &q)], &mut facts);
        if let Some(whole) = self
            .product(st, &q, b)
            .and_then(|qb| qb.add(&r))
            .and_then(|sum| Form::eq(a, &sum))
        {
            facts.push(whole);
        }
        let v = if rem { r } else { q };
        st.pc.extend(facts);
        if rem {
            SVal::Int(v)
        } else {
            // The smallest number divided by -1 does not fit.
            self.in_range(st, v, line)
        }
    }

    fn call(&mut self, name: &'p str, args: &'p [Expr], line: usize, st: &mut State) -> SVal {
        let user = self.fns.contains_key(name);
        match (name, args) {
            (
                "all" | "any",
                [Expr::ListComp {
                    item,
                    vars,
                    iter,
                    cond: None,
                    ..
                }],
            ) if !user && self.side.is_some() && vars.len() == 1 => {
                let fns = &self.fns;
                let is_user = |n: &str| fns.contains_key(n);
                // "Some element meets the body" is "not every element fails it".
                let any = name == "any";
                if plain_body(item, &is_user) && plain_iter(iter, &is_user) {
                    match self.all_elements(item, any, &vars[0], iter, line, st) {
                        Some(SVal::Bool(every)) if any => return SVal::Bool(every.not()),
                        Some(v) => return v,
                        None => {}
                    }
                }
            }
            _ => {}
        }
        match (name, args) {
            ("old" | "eski", [inner]) if !user && !self.entry.is_empty() => {
                // The value on entry: read with the names as they were then.
                let entry = self.entry.last().cloned().unwrap_or_default();
                let now = std::mem::replace(&mut st.vars, entry);
                self.quiet += 1;
                let v = self.eval(inner, st);
                self.quiet -= 1;
                st.vars = now;
                return v;
            }
            // `xs.copy()` (the helper the reader writes it as): of a list, the same list.
            ("__py_copy", [x @ Expr::Var(n, _)])
                if matches!(st.vars.get(n), Some(SVal::List { .. })) =>
            {
                return self.eval(x, st);
            }
            ("len", [x]) if !user => {
                return match self.eval(x, st) {
                    SVal::List { len, .. } => SVal::Int(len),
                    SVal::Opaque(c) if self.texts.contains(&c) => SVal::Int(self.text_len(st, c)),
                    SVal::Opaque(c) => {
                        self.may_fail();
                        let v = Lin::var(self.app(st, Sym::Len, vec![Lin::var(c)]));
                        if let (Some(lo), Some(hi)) = (
                            Form::le(&Lin::konst(0), &v),
                            Form::le(&v, &Lin::konst(MAX_LEN)),
                        ) {
                            st.pc.push(lo);
                            st.pc.push(hi);
                        }
                        SVal::Int(v)
                    }
                    _ => {
                        self.may_fail();
                        self.fresh_opaque()
                    }
                };
            }
            ("abs", [x]) if !user => {
                return match self.eval(x, st) {
                    SVal::Int(a) => {
                        let zero = Lin::konst(0);
                        let nonneg = Form::le(&zero, &a).unwrap_or(Form::True);
                        let negated = self.guarded(st, nonneg.not(), |me, st| {
                            me.binary(BinOp::Sub, SVal::Int(zero), SVal::Int(a.clone()), st, line)
                        });
                        self.choose(st, &nonneg, SVal::Int(a), negated)
                    }
                    _ => {
                        self.may_fail();
                        self.fresh_opaque()
                    }
                };
            }
            ("min" | "max", _) if !user && args.len() >= 2 => {
                let vals: Vec<SVal> = args.iter().map(|a| self.eval(a, st)).collect();
                let mut lins = Vec::new();
                for v in &vals {
                    match v {
                        SVal::Int(l) => lins.push(l.clone()),
                        _ => {
                            self.may_fail();
                            return self.fresh_opaque();
                        }
                    }
                }
                let m = Lin::var(self.fresh());
                let mut one_of = Vec::new();
                for l in &lins {
                    let bound = if name == "min" {
                        Form::le(&m, l)
                    } else {
                        Form::le(l, &m)
                    };
                    if let (Some(b), Some(e)) = (bound, Form::eq(&m, l)) {
                        st.pc.push(b);
                        one_of.push(e);
                    }
                }
                st.pc.push(Form::or(one_of));
                return SVal::Int(m);
            }
            ("int", [x]) if !user => {
                return match self.eval(x, st) {
                    SVal::Int(l) => SVal::Int(l),
                    _ => {
                        self.may_fail();
                        SVal::Int(self.fresh_int(st))
                    }
                };
            }
            _ => {}
        }
        let vals: Vec<SVal> = args.iter().map(|a| self.eval(a, st)).collect();
        let Some(&callee) = self.fns.get(name) else {
            // `sorted` and `reversed` of a text, or of a list of numbers or characters,
            // cannot fail: `reversed(s)` is a text as long as `s`, `sorted(s)` the list of
            // its characters in order.
            if let ("sorted" | "reversed", [v]) = (name, vals.as_slice()) {
                if let Some(c) = self.text_of(v) {
                    let n = self.text_len(st, c);
                    if name == "reversed" {
                        return self.fresh_text(st, Some(n));
                    }
                    let out = self.fresh_list(st, Elem::Char);
                    if let SVal::List { len, .. } = &out {
                        if let Some(f) = Form::eq(len, &n) {
                            st.pc.push(f);
                        }
                    }
                    return out;
                }
            }
            let orderable = matches!(
                vals.as_slice(),
                [SVal::List {
                    elem: Elem::Int | Elem::Char,
                    ..
                }]
            );
            if !(orderable && matches!(name, "sorted" | "reversed")) {
                self.may_fail();
            }
            if PURE_CALLS.contains(&name) {
                return match name {
                    "sorted" | "reversed" => match vals.first() {
                        Some(SVal::List { len, elem, .. }) => {
                            let (len, elem) = (len.clone(), *elem);
                            let out = self.fresh_list(st, elem);
                            if let SVal::List { len: n, .. } = &out {
                                if let Some(f) = Form::eq(n, &len) {
                                    st.pc.push(f);
                                }
                            }
                            out
                        }
                        _ => self.fresh_opaque(),
                    },
                    "even" | "odd" | "contains" | "any" | "all" | "starts_with" | "ends_with"
                    | "has" => SVal::Bool(self.fresh_bool(st)),
                    _ => self.fresh_opaque(),
                };
            }
            // Something this file does not know: it may change what it is given.
            for a in args {
                if let Some(root) = root_name(a) {
                    if matches!(st.vars.get(root), Some(SVal::List { .. } | SVal::Opaque(_))) {
                        self.changed(st, root);
                    }
                }
            }
            return self.fresh_opaque();
        };
        let lines = self.lines_of(name);
        let has_lines = !lines.requires.is_empty() || !lines.ensures.is_empty();
        let lifted = name.starts_with("__else_");
        let active = self.following.iter().any(|f| f == name);
        if callee.params.len() != vals.len() {
            self.may_fail();
            return self.fresh_opaque();
        }
        if self.quiet == 0 {
            let fits = callee
                .params
                .iter()
                .zip(&vals)
                .all(|(p, v)| p.ty.as_ref().is_none_or(|t| self.kind_fits(t, v)));
            let status = if fits && self.side.is_none() {
                GoalStatus::Proved
            } else {
                GoalStatus::Unknown
            };
            self.record(GoalKind::ArgKinds, status, "", 0, line, Some(name));
        }
        if !has_lines && !active && self.following.len() < INLINE_DEPTH + usize::from(lifted) + 1 {
            return self.follow(callee, args, vals, st);
        }
        // Not followed: the caller owes the `requires` lines and gets the `ensures` lines.
        if self.quiet == 0 && (!has_lines || active) {
            self.unit.calls_unknown = true;
        }
        // The body of the called function is not read here: it may stop with an error of
        // its own unless its own analysis has ruled that out.
        if !self.error_free.contains(name) {
            self.may_fail();
            if self.quiet == 0 {
                self.unit.waits_on.insert(name.to_string());
            }
        }
        // Nor, unless its analysis showed it, that its numbers fit 64 bits.
        if !self.in_range.contains(name) && self.quiet == 0 {
            self.unit.calls_may_overflow = true;
            self.unit.waits_on.insert(name.to_string());
        }
        let mut frame: HashMap<String, SVal> = HashMap::new();
        for (p, v) in callee.params.iter().zip(&vals) {
            frame.insert(p.name.clone(), v.clone());
        }
        let caller = std::mem::replace(&mut st.vars, frame);
        let caller_shared = std::mem::take(&mut st.shared);
        for (cond, text, decl) in &lines.requires {
            let goal = self.contract_cond(cond, st, None);
            self.owe_range(st, *decl, line);
            self.oblige(st, GoalKind::Requires, goal, text, *decl, line, Some(name));
        }
        let entry = st.vars.clone();
        // What the callee may change is unknown after the call.
        let flags = self.mutates.get(name).cloned().unwrap_or_default();
        let mut changed_args = Vec::new();
        for (i, p) in callee.params.iter().enumerate() {
            if flags.get(i).copied().unwrap_or(true) {
                if let Some(old) = st.vars.get(&p.name).cloned() {
                    if matches!(old, SVal::List { .. } | SVal::Opaque(_)) {
                        let v = self.havoc_like(st, &old);
                        st.vars.insert(p.name.clone(), v.clone());
                        changed_args.push((i, v));
                    }
                }
            }
        }
        let result = self.result_of(callee, st);
        // An `ensures` line speaks of the parameters as they are at the `return`: a
        // function that assigns to one of them is not read here.
        let mut reassigned = HashSet::new();
        assigned(&callee.body, &mut reassigned);
        if !callee.params.iter().any(|p| reassigned.contains(&p.name)) {
            self.entry.push(entry);
            self.quiet += 1;
            for (cond, _, _) in &lines.ensures {
                let c = self.contract_cond(cond, st, Some(&result));
                st.pc.push(c);
            }
            self.quiet -= 1;
            self.entry.pop();
        }
        st.vars = caller;
        st.shared = caller_shared;
        for (i, v) in changed_args {
            if let Some(root) = root_name(&args[i]) {
                if matches!(args[i], Expr::Var(..)) {
                    st.vars.insert(root.to_string(), v);
                    self.shared_changed(st, root);
                } else {
                    self.changed(st, root);
                }
            }
        }
        result
    }

    /// The value a call of `callee` gives, as far as its declared or seen kind tells.
    fn result_of(&mut self, callee: &'p FnDecl, st: &mut State) -> SVal {
        let kind = match &callee.return_type {
            Some(t) => Some(t.clone()),
            None => self.seen_kind(callee),
        };
        match kind {
            Some(TypeAnn::Int64) => SVal::Int(self.fresh_int(st)),
            Some(TypeAnn::Bool) => SVal::Bool(self.fresh_bool(st)),
            Some(TypeAnn::List) => self.fresh_list(st, Elem::Any),
            Some(TypeAnn::Str) => self.fresh_text(st, None),
            Some(TypeAnn::ListOf(inner)) => {
                let elem = if *inner == TypeAnn::Int64 {
                    Elem::Int
                } else {
                    Elem::Any
                };
                self.fresh_list(st, elem)
            }
            _ => self.fresh_opaque(),
        }
    }

    /// The kind of value every `return` of `f` gives, found by following `f` once with
    /// nothing asked.
    fn seen_kind(&mut self, f: &'p FnDecl) -> Option<TypeAnn> {
        if let Some(k) = self.ret_kinds.get(&f.name) {
            return k.clone();
        }
        self.ret_kinds.insert(f.name.clone(), None);
        if self.following.len() > INLINE_DEPTH + 2 {
            return None;
        }
        let mut st = State::empty();
        for p in &f.params {
            let (v, _, _) = self.param(&mut st, p.ty.as_ref());
            st.vars.insert(p.name.clone(), v);
        }
        self.quiet += 1;
        self.following.push(f.name.clone());
        let (_, body) = split_lines(&f.body);
        let saved_catches = std::mem::take(&mut self.catches);
        let saved_side = self.side.take();
        self.entry.push(st.vars.clone());
        let out = self.block(body, st);
        self.entry.pop();
        self.side = saved_side;
        self.catches = saved_catches;
        self.following.pop();
        self.quiet -= 1;
        let mut kind: Option<TypeAnn> = None;
        let mut agree = !out.returns.is_empty() && out.normal.is_empty();
        for (_, v, _) in &out.returns {
            let k = match v {
                SVal::Int(_) => TypeAnn::Int64,
                SVal::Bool(_) => TypeAnn::Bool,
                SVal::List {
                    elem: Elem::Int, ..
                } => TypeAnn::ListOf(Box::new(TypeAnn::Int64)),
                SVal::List { .. } => TypeAnn::List,
                SVal::Opaque(c) if self.texts.contains(c) => TypeAnn::Str,
                SVal::Opaque(_) => {
                    agree = false;
                    break;
                }
            };
            match &kind {
                None => kind = Some(k),
                Some(seen) if *seen == k => {}
                Some(_) => agree = false,
            }
        }
        let kind = if agree { kind } else { None };
        self.ret_kinds.insert(f.name.clone(), kind.clone());
        kind
    }

    /// Follows a function without contract lines: its body is read with the arguments, and
    /// its `return`s are merged into one value.
    fn follow(
        &mut self,
        callee: &'p FnDecl,
        args: &'p [Expr],
        vals: Vec<SVal>,
        st: &mut State,
    ) -> SVal {
        const RESULT: &str = "\u{0}result";
        let mut frame: HashMap<String, SVal> = HashMap::new();
        let mut shared = Vec::new();
        for (p, v) in callee.params.iter().zip(&vals) {
            if matches!(v, SVal::List { .. } | SVal::Opaque(_)) {
                shared.push(p.name.clone());
            }
            frame.insert(p.name.clone(), v.clone());
        }
        let caller = std::mem::replace(&mut st.vars, frame);
        let caller_shared = std::mem::replace(&mut st.shared, shared);
        let base = st.pc.len();
        // An enclosing guard or quantified rule still owns indices into
        // this prefix, even if the callee never reaches a return.
        let mut caller_pc = st.pc.clone();
        let inner = std::mem::replace(st, State::empty());
        self.following.push(callee.name.clone());
        self.entry.push(inner.vars.clone());
        let (_, body) = split_lines(&callee.body);
        let out = self.block(body, inner);
        self.entry.pop();
        self.following.pop();
        let mut ends: Vec<State> = Vec::new();
        for (mut s, v, _) in out.returns {
            s.vars.clear();
            s.vars.insert(RESULT.to_string(), v);
            ends.push(s);
        }
        for mut s in out.normal {
            let unit = self.fresh_opaque();
            s.vars.clear();
            s.vars.insert(RESULT.to_string(), unit);
            ends.push(s);
        }
        let Some(mut merged) = self.merge(base, ends) else {
            // Only the path through the call is unreachable.
            caller_pc.push(Form::False);
            *st = State {
                vars: caller,
                pc: caller_pc,
                apps: Vec::new(),
                shared: caller_shared,
                rules: Vec::new(),
                insts: Vec::new(),
            };
            return self.fresh_opaque();
        };
        let result = match merged.vars.remove(RESULT) {
            Some(v) => v,
            None => self.fresh_opaque(),
        };
        merged.vars = caller;
        merged.shared = caller_shared;
        *st = merged;
        // What the callee may have changed in place.
        let flags = self
            .mutates
            .get(callee.name.as_str())
            .cloned()
            .unwrap_or_default();
        for (i, a) in args.iter().enumerate() {
            if flags.get(i).copied().unwrap_or(true) {
                if let Some(root) = root_name(a) {
                    if matches!(st.vars.get(root), Some(SVal::List { .. } | SVal::Opaque(_))) {
                        self.changed(st, root);
                    }
                }
            }
        }
        result
    }

    /// Gives the name `name` a new list (of a known length, or unknown).
    fn set_list(&mut self, st: &mut State, name: &str, len: Option<Lin>, elem: Elem) {
        let v = match len {
            Some(len) => {
                let id = self.next_list;
                self.next_list += 1;
                SVal::List { id, len, elem }
            }
            None => self.fresh_list(st, elem),
        };
        st.vars.insert(name.to_string(), v);
        self.shared_changed(st, name);
    }

    /// Whether `v` is a value of the kind `declared` names: as [`kind_matches`], and a text
    /// only where it is known to be one.
    fn kind_fits(&self, declared: &TypeAnn, v: &SVal) -> bool {
        match declared {
            TypeAnn::Str => self.text_of(v).is_some(),
            _ => kind_matches(declared, v),
        }
    }

    /// A method of a text that is known not to fail, with what is known of its result;
    /// `None` for any other.
    fn text_method(
        &mut self,
        st: &mut State,
        c: Var,
        method: &str,
        exprs: &[Expr],
        args: &[SVal],
    ) -> Option<SVal> {
        let all_texts = args.iter().all(|a| self.text_of(a).is_some());
        // A bound of a slice: a whole number, or left out.
        let bounds = exprs
            .iter()
            .zip(args)
            .all(|(e, v)| matches!(e, Expr::UnitLit(_)) || matches!(v, SVal::Int(_)));
        match (method, args.len()) {
            // `s[a..b]`: the ends are clamped to the text, so it cannot fail.
            ("slice", 2) if bounds => Some(self.shorter_text(st, c)),
            ("chars", 0) => {
                let n = self.text_len(st, c);
                let out = self.fresh_list(st, Elem::Char);
                if let SVal::List { len, .. } = &out {
                    if let Some(f) = Form::eq(len, &n) {
                        st.pc.push(f);
                    }
                }
                Some(out)
            }
            ("upper" | "lower", 0) => Some(self.fresh_text(st, None)),
            ("trim", 0) => Some(self.shorter_text(st, c)),
            ("contains" | "starts_with" | "ends_with", 1) if all_texts => {
                Some(SVal::Bool(self.fresh_bool(st)))
            }
            // The first place `t` starts in `s`, counted in characters, or -1.
            ("find", 1) if all_texts => {
                let t = self.text_of(&args[0])?;
                let n = self.text_len(st, c);
                let m = self.text_len(st, t);
                let r = Lin::var(self.fresh());
                if let (Some(none), Some(lo), Some(fits)) = (
                    Form::eq(&r, &Lin::konst(-1)),
                    Form::le(&Lin::konst(0), &r),
                    r.add(&m).and_then(|end| Form::le(&end, &n)),
                ) {
                    st.pc.push(Form::or(vec![none, Form::and(vec![lo, fits])]));
                }
                Some(SVal::Int(r))
            }
            // Places that do not overlap: at most one more than there are characters (the
            // empty text fits around every character).
            ("count", 1) if all_texts => {
                let n = self.text_len(st, c);
                let r = Lin::var(self.fresh());
                if let (Some(lo), Some(hi)) = (
                    Form::le(&Lin::konst(0), &r),
                    n.add_const(1).and_then(|top| Form::le(&r, &top)),
                ) {
                    st.pc.push(lo);
                    st.pc.push(hi);
                }
                Some(SVal::Int(r))
            }
            // Words and lines: texts, no more of them than `s` has characters.
            ("split" | "lines", 0) => {
                let n = self.text_len(st, c);
                let out = self.fresh_list(st, Elem::Piece(c));
                if let SVal::List { len, .. } = &out {
                    if let Some(f) = Form::le(len, &n) {
                        st.pc.push(f);
                    }
                }
                Some(out)
            }
            // `s.split(sep)`: texts, at most one more than `s` has characters (the pieces
            // between the places `sep` stands), and at least one when `sep` is not empty
            // (the empty separator splits at white space, as `split()` does).
            ("split", 1) if all_texts => {
                let t = self.text_of(&args[0])?;
                let n = self.text_len(st, c);
                let m = self.text_len(st, t);
                let out = self.fresh_list(st, Elem::Piece(c));
                if let SVal::List { len, .. } = &out {
                    if let (Some(hi), Some(none), Some(some)) = (
                        n.add_const(1).and_then(|top| Form::le(len, &top)),
                        Form::eq(&m, &Lin::konst(0)),
                        Form::le(&Lin::konst(1), len),
                    ) {
                        st.pc.push(hi);
                        st.pc.push(Form::or(vec![none, some]));
                    }
                }
                Some(out)
            }
            // `sep.join(xs)` of texts: a text. It may fail (the result has a size limit),
            // and with characters and a separator of known length its length is known.
            ("join", 1) => {
                let SVal::List { len, elem, .. } = &args[0] else {
                    return None;
                };
                if !matches!(elem, Elem::Char | Elem::Piece(_)) {
                    return None;
                }
                let (len, elem) = (len.clone(), *elem);
                self.may_fail();
                let k = self.text_consts.get(&c).copied();
                let out = self.fresh_text(st, None);
                if let (Elem::Char, Some(k), Some(o)) = (elem, k, self.text_of(&out)) {
                    let r = self.text_len(st, o);
                    // No elements: the empty text; else every element and k between each two.
                    let whole = len.scale(1 + k).and_then(|l| l.add_const(-k));
                    if let (Some(empty), Some(zero), Some(some), Some(sum)) = (
                        Form::eq(&len, &Lin::konst(0)),
                        Form::eq(&r, &Lin::konst(0)),
                        Form::le(&Lin::konst(1), &len),
                        whole.and_then(|w| Form::eq(&r, &w)),
                    ) {
                        st.pc.push(Form::or(vec![
                            Form::and(vec![empty, zero]),
                            Form::and(vec![some, sum]),
                        ]));
                    }
                }
                Some(out)
            }
            _ => None,
        }
    }

    fn method(
        &mut self,
        target: &'p Expr,
        method: &'p str,
        args: &'p [Expr],
        line: usize,
        st: &mut State,
    ) -> SVal {
        let vals: Vec<SVal> = args.iter().map(|a| self.eval(a, st)).collect();
        let Expr::Var(name, _) = target else {
            let t = self.eval(target, st);
            if let Some(c) = self.text_of(&t) {
                if let Some(v) = self.text_method(st, c, method, args, &vals) {
                    return v;
                }
            }
            if !PURE_METHODS.contains(&method) {
                if let Some(root) = root_name(target) {
                    self.changed(st, root);
                }
            }
            self.may_fail();
            return self.fresh_opaque();
        };
        let cur = st.vars.get(name).cloned();
        if let Some(c) = cur.as_ref().and_then(|v| self.text_of(v)) {
            if let Some(v) = self.text_method(st, c, method, args, &vals) {
                return v;
            }
        }
        let Some(SVal::List { id, len, elem }) = cur else {
            if !PURE_METHODS.contains(&method) {
                self.changed(st, name);
            }
            self.may_fail();
            return match method {
                "contains" | "has" | "starts_with" | "ends_with" => SVal::Bool(self.fresh_bool(st)),
                _ => self.fresh_opaque(),
            };
        };
        match method {
            // A copy holds the same elements: as a value it is the same list.
            "copy" if vals.is_empty() => SVal::List { id, len, elem },
            "push" | "append" => {
                let new_elem = match (vals.first(), elem) {
                    (Some(SVal::Int(_)), Elem::Int) => Elem::Int,
                    // The first element of an empty list decides what the list holds.
                    (Some(SVal::Int(_)), Elem::Any) if len.as_const() == Some(0) => Elem::Int,
                    _ => Elem::Any,
                };
                let Some(new_len) = len.add_const(1) else {
                    self.set_list(st, name, None, new_elem);
                    return self.fresh_opaque();
                };
                // What was read of the list still holds: the new list has the old one in front.
                let new_id = self.next_list;
                self.next_list += 1;
                let known: Vec<(Vec<Lin>, Var)> = st
                    .apps
                    .iter()
                    .filter(|(s, _, _)| *s == Sym::Sel(id))
                    .take(12)
                    .map(|(_, a, v)| (a.clone(), *v))
                    .collect();
                for (a, old) in known {
                    let new = self.app(st, Sym::Sel(new_id), a);
                    if let Some(f) = Form::eq(&Lin::var(new), &Lin::var(old)) {
                        st.pc.push(f);
                    }
                }
                self.parents.insert(new_id, (id, len.clone(), elem));
                self.steps.insert(new_id, Step::Push(id, len.clone()));
                let slot = self.app(st, Sym::Sel(new_id), vec![len.clone()]);
                if let Some(v) = vals.first() {
                    self.tie(st, slot, v, new_elem);
                }
                st.vars.insert(
                    name.clone(),
                    SVal::List {
                        id: new_id,
                        len: new_len,
                        elem: new_elem,
                    },
                );
                self.shared_changed(st, name);
                self.fresh_opaque()
            }
            "pop" if vals.is_empty() => {
                let goal = Form::lt(&Lin::konst(0), &len).unwrap_or(Form::True);
                self.oblige(st, GoalKind::Pop, goal, "", 0, line, None);
                let last = len.add_const(-1);
                let v = match &last {
                    Some(at) => self.select(st, id, elem, at),
                    None => self.fresh_opaque(),
                };
                self.set_list(st, name, last.clone(), elem);
                if let (Some(SVal::List { id: shorter, .. }), Some(at)) = (st.vars.get(name), last)
                {
                    self.parents.insert(*shorter, (id, at.clone(), elem));
                    self.steps.insert(*shorter, Step::Pop(id, at));
                }
                v
            }
            "pop" => {
                let v = match vals.first() {
                    Some(SVal::Int(i)) => {
                        let at = self.list_index(st, &len, i, line);
                        self.select(st, id, elem, &at)
                    }
                    _ => {
                        self.may_fail();
                        self.fresh_opaque()
                    }
                };
                self.set_list(st, name, len.add_const(-1), elem);
                v
            }
            "sort" | "reverse" => {
                self.set_list(st, name, Some(len), elem);
                if let Some(SVal::List { id: new, .. }) = st.vars.get(name) {
                    self.steps.insert(*new, Step::Same(id));
                }
                self.fresh_opaque()
            }
            "insert" => {
                self.may_fail();
                let new_elem = match (vals.get(1), elem) {
                    (Some(SVal::Int(_)), Elem::Int) => Elem::Int,
                    _ => Elem::Any,
                };
                self.set_list(st, name, len.add_const(1), new_elem);
                self.fresh_opaque()
            }
            "remove" => {
                self.may_fail();
                self.set_list(st, name, len.add_const(-1), elem);
                self.fresh_opaque()
            }
            m if PURE_METHODS.contains(&m) => {
                self.may_fail();
                match m {
                    "contains" | "has" => SVal::Bool(self.fresh_bool(st)),
                    "len" => SVal::Int(len),
                    _ => self.fresh_opaque(),
                }
            }
            _ => {
                self.may_fail();
                self.set_list(st, name, None, Elem::Any);
                self.fresh_opaque()
            }
        }
    }
}

/// Whether a value is known to be of the declared kind, for the kinds the analysis relies
/// on (a declared `Float`, `String`, `Map` or record is never relied on).
fn kind_matches(declared: &TypeAnn, v: &SVal) -> bool {
    match declared {
        TypeAnn::Int64 => matches!(v, SVal::Int(_)),
        TypeAnn::Bool => matches!(v, SVal::Bool(_)),
        TypeAnn::List => matches!(v, SVal::List { .. }),
        TypeAnn::ListOf(inner) if **inner == TypeAnn::Int64 => {
            matches!(
                v,
                SVal::List {
                    elem: Elem::Int,
                    ..
                }
            )
        }
        TypeAnn::ListOf(_) => matches!(v, SVal::List { .. }),
        _ => true,
    }
}

pub(crate) fn is_mark(name: &str) -> bool {
    name == REQUIRES_MARK
        || name == ENSURES_MARK
        || name == INVARIANT_MARK
        || name == DECREASES_MARK
}

/// The name at the bottom of `xs`, `xs[i]`, `p.items`, `p.items[0].tags`.
fn root_name(e: &Expr) -> Option<&str> {
    match e {
        Expr::Var(n, _) => Some(n),
        Expr::Index { target, .. } | Expr::FieldAccess { target, .. } => root_name(target),
        _ => None,
    }
}

/// Whether `e` reads the name `var`.
fn mentions(e: &Expr, var: &str) -> bool {
    let mut found = false;
    visit(e, &mut |e| {
        if matches!(e, Expr::Var(n, _) if n == var) {
            found = true;
        }
    });
    found
}

/// Calls `f` on `e` and on every expression inside it.
pub(crate) fn visit(e: &Expr, f: &mut dyn FnMut(&Expr)) {
    f(e);
    match e {
        Expr::Unary { expr, .. } | Expr::Secret { expr, .. } => visit(expr, f),
        Expr::Binary { left, right, .. } => {
            visit(left, f);
            visit(right, f);
        }
        Expr::Call { args, .. } | Expr::Print { args, .. } | Expr::ListLit(args, _) => {
            args.iter().for_each(|a| visit(a, f));
        }
        Expr::Cond {
            cond,
            then_expr,
            else_expr,
            ..
        } => {
            visit(cond, f);
            visit(then_expr, f);
            visit(else_expr, f);
        }
        Expr::ListComp {
            item, iter, cond, ..
        } => {
            visit(item, f);
            visit(iter, f);
            if let Some(c) = cond {
                visit(c, f);
            }
        }
        Expr::MapLit(entries, _) => entries.iter().for_each(|(k, v)| {
            visit(k, f);
            visit(v, f);
        }),
        Expr::Range { start, end, .. } => {
            visit(start, f);
            visit(end, f);
        }
        Expr::Index { target, index, .. } => {
            visit(target, f);
            visit(index, f);
        }
        Expr::FieldAccess { target, .. } => visit(target, f),
        Expr::MethodCall { target, args, .. } => {
            visit(target, f);
            args.iter().for_each(|a| visit(a, f));
        }
        Expr::ModelInit { fields, .. } => fields.iter().for_each(|(_, v)| visit(v, f)),
        Expr::StrInterp(parts, _) => parts.iter().for_each(|p| {
            if let crate::ast::InterpPart::Expr(inner) = p {
                visit(inner, f);
            }
        }),
        Expr::IntLit(..)
        | Expr::FloatLit(..)
        | Expr::BoolLit(..)
        | Expr::StrLit(..)
        | Expr::UnitLit(_)
        | Expr::QtyLit { .. }
        | Expr::Var(..) => {}
    }
}

/// Names the statements assign to.
/// An amount as it would be written, for the report: names, whole numbers, `len(name)`,
/// `name[index]` and `+ - * / %`. `None` for anything else.
fn show_amount(e: &Expr) -> Option<String> {
    fn go(e: &Expr, top: bool) -> Option<String> {
        Some(match e {
            Expr::IntLit(n, _) => n.to_string(),
            Expr::Var(n, _) => n.clone(),
            Expr::Call { name, args, .. } if name == "len" => match args.as_slice() {
                [a] => format!("len({})", go(a, true)?),
                _ => return None,
            },
            Expr::Index { target, index, .. } => {
                format!("{}[{}]", go(target, false)?, go(index, true)?)
            }
            Expr::Unary {
                op: UnaryOp::Neg,
                expr,
                ..
            } => format!("-{}", go(expr, false)?),
            Expr::Binary {
                op, left, right, ..
            } => {
                let sign = match op {
                    BinOp::Add => "+",
                    BinOp::Sub => "-",
                    BinOp::Mul => "*",
                    BinOp::Div => "/",
                    BinOp::Rem => "%",
                    _ => return None,
                };
                let text = format!("{} {sign} {}", go(left, false)?, go(right, false)?);
                if top {
                    text
                } else {
                    format!("({text})")
                }
            }
            _ => return None,
        })
    }
    go(e, true)
}

/// The conditions of the `if` statements of a loop body that leave the loop (a `return` or
/// a `break` among the statements they run), not counting loops inside the body.
fn early_exits<'p>(stmts: &'p [Stmt], out: &mut Vec<&'p Expr>) {
    for s in stmts {
        match s {
            Stmt::If {
                cond,
                then_body,
                else_body,
                ..
            } => {
                if then_body
                    .iter()
                    .any(|t| matches!(t, Stmt::Return { .. } | Stmt::Break { .. }))
                {
                    out.push(cond);
                }
                early_exits(then_body, out);
                early_exits(else_body, out);
            }
            Stmt::Try { body, handler, .. } => {
                early_exits(body, out);
                early_exits(handler, out);
            }
            _ => {}
        }
    }
}

fn assigned(stmts: &[Stmt], out: &mut HashSet<String>) {
    for s in stmts {
        match s {
            Stmt::Let { name, .. }
            | Stmt::Assign { name, .. }
            | Stmt::CompoundAssign { name, .. } => {
                out.insert(name.clone());
            }
            Stmt::If {
                then_body,
                else_body,
                ..
            } => {
                assigned(then_body, out);
                assigned(else_body, out);
            }
            Stmt::While { body, .. } => assigned(body, out),
            Stmt::For { var, body, .. } => {
                out.insert(var.clone());
                assigned(body, out);
            }
            Stmt::Try {
                body,
                handler,
                err_name,
                ..
            } => {
                assigned(body, out);
                assigned(handler, out);
                if let Some(n) = err_name {
                    out.insert(n.clone());
                }
            }
            _ => {}
        }
    }
}
