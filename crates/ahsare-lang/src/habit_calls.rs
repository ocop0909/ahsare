//! Calls written the way other languages write them (docs/DESIGN_V21.md): default and named
//! arguments of a program's own functions, `lambda` where a built-in takes a function
//! (`sorted(xs, key=lambda x: ..)`, `map`, `filter`, `min`, `max`), `range(n)`,
//! `isinstance`, `enumerate(xs, 1)`, `list(..)`, `m.get(key)` and a few methods.
//!
//! Everything here is rewritten into what the language already had before any later pass
//! sees the program, so the interpreter, the built programs and the browser run it without
//! knowing: a named argument becomes a positional one, a `lambda` becomes the body of a
//! comprehension, and what has no single expression (`a // b`, `range(a, b, step)`,
//! `del m[k]`) becomes a call of a small function written in Ahsare that is added to the
//! program only when it is used ([`PRELUDE`]).
//!
//! As in `habits.rs`, only programs that were errors before are read differently: a
//! program's own function or method of one of these names keeps its meaning.

use crate::ast::{BinOp, Expr, FnDecl, Program, UnaryOp};
use crate::LangError;
use std::collections::{BTreeSet, HashMap};

/// The parameters of one function as its head wrote them.
#[derive(Clone, Debug)]
pub(crate) struct Signature {
    pub name: String,
    pub params: Vec<String>,
    /// The default of each parameter that has one.
    pub defaults: Vec<Option<Expr>>,
}

/// A named argument until its call is resolved: `__named("name", value)`.
const NAMED: &str = "__named";
/// A `lambda` until what takes it is resolved: `__lambda([params], body)`.
const LAMBDA: &str = "__lambda";

pub(crate) const FLOOR_DIV_FN: &str = "__py_floordiv";
pub(crate) const STEP_FN: &str = "__py_step";
pub(crate) const DEL_FN: &str = "__py_del";
pub(crate) const DICT_FN: &str = "__py_dict";
pub(crate) const UNIQUE_FN: &str = "__py_unique";
const RANGE_FN: &str = "__py_range";
const ENUMERATE_FN: &str = "__py_enumerate";
const LIST_FN: &str = "__py_list";
const COPY_FN: &str = "__py_copy";
const UPDATE_FN: &str = "__py_update";
const RFIND_FN: &str = "__py_rfind";
const CLEAR_FN: &str = "__py_clear";

/// The helper functions, in Ahsare. Each is added to a program that calls it; none calls
/// another. They are written with what every engine runs.
const PRELUDE: &str = r#"
fn __py_floordiv(a, b):
    q = a / b
    if type(q) == "Float":
        return float(floor(q))
    if a % b != 0 and (a < 0) != (b < 0):
        return q - 1
    return q

fn __py_range(a, b, s):
    if s == 0:
        raise "range() needs a step other than 0"
    out = []
    i = a
    while (s > 0 and i < b) or (s < 0 and i > b):
        out.push(i)
        i += s
    return out

fn __py_enumerate(xs, start):
    return [[p[0] + start, p[1]] for p in enumerate(xs)]

fn __py_list(x):
    t = type(x)
    if t == "String":
        return x.chars
    if t == "Map":
        return x.keys
    return [v for v in x]

fn __py_unique(xs):
    out = []
    for v in __py_list(xs):
        if not (v in out):
            out.push(v)
    return out

fn __py_dict(pairs):
    m = {}
    for p in pairs:
        m[p[0]] = p[1]
    return m

fn __py_del(c, k):
    if type(c) == "Map":
        c.remove(k)
    else:
        c.pop(k)

fn __py_copy(x):
    if type(x) == "Map":
        m = {}
        for k, v in x:
            m[k] = v
        return m
    return [v for v in x]

fn __py_update(m, other):
    for k, v in other:
        m[k] = v

fn __py_rfind(s, part):
    n = len(part)
    i = len(s) - n
    while i >= 0:
        if s.slice(i, i + n) == part:
            return i
        i -= 1
    return -1

fn __py_clear(c):
    if type(c) == "Map":
        for k in c.keys():
            c.remove(k)
    else:
        while len(c) > 0:
            c.pop()

fn __py_step(xs, a, b, s):
    if s == 0:
        raise "A slice needs a step other than 0"
    text = type(xs) == "String"
    part = xs
    if a != () or b != ():
        if s < 0:
            raise "A slice with a start or an end and a negative step is not supported: reverse first (`xs[::-1]`), then slice"
        part = xs.slice(a, b)
    step = s
    if s < 0:
        part = reversed(part)
        step = -s
    out = []
    i = 0
    n = len(part)
    while i < n:
        out.push(part[i])
        i += step
    if text:
        return "".join(out)
    return out
"#;

/// Helpers that call another helper.
const PRELUDE_NEEDS: [(&str, &str); 1] = [(UNIQUE_FN, LIST_FN)];

pub(crate) fn named(name: String, value: Expr, line: usize) -> Expr {
    Expr::Call {
        name: NAMED.to_string(),
        args: vec![Expr::StrLit(name, line), value],
        line,
    }
}

pub(crate) fn lambda(params: Vec<Expr>, body: Expr, line: usize) -> Expr {
    Expr::Call {
        name: LAMBDA.to_string(),
        args: vec![Expr::ListLit(params, line), body],
        line,
    }
}

/// Whether a default value is one that means the same wherever it is written out: a call
/// that leaves the argument out gets a copy of it.
pub(crate) fn is_plain_default(e: &Expr) -> bool {
    match e {
        Expr::IntLit(..)
        | Expr::FloatLit(..)
        | Expr::BoolLit(..)
        | Expr::StrLit(..)
        | Expr::UnitLit(..) => true,
        Expr::Unary {
            op: UnaryOp::Neg,
            expr,
            ..
        } => matches!(**expr, Expr::IntLit(..) | Expr::FloatLit(..)),
        Expr::ListLit(items, _) => items.iter().all(is_plain_default),
        Expr::MapLit(pairs, _) => pairs
            .iter()
            .all(|(k, v)| matches!(k, Expr::StrLit(..)) && is_plain_default(v)),
        _ => false,
    }
}

fn as_named(e: &Expr) -> Option<(&str, &Expr)> {
    match e {
        Expr::Call { name, args, .. } if name == NAMED => match args.as_slice() {
            [Expr::StrLit(key, _), value] => Some((key.as_str(), value)),
            _ => None,
        },
        _ => None,
    }
}

fn as_lambda(e: &Expr) -> Option<(Vec<&str>, &Expr)> {
    match e {
        Expr::Call { name, args, .. } if name == LAMBDA => match args.as_slice() {
            [Expr::ListLit(params, _), body] => Some((
                params
                    .iter()
                    .filter_map(|p| match p {
                        Expr::Var(n, _) => Some(n.as_str()),
                        _ => None,
                    })
                    .collect(),
                body,
            )),
            _ => None,
        },
        _ => None,
    }
}

/// `xs.sort(key=.., reverse=..)` as `xs = sorted(xs, key=.., reverse=..)`: the place that
/// is assigned and the value. A plain `xs.sort()` is the method it always was.
pub(crate) fn as_assignment(stmt: &Expr) -> Option<(Expr, Expr)> {
    let Expr::MethodCall {
        target,
        method,
        args,
        line,
    } = stmt
    else {
        return None;
    };
    // `xs.extend(ys)`: `xs = xs + ys`. The caller has made sure the program declares no
    // method of that name.
    if method == "extend" && args.len() == 1 && as_named(&args[0]).is_none() {
        return Some((
            (**target).clone(),
            Expr::Binary {
                op: BinOp::Add,
                left: target.clone(),
                right: Box::new(list_of(args[0].clone(), *line)),
                line: *line,
            },
        ));
    }
    if method != "sort" || args.is_empty() || !args.iter().all(|a| as_named(a).is_some()) {
        return None;
    }
    let mut call_args = vec![(**target).clone()];
    call_args.extend(args.iter().cloned());
    Some((
        (**target).clone(),
        Expr::Call {
            name: "sorted".to_string(),
            args: call_args,
            line: *line,
        },
    ))
}

fn call(name: &str, args: Vec<Expr>, line: usize) -> Expr {
    Expr::Call {
        name: name.to_string(),
        args,
        line,
    }
}

fn var(name: &str, line: usize) -> Expr {
    Expr::Var(name.to_string(), line)
}

fn parse_error<T>(line: usize, msg: String) -> Result<T, LangError> {
    Err(LangError::ParseError { line, msg })
}

struct Rewriter<'a> {
    user: HashMap<&'a str, &'a Signature>,
    fresh: usize,
}

impl Rewriter<'_> {
    fn fresh(&mut self) -> String {
        self.fresh += 1;
        format!("__h{}", self.fresh)
    }

    /// `f` applied to one element: the expression and the name the element has in it.
    /// `f` is a `lambda` of one parameter, a function's name, `str.lower`, or a bound
    /// method such as `counts.get`.
    fn applied(&mut self, f: &Expr, line: usize) -> Result<(Expr, String), LangError> {
        if let Some((params, body)) = as_lambda(f) {
            return match params.as_slice() {
                [one] => Ok((body.clone(), one.to_string())),
                _ => parse_error(
                    line,
                    format!(
                        "This `lambda` takes {} values where one element is given: write `lambda x: ..` and take the parts with `x[0]`, `x[1]`",
                        params.len()
                    ),
                ),
            };
        }
        let x = self.fresh();
        let element = var(&x, line);
        let applied = match f {
            Expr::Var(name, _) => call(name, vec![element], line),
            // `str.lower`, `str.upper`, `str.strip`: the method of each element.
            Expr::FieldAccess { target, field, .. } if matches!(&**target, Expr::Var(n, _) if n == "str") => {
                Expr::MethodCall {
                    target: Box::new(element),
                    method: if field == "strip" { "trim" } else { field }.to_string(),
                    args: Vec::new(),
                    line,
                }
            }
            // `counts.get`, `seen.contains`: a method of one value, asked for each element.
            Expr::FieldAccess { target, field, .. } => Expr::MethodCall {
                target: target.clone(),
                method: field.clone(),
                args: if field == "get" {
                    vec![element, Expr::UnitLit(line)]
                } else {
                    vec![element]
                },
                line,
            },
            _ => {
                return parse_error(
                    line,
                    "A function is given here by its name or as `lambda x: ..`".to_string(),
                )
            }
        };
        Ok((applied, x))
    }

    /// `[[key(x), x] for x in list]` in the order of the keys: equal keys keep their order.
    fn by(&mut self, key: &Expr, list: Expr, line: usize) -> Result<Expr, LangError> {
        let (applied, x) = self.applied(key, line)?;
        Ok(call(
            crate::stdlib::BY_FN,
            vec![Expr::ListComp {
                item: Box::new(Expr::ListLit(vec![applied, var(&x, line)], line)),
                vars: vec![x],
                iter: Box::new(list),
                cond: None,
                line,
            }],
            line,
        ))
    }

    fn sorted(
        &mut self,
        list: Expr,
        key: Option<&Expr>,
        reverse: Option<&Expr>,
        line: usize,
    ) -> Result<Expr, LangError> {
        let forward = |me: &mut Self, list: Expr| match key {
            None => Ok(call("sorted", vec![list], line)),
            Some(key) => me.by(key, list, line),
        };
        // Largest first, with equal keys in their first order: sort what is turned round,
        // then turn the result round.
        let backward = |me: &mut Self, list: Expr| -> Result<Expr, LangError> {
            let sorted = match key {
                None => call("sorted", vec![list], line),
                Some(key) => me.by(key, call("reversed", vec![list_of(list, line)], line), line)?,
            };
            Ok(call("reversed", vec![sorted], line))
        };
        match reverse {
            None | Some(Expr::BoolLit(false, _)) => forward(self, list),
            Some(Expr::BoolLit(true, _)) => backward(self, list),
            Some(flag) => Ok(Expr::Cond {
                cond: Box::new(flag.clone()),
                then_expr: Box::new(backward(self, list.clone())?),
                else_expr: Box::new(forward(self, list)?),
                line,
            }),
        }
    }

    /// Resolves the named arguments and the defaults of a call of the program's own function.
    fn bind(sig: &Signature, args: &mut Vec<Expr>, line: usize) -> Result<(), LangError> {
        let has_named = args.iter().any(|a| as_named(a).is_some());
        if !has_named && args.len() >= sig.params.len() {
            return Ok(());
        }
        let shown = || {
            sig.params
                .iter()
                .zip(&sig.defaults)
                .map(|(p, d)| {
                    if d.is_some() {
                        format!("{p} = ..")
                    } else {
                        p.clone()
                    }
                })
                .collect::<Vec<_>>()
                .join(", ")
        };
        let mut slots: Vec<Option<Expr>> = vec![None; sig.params.len()];
        let mut next = 0;
        let written = args.clone();
        for arg in args.drain(..) {
            match as_named(&arg) {
                None => {
                    if next >= slots.len() {
                        return parse_error(
                            line,
                            format!(
                                "Function `{}` takes {} argument(s): `{}({})`",
                                sig.name,
                                slots.len(),
                                sig.name,
                                shown()
                            ),
                        );
                    }
                    if has_named && slots[next..].iter().any(Option::is_some) {
                        return parse_error(
                            line,
                            format!(
                                "In the call of `{}` an argument without a name follows a named one: put the named arguments last",
                                sig.name
                            ),
                        );
                    }
                    slots[next] = Some(arg);
                    next += 1;
                }
                Some((key, value)) => {
                    let Some(at) = sig.params.iter().position(|p| p == key) else {
                        return parse_error(
                            line,
                            format!(
                                "Function `{}` has no parameter `{key}`: `{}({})`",
                                sig.name,
                                sig.name,
                                shown()
                            ),
                        );
                    };
                    if slots[at].is_some() {
                        return parse_error(
                            line,
                            format!("The call of `{}` gives `{key}` twice", sig.name),
                        );
                    }
                    slots[at] = Some(value.clone());
                }
            }
        }
        for (at, slot) in slots.into_iter().enumerate() {
            match slot.or_else(|| sig.defaults[at].clone()) {
                Some(value) => args.push(value),
                // Too few arguments with no name among them: the checker's own message.
                None if !has_named => {
                    *args = written;
                    return Ok(());
                }
                None => {
                    return parse_error(
                        line,
                        format!(
                            "The call of `{}` gives no `{}`: `{}({})`",
                            sig.name,
                            sig.params[at],
                            sig.name,
                            shown()
                        ),
                    )
                }
            }
        }
        Ok(())
    }

    fn rewrite(&mut self, e: &mut Expr) -> Result<(), LangError> {
        match e {
            Expr::Call { name, .. } if name == NAMED || name == LAMBDA => Ok(()),
            Expr::Call { name, args, line } => {
                let line = *line;
                if let Some(sig) = self.user.get(name.as_str()) {
                    return Self::bind(sig, args, line);
                }
                let named: Vec<(String, Expr)> = args
                    .iter()
                    .filter_map(|a| as_named(a).map(|(k, v)| (k.to_string(), v.clone())))
                    .collect();
                let pos: Vec<Expr> = args
                    .iter()
                    .filter(|a| as_named(a).is_none())
                    .cloned()
                    .collect();
                let get = |key: &str| named.iter().find(|(k, _)| k == key).map(|(_, v)| v);
                let only = |keys: &[&str]| named.iter().all(|(k, _)| keys.contains(&k.as_str()));
                let replacement = match (name.as_str(), pos.as_slice()) {
                    ("sorted", [list]) if !named.is_empty() && only(&["key", "reverse"]) => {
                        Some(self.sorted(list.clone(), get("key"), get("reverse"), line)?)
                    }
                    ("min", [list]) if get("key").is_some() && only(&["key"]) => {
                        let sorted = self.by(get("key").unwrap_or(list), list.clone(), line)?;
                        Some(Expr::Index {
                            target: Box::new(sorted),
                            index: Box::new(Expr::IntLit(0, line)),
                            line,
                        })
                    }
                    // The first of the largest: the last of what is sorted turned round.
                    ("max", [list]) if get("key").is_some() && only(&["key"]) => {
                        let turned = call("reversed", vec![list_of(list.clone(), line)], line);
                        let sorted = self.by(get("key").unwrap_or(list), turned, line)?;
                        Some(Expr::Index {
                            target: Box::new(sorted),
                            index: Box::new(Expr::IntLit(-1, line)),
                            line,
                        })
                    }
                    ("map", [f, list]) if named.is_empty() => {
                        let (applied, x) = self.applied(f, line)?;
                        Some(Expr::ListComp {
                            item: Box::new(applied),
                            vars: vec![x],
                            iter: Box::new(list.clone()),
                            cond: None,
                            line,
                        })
                    }
                    ("filter", [f, list]) if named.is_empty() => {
                        let (applied, x) = self.applied(f, line)?;
                        Some(Expr::ListComp {
                            item: Box::new(var(&x, line)),
                            vars: vec![x],
                            iter: Box::new(list.clone()),
                            cond: Some(Box::new(applied)),
                            line,
                        })
                    }
                    ("range", [end]) if named.is_empty() => Some(Expr::Range {
                        start: Box::new(Expr::IntLit(0, line)),
                        end: Box::new(end.clone()),
                        line,
                    }),
                    ("range", [start, end]) if named.is_empty() => Some(Expr::Range {
                        start: Box::new(start.clone()),
                        end: Box::new(end.clone()),
                        line,
                    }),
                    ("range", [start, end, step]) if named.is_empty() => Some(call(
                        RANGE_FN,
                        vec![start.clone(), end.clone(), step.clone()],
                        line,
                    )),
                    ("enumerate", [list, start]) if named.is_empty() => {
                        Some(call(ENUMERATE_FN, vec![list.clone(), start.clone()], line))
                    }
                    ("enumerate", [list]) if get("start").is_some() && only(&["start"]) => {
                        let start = get("start").cloned().unwrap_or(Expr::IntLit(0, line));
                        Some(call(ENUMERATE_FN, vec![list.clone(), start], line))
                    }
                    ("isinstance", [value, kinds]) if named.is_empty() => {
                        Some(is_instance(value, kinds, line)?)
                    }
                    ("list" | "tuple", [value]) if named.is_empty() => {
                        Some(list_of(value.clone(), line))
                    }
                    ("list" | "tuple" | "set", []) if named.is_empty() => {
                        Some(Expr::ListLit(Vec::new(), line))
                    }
                    ("set", [value]) if named.is_empty() => {
                        Some(call(UNIQUE_FN, vec![value.clone()], line))
                    }
                    // `dict()`, `dict(a=1, b=2)`.
                    ("dict", []) => Some(Expr::MapLit(
                        named
                            .iter()
                            .map(|(k, v)| (Expr::StrLit(k.clone(), line), v.clone()))
                            .collect(),
                        line,
                    )),
                    ("bool", [value]) if named.is_empty() => Some(Expr::Unary {
                        op: UnaryOp::Not,
                        expr: Box::new(Expr::Unary {
                            op: UnaryOp::Not,
                            expr: Box::new(value.clone()),
                            line,
                        }),
                        line,
                    }),
                    _ => None,
                };
                if let Some(new) = replacement {
                    *e = new;
                    return Ok(());
                }
                if let Some((key, _)) = named.first() {
                    return parse_error(line, format!("`{name}` takes no argument named `{key}`"));
                }
                Ok(())
            }
            Expr::MethodCall {
                target,
                method,
                args,
                line,
            } => {
                let line = *line;
                let own = self.user.contains_key(method.as_str());
                if let Some((key, _)) = args.iter().find_map(as_named) {
                    return parse_error(
                        line,
                        format!("`.{method}()` takes no argument named `{key}`"),
                    );
                }
                match (method.as_str(), args.len()) {
                    // `m.get(key)`: the empty value when the key is missing.
                    ("get", 1) if !own => args.push(Expr::UnitLit(line)),
                    ("strip", 0) if !own => *method = "trim".to_string(),
                    ("copy", 0) if !own => {
                        *e = call(COPY_FN, vec![(**target).clone()], line);
                    }
                    ("update", 1) if !own => {
                        *e = call(UPDATE_FN, vec![(**target).clone(), args[0].clone()], line);
                    }
                    ("rfind", 1) if !own => {
                        *e = call(RFIND_FN, vec![(**target).clone(), args[0].clone()], line);
                    }
                    ("clear", 0) if !own => {
                        *e = call(CLEAR_FN, vec![(**target).clone()], line);
                    }
                    _ => {}
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }
}

/// `list(x)` for a value that may be a list already: what is certainly one stays as it is.
fn list_of(value: Expr, line: usize) -> Expr {
    let certain = match &value {
        Expr::ListLit(..) | Expr::ListComp { .. } | Expr::Range { .. } => true,
        Expr::Call { name, .. } => {
            matches!(
                name.as_str(),
                "sorted" | "reversed" | "zip" | "enumerate" | LIST_FN | RANGE_FN | ENUMERATE_FN
            ) || name == crate::stdlib::BY_FN
        }
        Expr::MethodCall { method, .. } => {
            matches!(method.as_str(), "keys" | "values" | "items" | "split")
        }
        _ => false,
    };
    if certain {
        value
    } else {
        call(LIST_FN, vec![value], line)
    }
}

/// `isinstance(x, int)`, `isinstance(x, (int, float))`.
fn is_instance(value: &Expr, kinds: &Expr, line: usize) -> Result<Expr, LangError> {
    let one = |kind: &Expr| -> Result<Expr, LangError> {
        let name = match kind {
            Expr::Var(k, _) => match k.as_str() {
                "int" => "Int",
                "float" => "Float",
                "str" => "String",
                "bool" => "Bool",
                "list" | "tuple" => "List",
                "dict" => "Map",
                _ => "",
            },
            _ => "",
        };
        if name.is_empty() {
            return parse_error(
                line,
                "`isinstance` knows `int`, `float`, `str`, `bool`, `list`, `tuple` and `dict`; `type(x)` gives a value's type as text".to_string(),
            );
        }
        Ok(Expr::Binary {
            op: BinOp::Eq,
            left: Box::new(call("type", vec![value.clone()], line)),
            right: Box::new(Expr::StrLit(name.to_string(), line)),
            line,
        })
    };
    match kinds {
        Expr::ListLit(items, _) if !items.is_empty() => {
            let mut test = one(&items[0])?;
            for kind in &items[1..] {
                test = Expr::Binary {
                    op: BinOp::Or,
                    left: Box::new(test),
                    right: Box::new(one(kind)?),
                    line,
                };
            }
            Ok(test)
        }
        kind => one(kind),
    }
}

/// The helper functions of [`PRELUDE`] named in `wanted`.
fn prelude(wanted: &BTreeSet<String>) -> Result<Vec<FnDecl>, LangError> {
    let mut tokens = crate::lexer::lex_plain(PRELUDE)?;
    // Line 0: a helper is not a line of the program, and a report shows none of its names.
    for t in &mut tokens {
        t.line = 0;
    }
    let program = crate::parser::parse_raw(&tokens)?;
    Ok(program
        .functions
        .into_iter()
        .filter(|f| wanted.contains(&f.name))
        .collect())
}

/// Runs over a parsed program: resolves named arguments and defaults, turns the calls this
/// file knows into what the language has, and adds the helper functions that are used.
pub(crate) fn finish(program: &mut Program, sigs: &[Signature]) -> Result<(), LangError> {
    let mut user: HashMap<&str, &Signature> = HashMap::new();
    for sig in sigs {
        // Two functions of one name (a method of two models): neither is resolved by name.
        user.entry(sig.name.as_str()).or_insert(sig);
    }
    let mut rewriter = Rewriter { user, fresh: 0 };
    let mut failed: Option<LangError> = None;
    crate::desugar::walk_program_exprs(program, &mut |e| {
        if failed.is_none() {
            if let Err(err) = rewriter.rewrite(e) {
                failed = Some(err);
            }
        }
    });
    if let Some(err) = failed {
        return Err(err);
    }
    let mut wanted: BTreeSet<String> = BTreeSet::new();
    let mut stray: Option<LangError> = None;
    crate::desugar::walk_program_exprs(program, &mut |e| {
        let Expr::Call { name, line, .. } = e else {
            return;
        };
        if name.starts_with("__py_") {
            wanted.insert(name.clone());
        } else if name == LAMBDA && stray.is_none() {
            stray = Some(LangError::ParseError {
                line: *line,
                msg: "A `lambda` stands where a built-in takes a function: `sorted(xs, key=lambda x: ..)`, `min`, `max`, `map(lambda x: .., xs)`, `filter`. Anywhere else, write a function with `def` and call it by its name".into(),
            });
        } else if name == NAMED && stray.is_none() {
            stray = Some(LangError::ParseError {
                line: *line,
                msg: "A named argument (`name=value`) stands in the call of one of the program's own functions".into(),
            });
        }
    });
    if let Some(err) = stray {
        return Err(err);
    }
    if wanted.is_empty() {
        return Ok(());
    }
    for (helper, needs) in PRELUDE_NEEDS {
        if wanted.contains(helper) {
            wanted.insert(needs.to_string());
        }
    }
    // A program that declares a function of a helper's name keeps its own.
    for f in &program.functions {
        wanted.remove(&f.name);
    }
    program.functions.extend(prelude(&wanted)?);
    Ok(())
}
