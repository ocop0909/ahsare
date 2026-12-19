//! Read-ahead for tool scripts (docs/DESIGN_V16.md).
//!
//! A script that asks a tool once per element of a list,
//!
//! ```text
//! for o in orders:
//!     full = tool("desk.get_order", {"id": o["id"]})
//! ```
//!
//! waits for one answer after another, although every call is known the moment the loop
//! starts. When a host asks for it ([`set_tool_lookahead`]), this pass writes one hidden call
//! in front of such a loop that tells the host which calls the loop is about to make. The
//! host may then ask for several of them at a time; the loop itself runs unchanged and finds
//! the answers waiting.
//!
//! The pass only guesses. What it hands the host is "tool `desk.get_order`, with these
//! arguments, for each element of `orders`", worked out from the loop's text: the arguments
//! have to be made of the loop's element, of names set before the loop, and of written-out
//! values. A host keeps an answer under the tool's name and the exact arguments and gives it
//! out only to a call with that name and those arguments, so a wrong guess costs a read that
//! nobody uses and never changes what a program computes. For the same reason the hidden call
//! cannot fail: it evaluates nothing but names that are certainly set and written-out values,
//! and everything else (an index, a key) is looked up by [`ahead`], which gives up on an
//! element in silence.

use crate::ast::*;
use crate::desugar::ELSE_MARK;
use crate::stdlib::{PAIRS_FN, UNPACK_FN};
use crate::Value;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};

/// The hidden built-in: `__tool_ahead("server.tool", elements, arguments, wanted)`.
pub(crate) const AHEAD_FN: &str = "__tool_ahead";

/// Most calls one hidden call announces.
const MAX_AHEAD: usize = 4096;
/// Most different calls announced for one loop.
const MAX_PER_LOOP: usize = 6;
/// How deep the pass follows the program's own functions from a loop body.
const MAX_INLINE_DEPTH: usize = 3;

/// Receives the calls a loop is about to make: the tool's name as the program wrote it and
/// the arguments of each call as the text of a JSON object, in the loop's order. It is a
/// hint: the host may ignore it, and it answers nothing.
///
/// The third argument is given for calls that follow from the answer of another call the
/// loop makes for the same element (`t = tool("get_ticket", ..)`, then
/// `tool("get_customer", {"id": t["customer_id"]})`): that other tool's name and its
/// arguments, one for each call. In the arguments of such a call, a value that comes from
/// the answer is written `{"$answer": ["customer_id"]}`: the keys that lead to it.
pub type ToolAheadHost = Box<dyn FnMut(&str, Vec<String>, Option<(&str, Vec<String>)>)>;

/// The key that marks a value taken from another call's answer (see [`ToolAheadHost`]).
pub const ANSWER_KEY: &str = "$answer";

/// The hidden built-in for a call that follows from another call's answer:
/// `__tool_after("server.tool", elements, arguments, wanted, "server.first", its arguments)`.
pub(crate) const AFTER_FN: &str = "__tool_after";

thread_local! {
    static HOST: RefCell<Option<ToolAheadHost>> = const { RefCell::new(None) };
    /// Set while a program is parsed a second time without the pass (see [`without`]).
    static OFF: Cell<bool> = const { Cell::new(false) };
    /// Whether the last program parsed on this thread got a hidden call.
    static PLANNED: Cell<bool> = const { Cell::new(false) };
}

/// Installs (or with `None` removes) what hears about the tool calls a loop is about to make
/// in the programs that are parsed and run on this thread from now on.
pub fn set_tool_lookahead(host: Option<ToolAheadHost>) {
    HOST.with(|h| *h.borrow_mut() = host);
}

fn wanted() -> bool {
    !OFF.with(Cell::get) && HOST.with(|h| h.borrow().is_some())
}

/// Whether the last program parsed on this thread got a hidden call.
pub(crate) fn planned() -> bool {
    PLANNED.with(Cell::get)
}

/// Runs `f` with the pass switched off: how a program that the checker refuses with its
/// hidden calls is parsed again as it was written.
pub(crate) fn without<T>(f: impl FnOnce() -> T) -> T {
    OFF.with(|o| o.set(true));
    let out = f();
    OFF.with(|o| o.set(false));
    out
}

// ---------------------------------------------------------------------------------------
// The run-time half: the hidden built-in.

/// `__tool_ahead(name, elements, arguments, wanted)`: works out the arguments of each call
/// and hands them to the host. `wanted` is `()` or one Bool per element: whether the loop
/// reaches the call for that element. `__tool_after` has two more arguments: the tool whose
/// answer the call follows from, and that tool's arguments. Never fails and answers `()`.
#[cold]
#[inline(never)]
pub(crate) fn ahead(args: &[Value]) {
    let (name, elements, template, wanted, first) = match args {
        [Value::Str(name), elements, template, wanted] => (name, elements, template, wanted, None),
        [Value::Str(name), elements, template, wanted, Value::Str(first), first_args] => {
            (name, elements, template, wanted, Some((first, first_args)))
        }
        _ => return,
    };
    let Some(elements) = elements_of(elements) else {
        return;
    };
    let wanted = match wanted {
        Value::List(flags) if flags.len() == elements.len() => Some(flags.values()),
        Value::Unit => None,
        // A list of another length was cut short or is no list of flags: nothing is known.
        _ => return,
    };
    let json_of = |template: &Value, element: &Value| match build(template, Some(element)) {
        Some(map @ Value::Map(_)) => crate::interpreter::json_encode_value(&map).ok(),
        _ => None,
    };
    let mut calls = Vec::new();
    let mut firsts = Vec::new();
    for (i, element) in elements.iter().enumerate() {
        if wanted
            .as_ref()
            .is_some_and(|flags| flags[i] == Value::Bool(false))
        {
            continue;
        }
        let Some(json) = json_of(template, element) else {
            continue;
        };
        if let Some((_, first_args)) = first {
            let Some(first_json) = json_of(first_args, element) else {
                continue;
            };
            firsts.push(first_json);
        }
        calls.push(json);
    }
    if calls.is_empty() {
        return;
    }
    // The host is taken out for the call, as the tool host is.
    let Some(mut host) = HOST.with(|h| h.borrow_mut().take()) else {
        return;
    };
    host(name, calls, first.map(|(tool, _)| (tool.as_str(), firsts)));
    HOST.with(|h| {
        let mut slot = h.borrow_mut();
        if slot.is_none() {
            *slot = Some(host);
        }
    });
}

fn tag_of(node: &Value) -> Option<(&str, &[Value])> {
    let Value::List(items) = node else {
        return None;
    };
    // A node starts with its tag, a text, so its list keeps whole values.
    let crate::ListView::Any(items) = items.view() else {
        return None;
    };
    let (Value::Str(tag), rest) = items.split_first()? else {
        return None;
    };
    Some((tag.as_str(), rest))
}

/// The first elements a loop over the described value visits.
fn elements_of(node: &Value) -> Option<Vec<Value>> {
    let (tag, rest) = tag_of(node)?;
    match tag {
        "r" => {
            let (Value::Int(start), Value::Int(end)) =
                (build(rest.first()?, None)?, build(rest.get(1)?, None)?)
            else {
                return None;
            };
            Some(
                (start..end)
                    .take(MAX_AHEAD)
                    .map(Value::Int)
                    .collect::<Vec<_>>(),
            )
        }
        "pairs" => match build(rest.first()?, None)? {
            Value::Map(map) => Some(
                map.iter()
                    .take(MAX_AHEAD)
                    .map(|(k, v)| Value::list(vec![Value::Str(k.clone()), v.clone()]))
                    .collect(),
            ),
            Value::List(items) => Some(items.iter().take(MAX_AHEAD).collect()),
            _ => None,
        },
        _ => match build(node, None)? {
            Value::List(items) => Some(items.iter().take(MAX_AHEAD).collect()),
            _ => None,
        },
    }
}

/// The value a template node stands for, with `element` as the loop's element.
fn build(node: &Value, element: Option<&Value>) -> Option<Value> {
    let (tag, rest) = tag_of(node)?;
    match tag {
        // A written-out value.
        "c" => rest.first().cloned(),
        // A path from the loop's element: `o["id"]` is `["p", "id"]`.
        "p" => walk(element?.clone(), rest),
        // A value of another call's answer, left for the host: `{"$answer": [keys]}`.
        "a" => {
            let mut map = std::collections::BTreeMap::new();
            map.insert(ANSWER_KEY.to_string(), Value::list(rest.to_vec()));
            Some(Value::Map(std::sync::Arc::new(map)))
        }
        // A path from a name set before the loop: `cfg["region"]` is `["g", cfg, "region"]`.
        "g" => walk(rest.first()?.clone(), &rest[1..]),
        // A map: keys and nodes in turn.
        "m" => {
            let mut map = std::collections::BTreeMap::new();
            for pair in rest.chunks(2) {
                let [Value::Str(key), value] = pair else {
                    return None;
                };
                map.insert(key.clone(), build(value, element)?);
            }
            Some(Value::Map(std::sync::Arc::new(map)))
        }
        "l" => Some(Value::list(
            rest.iter()
                .map(|n| build(n, element))
                .collect::<Option<Vec<_>>>()?,
        )),
        // Text put together from texts and whole numbers.
        "s" => {
            let mut text = String::new();
            for part in rest {
                match build(part, element)? {
                    Value::Str(s) => text.push_str(&s),
                    Value::Int(n) => text.push_str(&n.to_string()),
                    _ => return None,
                }
            }
            Some(Value::Str(text))
        }
        // A whole number plus a written-out one.
        "+" => match (build(rest.first()?, element)?, rest.get(1)?) {
            (Value::Int(a), Value::Int(b)) => a.checked_add(*b).map(Value::Int),
            _ => None,
        },
        _ => None,
    }
}

fn walk(mut value: Value, keys: &[Value]) -> Option<Value> {
    for key in keys {
        if value.contains_secret() {
            return None;
        }
        value = crate::interpreter::eval_index(&value, key.clone()).ok()?;
    }
    Some(value)
}

// ---------------------------------------------------------------------------------------
// The parse-time half: the pass.

/// What an expression of a loop body is, seen from in front of the loop.
#[derive(Clone, Debug, PartialEq)]
enum T {
    /// A written-out value.
    Lit(Expr),
    /// The loop's element, followed through keys.
    Elem(Vec<Expr>),
    /// A name that is set before the loop, followed through keys.
    Name(String, Vec<Expr>),
    /// The answer of the loop's call number `.0` for the same element, followed through keys.
    Answer(usize, Vec<Expr>),
    Map(Vec<(String, T)>),
    List(Vec<T>),
    Text(Vec<T>),
    Plus(Box<T>, i64),
}

impl T {
    fn uses_element(&self) -> bool {
        match self {
            T::Elem(_) | T::Answer(..) => true,
            T::Lit(_) | T::Name(..) => false,
            T::Map(pairs) => pairs.iter().any(|(_, t)| t.uses_element()),
            T::List(items) | T::Text(items) => items.iter().any(T::uses_element),
            T::Plus(inner, _) => inner.uses_element(),
        }
    }

    /// The expression that has this value inside the loop, with `element` as the name of the
    /// loop's element.
    fn to_expr(&self, element: &str, line: usize) -> Option<Expr> {
        let path = |root: Expr, keys: &[Expr]| {
            keys.iter().fold(root, |target, key| Expr::Index {
                target: Box::new(target),
                index: Box::new(key.clone()),
                line,
            })
        };
        match self {
            T::Lit(e) => Some(e.clone()),
            T::Elem(keys) => Some(path(Expr::Var(element.to_string(), line), keys)),
            T::Name(name, keys) => Some(path(Expr::Var(name.clone(), line), keys)),
            T::Plus(inner, n) => Some(Expr::Binary {
                op: BinOp::Add,
                left: Box::new(inner.to_expr(element, line)?),
                right: Box::new(Expr::IntLit(*n, line)),
                line,
            }),
            T::Map(_) | T::List(_) | T::Text(_) | T::Answer(..) => None,
        }
    }

    /// Adds to `out` the calls whose answers this value needs.
    fn answers(&self, out: &mut Vec<usize>) {
        match self {
            T::Answer(call, _) => {
                if !out.contains(call) {
                    out.push(*call);
                }
            }
            T::Lit(_) | T::Elem(_) | T::Name(..) => {}
            T::Map(pairs) => pairs.iter().for_each(|(_, t)| t.answers(out)),
            T::List(items) | T::Text(items) => items.iter().for_each(|t| t.answers(out)),
            T::Plus(inner, _) => inner.answers(out),
        }
    }

    /// The list literal [`build`] reads.
    fn emit(&self, line: usize) -> Expr {
        let tagged = |tag: &str, mut rest: Vec<Expr>| {
            let mut items = vec![Expr::StrLit(tag.to_string(), line)];
            items.append(&mut rest);
            Expr::ListLit(items, line)
        };
        match self {
            T::Lit(e) => tagged("c", vec![e.clone()]),
            T::Elem(keys) => tagged("p", keys.clone()),
            T::Answer(_, keys) => tagged("a", keys.clone()),
            T::Name(name, keys) => {
                let mut rest = vec![Expr::Var(name.clone(), line)];
                rest.extend(keys.iter().cloned());
                tagged("g", rest)
            }
            T::Map(pairs) => tagged(
                "m",
                pairs
                    .iter()
                    .flat_map(|(k, t)| [Expr::StrLit(k.clone(), line), t.emit(line)])
                    .collect(),
            ),
            T::List(items) => tagged("l", items.iter().map(|t| t.emit(line)).collect()),
            T::Text(items) => tagged("s", items.iter().map(|t| t.emit(line)).collect()),
            T::Plus(inner, n) => tagged("+", vec![inner.emit(line), Expr::IntLit(*n, line)]),
        }
    }
}

/// What the names of a body stand for at one point of it.
#[derive(Clone)]
struct Env<'a> {
    /// Names with a known meaning (`Some`) and names that are set in a way the pass does not
    /// follow (`None`).
    vars: HashMap<String, Option<T>>,
    /// Names that are certainly set in front of the loop and that the body leaves alone.
    names: &'a HashSet<String>,
}

/// One tool call a loop makes: the tool, its arguments, and the conditions under which the
/// loop reaches it (`None`: not known, so every element counts).
struct Found {
    tool: String,
    args: T,
    when: Option<Vec<Expr>>,
    /// The call whose answer the arguments need, for a call that follows from one.
    after: Option<usize>,
    /// Where in the body the call stands (see [`Pass::place`]).
    place: (usize, usize),
}

struct Pass<'a> {
    fns: &'a HashMap<String, FnDecl>,
    /// The program's declared globals: set before any statement runs.
    globals: &'a HashSet<String>,
    /// The functions the scan is inside of.
    stack: Vec<String>,
    found: Vec<Found>,
    /// The name of the loop's element.
    element: &'a str,
    /// The conditions on the way to the statement being scanned, written with the loop's
    /// element and names set before the loop. A condition the pass cannot write so is left
    /// out, which only makes the guess wider.
    when: Vec<Expr>,
    /// The block being scanned and how many of its `if ..: continue` lines are passed. A
    /// call that follows from another call's answer is announced only when both stand at
    /// the same place: then the loop reaches both or neither.
    place: (usize, usize),
    blocks: usize,
}

/// Writes the hidden calls into `program`. Does nothing unless a host asked for them.
pub(crate) fn plan(program: &mut Program) {
    PLANNED.with(|p| p.set(false));
    if !wanted() || program.functions.iter().any(|f| f.name == "tool") {
        return;
    }
    let fns: HashMap<String, FnDecl> = program
        .functions
        .iter()
        .map(|f| (f.name.clone(), f.clone()))
        .collect();
    // A declared global is set before any statement runs, unless an initializer calls a
    // function: that function runs while later globals are still unset.
    let mut calls_early = false;
    for g in &program.globals {
        visit(&g.init, &mut |e| {
            calls_early |= matches!(e, Expr::Call { .. } | Expr::MethodCall { .. });
            true
        });
    }
    let globals: HashSet<String> = if calls_early {
        HashSet::new()
    } else {
        program.globals.iter().map(|g| g.name.clone()).collect()
    };
    let mut any = false;
    for f in &mut program.functions {
        let mut scope = globals.clone();
        scope.extend(f.params.iter().map(|p| p.name.clone()));
        any |= block(&mut f.body, &mut scope, &fns, &globals);
    }
    let mut scope = globals.clone();
    any |= block(&mut program.top_stmts, &mut scope, &fns, &globals);
    PLANNED.with(|p| p.set(any));
}

/// Walks a block; `scope` holds the names that are certainly set at each statement.
fn block(
    stmts: &mut Vec<Stmt>,
    scope: &mut HashSet<String>,
    fns: &HashMap<String, FnDecl>,
    globals: &HashSet<String>,
) -> bool {
    let mut any = false;
    let mut i = 0;
    while i < stmts.len() {
        let mut hidden = Vec::new();
        match &mut stmts[i] {
            Stmt::For {
                var,
                iter,
                body,
                line,
            } => {
                hidden = for_loop(var, iter, body, *line, scope, fns, globals);
                let mut inner = scope.clone();
                inner.insert(var.clone());
                any |= block(body, &mut inner, fns, globals);
            }
            Stmt::If {
                then_body,
                else_body,
                ..
            } => {
                any |= block(then_body, &mut scope.clone(), fns, globals);
                any |= block(else_body, &mut scope.clone(), fns, globals);
            }
            Stmt::While { body, .. } => {
                any |= block(body, &mut scope.clone(), fns, globals);
            }
            Stmt::Try {
                body,
                err_name,
                handler,
                ..
            } => {
                any |= block(body, &mut scope.clone(), fns, globals);
                let mut inner = scope.clone();
                inner.extend(err_name.iter().cloned());
                any |= block(handler, &mut inner, fns, globals);
            }
            simple => hidden = comprehensions(simple, scope, fns, globals),
        }
        if let Stmt::Let { name, .. } | Stmt::Assign { name, .. } = &stmts[i] {
            scope.insert(name.clone());
        }
        let n = hidden.len();
        any |= n > 0;
        for (k, s) in hidden.into_iter().enumerate() {
            stmts.insert(i + k, s);
        }
        i += n + 1;
    }
    any
}

fn hidden_calls(
    found: Vec<Found>,
    var: Option<&str>,
    iter: &Expr,
    elements: &Expr,
    line: usize,
) -> Vec<Stmt> {
    // What a call that follows from another call's answer says about that call.
    let firsts: Vec<(String, Expr)> = found
        .iter()
        .map(|f| (f.tool.clone(), f.args.emit(line)))
        .collect();
    found
        .into_iter()
        .map(|f| {
            let wanted = match (var, f.when) {
                (Some(var), Some(when)) if !when.is_empty() => wanted_expr(var, iter, when, line),
                _ => None,
            };
            let guarded = wanted.is_some();
            let mut args = vec![
                Expr::StrLit(f.tool, line),
                elements.clone(),
                f.args.emit(line),
                wanted.unwrap_or(Expr::UnitLit(line)),
            ];
            let name = match f.after.and_then(|i| firsts.get(i)) {
                Some((first, first_args)) => {
                    args.push(Expr::StrLit(first.clone(), line));
                    args.push(first_args.clone());
                    AFTER_FN
                }
                None => AHEAD_FN,
            };
            let call = Stmt::Expr {
                expr: Expr::Call {
                    name: name.to_string(),
                    args,
                    line,
                },
                line,
            };
            if !guarded {
                return call;
            }
            // The conditions are the program's own expressions and may fail (a missing key);
            // then the loop is left without its guess. Like `a else b`, this takes only the
            // errors a program can recover from and is not what `--caught` reports.
            Stmt::Try {
                body: vec![call],
                err_name: None,
                handler: Vec::new(),
                recover_only: true,
                line,
            }
        })
        .collect()
}

/// `[c1 and c2 for var in <the first elements of iter>]`: for which elements the loop reaches
/// a call.
fn wanted_expr(var: &str, iter: &Expr, when: Vec<Expr>, line: usize) -> Option<Expr> {
    let call = |name: &str, args: Vec<Expr>| Expr::Call {
        name: name.to_string(),
        args,
        line,
    };
    let most = Expr::IntLit(MAX_AHEAD as i64, line);
    let first = |list: Expr, counted: Expr| Expr::MethodCall {
        target: Box::new(list),
        method: "slice".to_string(),
        args: vec![
            Expr::IntLit(0, line),
            call("min", vec![call("len", vec![counted]), most.clone()]),
        ],
        line,
    };
    let capped = match iter {
        Expr::Range { start, end, .. } => Expr::Range {
            start: start.clone(),
            // `min(end, start + MAX)`, without adding to a start near the largest number.
            end: Box::new(call(
                "min",
                vec![
                    (**end).clone(),
                    Expr::Cond {
                        cond: Box::new(Expr::Binary {
                            op: BinOp::Lt,
                            left: start.clone(),
                            right: Box::new(Expr::IntLit(i64::MAX - MAX_AHEAD as i64, line)),
                            line,
                        }),
                        then_expr: Box::new(Expr::Binary {
                            op: BinOp::Add,
                            left: start.clone(),
                            right: Box::new(most.clone()),
                            line,
                        }),
                        else_expr: end.clone(),
                        line,
                    },
                ],
            )),
            line,
        },
        Expr::Call { name, args, .. } if name == PAIRS_FN && args.len() == 1 => {
            first(iter.clone(), args[0].clone())
        }
        other => first(other.clone(), other.clone()),
    };
    let all = when.into_iter().reduce(|a, b| Expr::Binary {
        op: BinOp::And,
        left: Box::new(a),
        right: Box::new(b),
        line,
    })?;
    Some(Expr::ListComp {
        item: Box::new(all),
        vars: vec![var.to_string()],
        iter: Box::new(capped),
        cond: None,
        line,
    })
}

/// The hidden calls for one `for` loop.
fn for_loop(
    var: &str,
    iter: &Expr,
    body: &[Stmt],
    line: usize,
    scope: &HashSet<String>,
    fns: &HashMap<String, FnDecl>,
    globals: &HashSet<String>,
) -> Vec<Stmt> {
    let mut assigned = HashMap::new();
    count_assigned(body, &mut assigned);
    let names: HashSet<String> = scope
        .iter()
        .filter(|n| !assigned.contains_key(*n) && n.as_str() != var)
        .cloned()
        .collect();
    // The hidden statements carry no source line: they are not what a report about the
    // loop's line shows names for.
    let _ = line;
    let line = 0;
    let Some(elements) = elements_expr(iter, scope, line) else {
        return Vec::new();
    };
    let mut env = Env {
        vars: HashMap::new(),
        names: &names,
    };
    env.vars.insert(var.to_string(), Some(T::Elem(Vec::new())));
    let mut pass = Pass {
        fns,
        globals,
        stack: Vec::new(),
        found: Vec::new(),
        element: var,
        when: Vec::new(),
        place: (0, 0),
        blocks: 0,
    };
    pass.stmts(body, &mut env);
    hidden_calls(pass.found, Some(var), iter, &elements, line)
}

/// The hidden calls for the comprehensions of one plain statement.
fn comprehensions(
    stmt: &Stmt,
    scope: &HashSet<String>,
    fns: &HashMap<String, FnDecl>,
    globals: &HashSet<String>,
) -> Vec<Stmt> {
    let mut out = Vec::new();
    let line = 0;
    for_each_expr(stmt, &mut |top| {
        visit(top, &mut |e| {
            let Expr::ListComp {
                item,
                vars,
                iter,
                cond,
                ..
            } = e
            else {
                return true;
            };
            let Some(elements) = elements_expr(iter, scope, line) else {
                return true;
            };
            let names: HashSet<String> = scope
                .iter()
                .filter(|n| !vars.contains(*n))
                .cloned()
                .collect();
            let mut env = Env {
                vars: HashMap::new(),
                names: &names,
            };
            match vars.as_slice() {
                [one] => {
                    env.vars.insert(one.clone(), Some(T::Elem(Vec::new())));
                }
                many => {
                    for (i, name) in many.iter().enumerate() {
                        env.vars.insert(
                            name.clone(),
                            Some(T::Elem(vec![Expr::IntLit(i as i64, line)])),
                        );
                    }
                }
            }
            let element = match vars.as_slice() {
                [one] => Some(one.as_str()),
                _ => None,
            };
            let mut pass = Pass {
                fns,
                globals,
                stack: Vec::new(),
                found: Vec::new(),
                element: element.unwrap_or(""),
                when: Vec::new(),
                place: (0, 0),
                blocks: 0,
            };
            if let Some(c) = cond {
                pass.expr(c, &env);
                // `[tool(..) for x in xs if c]` asks only for the elements `c` keeps.
                if element.is_some() {
                    pass.when.extend(pass.pure(c, &env));
                }
            }
            pass.expr(item, &env);
            out.extend(hidden_calls(pass.found, element, iter, &elements, line));
            // The comprehensions inside this one are left alone.
            false
        });
    });
    out
}

/// The description of what a loop goes over, for [`elements_of`].
fn elements_expr(iter: &Expr, scope: &HashSet<String>, line: usize) -> Option<Expr> {
    let env = Env {
        vars: HashMap::new(),
        names: scope,
    };
    let fixed = |e: &Expr| -> Option<T> {
        match to_t(e, &env)? {
            t @ (T::Lit(Expr::IntLit(..)) | T::Name(..)) => Some(t),
            _ => None,
        }
    };
    let tagged = |tag: &str, rest: Vec<Expr>| {
        let mut items = vec![Expr::StrLit(tag.to_string(), line)];
        items.extend(rest);
        Expr::ListLit(items, line)
    };
    match iter {
        Expr::Range { start, end, .. } => Some(tagged(
            "r",
            vec![fixed(start)?.emit(line), fixed(end)?.emit(line)],
        )),
        Expr::Call { name, args, .. } if name == PAIRS_FN && args.len() == 1 => {
            match to_t(&args[0], &env)? {
                t @ T::Name(..) => Some(tagged("pairs", vec![t.emit(line)])),
                _ => None,
            }
        }
        other => match to_t(other, &env)? {
            t @ T::Name(..) => Some(t.emit(line)),
            _ => None,
        },
    }
}

/// What `e` is, seen from in front of the loop; `None` when the pass cannot tell.
fn to_t(e: &Expr, env: &Env) -> Option<T> {
    match e {
        Expr::IntLit(..) | Expr::FloatLit(..) | Expr::BoolLit(..) | Expr::StrLit(..) => {
            Some(T::Lit(e.clone()))
        }
        Expr::Var(name, _) => match env.vars.get(name) {
            Some(known) => known.clone(),
            None if env.names.contains(name) => Some(T::Name(name.clone(), Vec::new())),
            None => None,
        },
        Expr::Index { target, index, .. } => {
            let key = match &**index {
                Expr::StrLit(..) => (**index).clone(),
                Expr::IntLit(n, _) if *n >= 0 => (**index).clone(),
                _ => return None,
            };
            match to_t(target, env)? {
                T::Elem(mut keys) => {
                    keys.push(key);
                    Some(T::Elem(keys))
                }
                T::Name(name, mut keys) => {
                    keys.push(key);
                    Some(T::Name(name, keys))
                }
                T::Answer(call, mut keys) => {
                    keys.push(key);
                    Some(T::Answer(call, keys))
                }
                _ => None,
            }
        }
        // `for a, b in pairs:` reads `__unpack(item, 2)[0]`.
        Expr::Call { name, args, .. } if name == UNPACK_FN && args.len() == 2 => {
            to_t(&args[0], env)
        }
        Expr::Call { name, args, .. } if name == "str" && args.len() == 1 => {
            match to_t(&args[0], env)? {
                // The host fills in whole values of an answer, not parts of a text.
                T::Answer(..) => None,
                t => Some(T::Text(vec![t])),
            }
        }
        Expr::MapLit(pairs, _) => pairs
            .iter()
            .map(|(k, v)| match k {
                Expr::StrLit(key, _) => Some((key.clone(), to_t(v, env)?)),
                _ => None,
            })
            .collect::<Option<Vec<_>>>()
            .map(T::Map),
        Expr::ListLit(items, _) => items
            .iter()
            .map(|x| to_t(x, env))
            .collect::<Option<Vec<_>>>()
            .map(T::List),
        Expr::StrInterp(parts, line) => parts
            .iter()
            .map(|p| match p {
                InterpPart::Lit(text) => Some(T::Lit(Expr::StrLit(text.clone(), *line))),
                InterpPart::Expr(x) => match to_t(x, env)? {
                    T::Answer(..) => None,
                    t => Some(t),
                },
            })
            .collect::<Option<Vec<_>>>()
            .map(T::Text),
        Expr::Binary {
            op: op @ (BinOp::Add | BinOp::Sub),
            left,
            right,
            ..
        } => {
            let Expr::IntLit(n, _) = &**right else {
                return None;
            };
            let n = if *op == BinOp::Add {
                *n
            } else {
                n.checked_neg()?
            };
            match to_t(left, env)? {
                T::Plus(inner, _) if matches!(*inner, T::Answer(..)) => None,
                t @ (T::Elem(_) | T::Name(..) | T::Plus(..)) => Some(T::Plus(Box::new(t), n)),
                _ => None,
            }
        }
        _ => None,
    }
}

/// How often each name is set in `stmts`, at any depth.
fn count_assigned(stmts: &[Stmt], out: &mut HashMap<String, usize>) {
    for s in stmts {
        match s {
            Stmt::Let { name, .. }
            | Stmt::Assign { name, .. }
            | Stmt::CompoundAssign { name, .. } => {
                // `x += 1` makes `x` a name that changes, whatever else sets it.
                let by = if matches!(s, Stmt::CompoundAssign { .. }) {
                    2
                } else {
                    1
                };
                *out.entry(name.clone()).or_default() += by;
            }
            Stmt::IndexAssign { target, .. } | Stmt::FieldAssign { target, .. } => {
                let mut root = target;
                while let Expr::Index { target, .. } | Expr::FieldAccess { target, .. } = root {
                    root = target;
                }
                if let Expr::Var(name, _) = root {
                    *out.entry(name.clone()).or_default() += 2;
                }
            }
            Stmt::If {
                then_body,
                else_body,
                ..
            } => {
                count_assigned(then_body, out);
                count_assigned(else_body, out);
            }
            Stmt::While { body, .. } => count_assigned(body, out),
            Stmt::For { var, body, .. } => {
                *out.entry(var.clone()).or_default() += 2;
                count_assigned(body, out);
            }
            Stmt::Try {
                body,
                err_name,
                handler,
                ..
            } => {
                count_assigned(body, out);
                if let Some(name) = err_name {
                    *out.entry(name.clone()).or_default() += 2;
                }
                count_assigned(handler, out);
            }
            Stmt::Return { .. }
            | Stmt::Expr { .. }
            | Stmt::Raise { .. }
            | Stmt::Break { .. }
            | Stmt::Continue { .. } => {}
        }
    }
}

/// Marks the names `stmts` set as names whose meaning is no longer known.
fn forget_assigned(stmts: &[&[Stmt]], env: &mut Env) {
    let mut assigned = HashMap::new();
    for block in stmts {
        count_assigned(block, &mut assigned);
    }
    for name in assigned.into_keys() {
        env.vars.insert(name, None);
    }
}

/// Whether a block always leaves the loop's pass (or the function) at its end.
fn leaves(stmts: &[Stmt]) -> bool {
    matches!(
        stmts.last(),
        Some(Stmt::Continue { .. } | Stmt::Break { .. } | Stmt::Return { .. } | Stmt::Raise { .. })
    )
}

impl Pass<'_> {
    /// Scans a block in order. A name means what it was last set to on the way here, which
    /// inside a `while` is its meaning on the first pass: a guess, as everything here is.
    fn stmts(&mut self, stmts: &[Stmt], env: &mut Env) {
        let depth = self.when.len();
        let outer = self.place;
        self.blocks += 1;
        self.place = (self.blocks, 0);
        for s in stmts {
            match s {
                Stmt::Let { name, value, .. } | Stmt::Assign { name, value, .. } => {
                    self.expr(value, env);
                    let meaning = to_t(value, env).or_else(|| self.answer_of(value, env));
                    env.vars.insert(name.clone(), meaning);
                }
                Stmt::CompoundAssign { name, value, .. } => {
                    self.expr(value, env);
                    env.vars.insert(name.clone(), None);
                }
                Stmt::IndexAssign {
                    target,
                    index,
                    value,
                    ..
                } => {
                    self.expr(target, env);
                    self.expr(index, env);
                    self.expr(value, env);
                    forget_assigned(&[std::slice::from_ref(s)], env);
                }
                Stmt::FieldAssign { target, value, .. } => {
                    self.expr(target, env);
                    self.expr(value, env);
                    forget_assigned(&[std::slice::from_ref(s)], env);
                }
                Stmt::If {
                    cond,
                    then_body,
                    else_body,
                    ..
                } => {
                    self.expr(cond, env);
                    let known = self.pure(cond, env);
                    let not = |c: &Expr| Expr::Unary {
                        op: UnaryOp::Not,
                        expr: Box::new(c.clone()),
                        line: s.line(),
                    };
                    let here = self.when.len();
                    self.when.extend(known.iter().cloned());
                    self.stmts(then_body, &mut env.clone());
                    self.when.truncate(here);
                    self.when.extend(known.iter().map(not));
                    self.stmts(else_body, &mut env.clone());
                    self.when.truncate(here);
                    forget_assigned(&[then_body, else_body], env);
                    // `if c: continue` (or `break`, `return`): what follows runs when not c.
                    if let Some(c) = &known {
                        match (leaves(then_body), leaves(else_body)) {
                            (true, false) => self.when.push(not(c)),
                            (false, true) => self.when.push(c.clone()),
                            _ => {}
                        }
                    }
                    // What follows a branch that leaves is not reached by every element
                    // that reached what stands before it.
                    if leaves(then_body) || leaves(else_body) {
                        self.place.1 += 1;
                    }
                }
                Stmt::While { cond, body, .. } => {
                    self.expr(cond, env);
                    self.stmts(body, &mut env.clone());
                    forget_assigned(&[body], env);
                }
                // A loop inside the loop gets hidden calls of its own, each time it starts.
                Stmt::For { iter, body, .. } => {
                    self.expr(iter, env);
                    forget_assigned(&[body], env);
                }
                Stmt::Try { body, handler, .. } => {
                    self.stmts(body, &mut env.clone());
                    self.stmts(handler, &mut env.clone());
                    forget_assigned(&[body, handler], env);
                }
                Stmt::Return { value, .. } => {
                    if let Some(v) = value {
                        self.expr(v, env);
                    }
                }
                Stmt::Expr { expr, .. } => self.expr(expr, env),
                Stmt::Raise { value, .. } => self.expr(value, env),
                Stmt::Break { .. } | Stmt::Continue { .. } => {}
            }
        }
        self.when.truncate(depth);
        self.place = outer;
    }

    /// `e` written with the loop's element and names set before the loop, when it is a
    /// condition that can be asked in front of the loop: it calls nothing of the program's
    /// own and changes nothing.
    fn pure(&self, e: &Expr, env: &Env) -> Option<Expr> {
        if self.element.is_empty() {
            return None;
        }
        let line = match e {
            Expr::Var(_, line) => *line,
            _ => 0,
        };
        let boxed = |x: &Expr| self.pure(x, env).map(Box::new);
        // A program may give a library name a meaning of its own.
        let own = |name: &str| {
            self.fns.contains_key(name)
                || self
                    .fns
                    .keys()
                    .any(|f| f.starts_with("__m_") && f.ends_with(name))
        };
        match e {
            Expr::IntLit(..) | Expr::FloatLit(..) | Expr::BoolLit(..) | Expr::StrLit(..) => {
                Some(e.clone())
            }
            Expr::Var(name, _) => match env.vars.get(name) {
                Some(Some(t)) => t.to_expr(self.element, line),
                Some(None) => None,
                None if env.names.contains(name) => Some(e.clone()),
                None => None,
            },
            Expr::Unary { op, expr, line } => Some(Expr::Unary {
                op: *op,
                expr: boxed(expr)?,
                line: *line,
            }),
            Expr::Binary {
                op,
                left,
                right,
                line,
            } => Some(Expr::Binary {
                op: *op,
                left: boxed(left)?,
                right: boxed(right)?,
                line: *line,
            }),
            Expr::Index {
                target,
                index,
                line,
            } => Some(Expr::Index {
                target: boxed(target)?,
                index: boxed(index)?,
                line: *line,
            }),
            Expr::FieldAccess {
                target,
                field,
                line,
            } if matches!(field.as_str(), "len" | "lower" | "upper" | "trim") && !own(field) => {
                Some(Expr::FieldAccess {
                    target: boxed(target)?,
                    field: field.clone(),
                    line: *line,
                })
            }
            Expr::MethodCall {
                target,
                method,
                args,
                line,
            } if matches!(
                method.as_str(),
                "contains" | "starts_with" | "startswith" | "ends_with" | "endswith" | "slice"
            ) && !own(method) =>
            {
                Some(Expr::MethodCall {
                    target: boxed(target)?,
                    method: method.clone(),
                    args: args
                        .iter()
                        .map(|a| self.pure(a, env))
                        .collect::<Option<Vec<_>>>()?,
                    line: *line,
                })
            }
            Expr::Call { name, args, line } if name == UNPACK_FN && args.len() == 2 => {
                let _ = line;
                self.pure(&args[0], env)
            }
            Expr::Call { name, args, line }
                if matches!(name.as_str(), "len" | "str" | "int" | "float" | "abs")
                    && args.len() == 1
                    && !own(name) =>
            {
                Some(Expr::Call {
                    name: name.clone(),
                    args: vec![self.pure(&args[0], env)?],
                    line: *line,
                })
            }
            _ => None,
        }
    }

    /// Notes a call the loop makes and answers its number among the calls noted.
    fn note(&mut self, tool: &str, args: T) -> Option<usize> {
        // A call whose arguments need an answer follows from exactly one call that needs
        // none itself and stands at the same place in the body.
        let mut needs = Vec::new();
        args.answers(&mut needs);
        let after = match needs.as_slice() {
            [] => None,
            [one] => {
                let first = self.found.get(*one)?;
                if first.after.is_some() || first.place != self.place {
                    return None;
                }
                Some(*one)
            }
            _ => return None,
        };
        if let Some(at) = self
            .found
            .iter()
            .position(|f| f.tool == tool && f.args == args)
        {
            // Reached on two ways: every element counts.
            if self.found[at].when.as_ref() != Some(&self.when) {
                self.found[at].when = None;
            }
            return Some(at);
        }
        if self.found.len() >= MAX_PER_LOOP {
            return None;
        }
        self.found.push(Found {
            tool: tool.to_string(),
            args,
            when: Some(self.when.clone()),
            after,
            place: self.place,
        });
        Some(self.found.len() - 1)
    }

    /// When `value` is a tool call the loop was noted to make, or keys of its answer
    /// (`tool(..)["customer"]`, with or without `else`): what a name set to it means.
    fn answer_of(&mut self, value: &Expr, env: &Env) -> Option<T> {
        let mut keys = Vec::new();
        let mut at = value;
        loop {
            match at {
                Expr::Index { target, index, .. } => {
                    match &**index {
                        Expr::StrLit(..) => keys.push((**index).clone()),
                        Expr::IntLit(n, _) if *n >= 0 => keys.push((**index).clone()),
                        _ => return None,
                    }
                    at = target;
                }
                Expr::Call { name, args, .. } if name == ELSE_MARK && args.len() == 2 => {
                    at = &args[0];
                }
                _ => break,
            }
        }
        let Expr::Call { name, args, .. } = at else {
            return None;
        };
        let (true, Some(Expr::StrLit(tool, _)), Some(given)) =
            (name == "tool", args.first(), args.get(1))
        else {
            return None;
        };
        let t @ T::Map(_) = to_t(given, env)? else {
            return None;
        };
        if !t.uses_element() {
            return None;
        }
        let call = self.note(tool, t)?;
        keys.reverse();
        Some(T::Answer(call, keys))
    }

    /// Notes the tool calls in `e`, also those of the program's own functions it calls.
    fn expr(&mut self, e: &Expr, env: &Env) {
        visit(e, &mut |x| {
            match x {
                Expr::Call { name, args, .. } if name == "tool" => {
                    if let (Some(Expr::StrLit(tool, _)), Some(given)) = (args.first(), args.get(1))
                    {
                        if let Some(t @ T::Map(_)) = to_t(given, env) {
                            if t.uses_element() {
                                let _ = self.note(tool, t);
                            }
                        }
                    }
                }
                Expr::Call { name, args, .. } if name != ELSE_MARK => {
                    if let Some(f) = self.fns.get(name) {
                        if f.params.len() == args.len()
                            && self.stack.len() < MAX_INLINE_DEPTH
                            && !self.stack.contains(name)
                        {
                            // Inside the function only its parameters, the names it sets
                            // itself and the declared globals mean anything.
                            let mut inner = Env {
                                vars: HashMap::new(),
                                names: self.globals,
                            };
                            for (p, a) in f.params.iter().zip(args) {
                                inner.vars.insert(p.name.clone(), to_t(a, env));
                            }
                            // Every other name the function sets is its own.
                            let mut assigned = HashMap::new();
                            count_assigned(&f.body, &mut assigned);
                            for local in assigned.into_keys() {
                                inner.vars.entry(local).or_insert(None);
                            }
                            self.stack.push(name.clone());
                            self.stmts(&f.body, &mut inner);
                            self.stack.pop();
                        }
                    }
                }
                // The element of a comprehension is not the loop's.
                Expr::ListComp { iter, .. } => {
                    self.expr(iter, env);
                    return false;
                }
                _ => {}
            }
            true
        });
    }
}

/// Calls `f` with every expression a plain statement holds.
fn for_each_expr(stmt: &Stmt, f: &mut dyn FnMut(&Expr)) {
    match stmt {
        Stmt::Let { value, .. }
        | Stmt::Assign { value, .. }
        | Stmt::CompoundAssign { value, .. }
        | Stmt::Raise { value, .. } => f(value),
        Stmt::IndexAssign {
            target,
            index,
            value,
            ..
        } => {
            f(target);
            f(index);
            f(value);
        }
        Stmt::FieldAssign { target, value, .. } => {
            f(target);
            f(value);
        }
        Stmt::Return { value, .. } => {
            if let Some(v) = value {
                f(v);
            }
        }
        Stmt::Expr { expr, .. } => f(expr),
        Stmt::If { .. }
        | Stmt::While { .. }
        | Stmt::For { .. }
        | Stmt::Try { .. }
        | Stmt::Break { .. }
        | Stmt::Continue { .. } => {}
    }
}

/// Calls `f` with `e` and, while `f` answers `true`, with everything inside it.
fn visit(e: &Expr, f: &mut dyn FnMut(&Expr) -> bool) {
    if !f(e) {
        return;
    }
    match e {
        Expr::IntLit(..)
        | Expr::FloatLit(..)
        | Expr::BoolLit(..)
        | Expr::StrLit(..)
        | Expr::UnitLit(..)
        | Expr::QtyLit { .. }
        | Expr::Var(..) => {}
        Expr::StrInterp(parts, _) => {
            for p in parts {
                if let InterpPart::Expr(x) = p {
                    visit(x, f);
                }
            }
        }
        Expr::Unary { expr, .. } | Expr::Secret { expr, .. } => visit(expr, f),
        Expr::Binary { left, right, .. } => {
            visit(left, f);
            visit(right, f);
        }
        Expr::Call { args, .. } | Expr::Print { args, .. } | Expr::ListLit(args, _) => {
            for a in args {
                visit(a, f);
            }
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
            visit(iter, f);
            visit(item, f);
            if let Some(c) = cond {
                visit(c, f);
            }
        }
        Expr::MapLit(pairs, _) => {
            for (k, v) in pairs {
                visit(k, f);
                visit(v, f);
            }
        }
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
            for a in args {
                visit(a, f);
            }
        }
        Expr::ModelInit { fields, .. } => {
            for (_, v) in fields {
                visit(v, f);
            }
        }
    }
}
