//! `defaultdict` and `Counter` (docs/DESIGN_V30.md, docs/DESIGN_V97.md), read as plain maps.
//!
//! `d = defaultdict(list)` is `d = {}`, and the default comes in where the program reaches
//! for a key: before a line that changes `d[k]` (`d[k] += 1`, `d[k].append(x)`) or reads it,
//! `if not d.contains(k): d[k] = []` puts the default in, as Python does. A read that may
//! not happen (`k in d and d[k]`) is `d.setdefault(k, [])` where it stands. A `Counter` is a
//! map of counts: `Counter(xs)` counts, a read of a missing key is `0` and puts nothing in,
//! `most_common`, `update`, `total` and `elements` are helpers.
//!
//! That needs the map to be known by its name. One that goes elsewhere (into a function, a
//! list, out of a `return`) carries its default with it instead: `__py_ddict({}, [])`, and a
//! read of a key in a program with such a map asks for it (`__py_dget`).

use crate::ast::*;
use crate::habit_lift::Classes;
use std::collections::{BTreeMap, BTreeSet};

/// What a key a map has not gives.
#[derive(Clone)]
struct Made {
    value: Expr,
    counter: bool,
    /// The value is a `defaultdict` itself.
    inner: Option<Box<Made>>,
}

/// What each name or field given a `defaultdict` or a `Counter` defaults to, in one function.
#[derive(Clone, Default)]
struct Kinds {
    of: BTreeMap<String, Made>,
    /// Maps that carry their default: every read of a key asks for it.
    carried: bool,
}

impl Kinds {
    fn made(&self, target: &Expr) -> Option<&Made> {
        match target {
            Expr::Var(n, _) => self.of.get(n),
            Expr::FieldAccess { field, .. } => self.of.get(&format!(".{field}")),
            Expr::Index { target, .. } => self.made(target)?.inner.as_deref(),
            _ => None,
        }
    }
}

/// The names of the program that mean something else than `collections` has.
struct Names<'a> {
    own: &'a BTreeSet<String>,
    classes: &'a Classes,
    python: bool,
    /// Maps carry their default with them.
    carried: bool,
}

impl Names<'_> {
    fn is(&self, name: &str, what: &str) -> bool {
        name == what && !self.own.contains(name)
    }

    /// What `defaultdict(..)` or `Counter(..)` gives for a missing key.
    fn made(&self, e: &Expr) -> Option<Made> {
        let factory = match e {
            Expr::Call { name, .. } if self.is(name, "Counter") => {
                return Some(Made {
                    value: Expr::IntLit(0, 0),
                    counter: true,
                    inner: None,
                })
            }
            Expr::Call { name, args, line } if self.is(name, "defaultdict") => {
                default_of(args.first()?, *line)?
            }
            // `defaultdict(lambda: x)` reads as a record with the field `lambda`.
            Expr::ModelInit { name, fields, .. } if self.is(name, "defaultdict") => {
                match fields.as_slice() {
                    [(field, body)] if field == "lambda" => body.clone(),
                    _ => return None,
                }
            }
            _ => return None,
        };
        let inner = self.made(&factory).map(Box::new);
        let mut value = factory;
        crate::desugar::walk_expr(&mut value, &mut |x| self.plain(x));
        Some(Made {
            value,
            counter: false,
            inner,
        })
    }

    /// `defaultdict(..)` and `Counter(..)` as the maps they are.
    fn plain(&self, e: &mut Expr) {
        let line = match e {
            Expr::Call { line, .. } | Expr::ModelInit { line, .. } => *line,
            _ => return,
        };
        let made = match self.carried {
            true => self.made(e).filter(|m| !m.counter),
            false => None,
        };
        match e {
            Expr::ModelInit { name, .. } if self.is(name, "defaultdict") => {
                *e = Expr::MapLit(Vec::new(), line);
            }
            // `defaultdict(int, {"a": 1})` starts from the map given.
            Expr::Call { name, args, .. } if self.is(name, "defaultdict") => {
                *e = match args.get(1) {
                    Some(start) => start.clone(),
                    None => Expr::MapLit(Vec::new(), line),
                };
            }
            Expr::Call { name, args, .. } if self.is(name, "Counter") => {
                *e = match args.first() {
                    Some(xs) => call("__py_counter", vec![xs.clone()], line),
                    None if self.python => call(
                        crate::pyrt::MARK_FN,
                        vec![
                            Expr::MapLit(Vec::new(), line),
                            Expr::StrLit("Counter".into(), line),
                        ],
                        line,
                    ),
                    None => Expr::MapLit(Vec::new(), line),
                };
            }
            _ => return,
        }
        if let Some(made) = made.filter(|m| self.fixed(&m.value)) {
            let start = std::mem::replace(e, Expr::UnitLit(line));
            *e = call(crate::pyrt::DDICT_FN, vec![start, made.value], line);
        }
    }

    /// Whether a default worked out once is the same each time: it can go with the map.
    fn fixed(&self, e: &Expr) -> bool {
        match e {
            Expr::IntLit(..)
            | Expr::FloatLit(..)
            | Expr::StrLit(..)
            | Expr::BoolLit(..)
            | Expr::UnitLit(..) => true,
            Expr::ListLit(items, _) => items.iter().all(|x| self.fixed(x)),
            Expr::MapLit(items, _) => items.iter().all(|(k, v)| self.fixed(k) && self.fixed(v)),
            Expr::Unary { expr, .. } => self.fixed(expr),
            Expr::Call { name, args, .. } => {
                (matches!(name.as_str(), "set" | "tuple" | "frozenset" | "Counter")
                    || name.starts_with("__py_") && name != "__py_out"
                    || name.starts_with("__pl_decimal_")
                    || self.classes.parents.contains_key(name))
                    && args.iter().all(|x| self.fixed(x))
            }
            _ => false,
        }
    }
}

fn call(name: &str, args: Vec<Expr>, line: usize) -> Expr {
    Expr::Call {
        name: name.to_string(),
        args,
        line,
    }
}

/// The names a function's lines give a value, each with the maps it is given.
#[derive(Default)]
struct Given {
    maps: BTreeMap<String, Made>,
    /// Given something else too, or two kinds of map.
    mixed: BTreeSet<String>,
}

impl Given {
    fn put(&mut self, place: String, made: Option<Made>) {
        match made {
            Some(m) if !self.mixed.contains(&place) => {
                match self.maps.get(&place) {
                    Some(have) if shape(&have.value) != shape(&m.value) => {
                        self.maps.remove(&place);
                        self.mixed.insert(place);
                    }
                    Some(_) => {}
                    None => {
                        self.maps.insert(place, m);
                    }
                };
            }
            _ => {
                self.maps.remove(&place);
                self.mixed.insert(place);
            }
        }
    }

    fn read(&mut self, stmts: &[Stmt], names: &Names, fields: &mut Given) {
        for s in stmts {
            match s {
                Stmt::Let { name, value, .. } | Stmt::Assign { name, value, .. } => {
                    self.put(name.clone(), names.made(value))
                }
                Stmt::FieldAssign {
                    field,
                    value,
                    op: None,
                    ..
                } => fields.put(format!(".{field}"), names.made(value)),
                Stmt::For { var, body, .. } => {
                    self.put(var.clone(), None);
                    self.read(body, names, fields);
                }
                Stmt::While { body, .. } => self.read(body, names, fields),
                Stmt::If {
                    then_body,
                    else_body,
                    ..
                } => {
                    self.read(then_body, names, fields);
                    self.read(else_body, names, fields);
                }
                Stmt::Try { body, handler, .. } => {
                    self.read(body, names, fields);
                    self.read(handler, names, fields);
                }
                _ => {}
            }
        }
    }
}

/// How many maps of these kinds are made, and how many a name takes right away. What makes
/// the values of another one (`defaultdict(lambda: defaultdict(int))`) is not counted.
fn makers(program: &mut Program, names: &Names) -> (usize, usize) {
    let (mut all, mut given) = (0usize, 0);
    crate::desugar::walk_program_exprs(program, &mut |e| {
        let Some(made) = names.made(e) else {
            return;
        };
        all += 1;
        // `defaultdict(Counter)` names it only.
        let written = |x: &Expr| match x {
            Expr::Call { args, .. } => !matches!(args.first(), Some(Expr::Var(..))),
            _ => true,
        };
        if made.inner.is_some() && written(e) {
            all = all.saturating_sub(1);
        }
    });
    crate::desugar::walk_program_stmts(program, &mut |s| {
        if let Stmt::Let { value, .. }
        | Stmt::Assign { value, .. }
        | Stmt::FieldAssign {
            value, op: None, ..
        } = s
        {
            given += usize::from(names.made(value).is_some());
        }
    });
    (all, given)
}

/// Whether one of the maps known by name in these lines goes elsewhere: a use that is no key,
/// no method, no loop over it and no built-in function that only reads it.
fn leaves(stmts: &[Stmt], kinds: &Kinds, takes: &dyn Fn(&str, usize) -> bool) -> bool {
    const READS: [&str; 14] = [
        "len",
        "sorted",
        "list",
        "dict",
        "sum",
        "max",
        "min",
        "any",
        "all",
        "str",
        "set",
        "tuple",
        "bool",
        "enumerate",
    ];
    let mut stmts = stmts.to_vec();
    let known = |e: &Expr| {
        matches!(
            e,
            Expr::Var(..) | Expr::FieldAccess { .. } | Expr::Index { .. }
        ) && kinds.made(e).is_some()
    };
    let (mut uses, mut fine) = (0usize, 0usize);
    crate::desugar::walk_stmts(&mut stmts, &mut |e| {
        uses += usize::from(known(e));
        match e {
            Expr::Index { target, .. } | Expr::MethodCall { target, .. } => {
                fine += usize::from(known(target));
            }
            Expr::ListComp { iter, .. } => fine += usize::from(known(iter)),
            Expr::Unary { expr, .. } => fine += usize::from(known(expr)),
            Expr::Call { name, args, .. }
                if READS.contains(&name.as_str())
                    || name.starts_with("__py_")
                    || name.starts_with("json_") =>
            {
                fine += args.iter().filter(|a| known(a)).count();
            }
            Expr::Call { name, args, .. } => {
                fine += args
                    .iter()
                    .enumerate()
                    .filter(|(n, a)| known(a) && takes(name, *n))
                    .count();
            }
            Expr::Print { args, .. } => fine += args.iter().filter(|a| known(a)).count(),
            _ => {}
        }
    });
    fn heads(stmts: &[Stmt], known: &dyn Fn(&Expr) -> bool) -> usize {
        stmts
            .iter()
            .map(|s| match s {
                Stmt::For { iter, body, .. } => usize::from(known(iter)) + heads(body, known),
                Stmt::While { cond, body, .. } => usize::from(known(cond)) + heads(body, known),
                Stmt::If {
                    cond,
                    then_body,
                    else_body,
                    ..
                } => usize::from(known(cond)) + heads(then_body, known) + heads(else_body, known),
                Stmt::Try { body, handler, .. } => heads(body, known) + heads(handler, known),
                Stmt::IndexAssign { target, .. } => usize::from(known(target)),
                _ => 0,
            })
            .sum()
    }
    fine += heads(&stmts, &known);
    uses > fine
}

pub(crate) fn default_maps(
    program: &mut Program,
    own: &BTreeSet<String>,
    classes: &Classes,
    python: bool,
) {
    let mut names = Names {
        own,
        classes,
        python,
        carried: false,
    };
    let (all, given) = makers(program, &names);
    if all == 0 {
        return;
    }
    let (top, kinds) = gather(program, &names);
    // A name that is given one of these maps and is not known by it, or a map that leaves.
    let takes = |name: &str, n: usize| {
        program
            .functions
            .iter()
            .zip(&kinds)
            .find(|(f, _)| f.name == name)
            .is_some_and(|(f, k)| f.params.get(n).is_some_and(|p| k.of.contains_key(&p.name)))
    };
    names.carried = python
        && (all > given
            || known_makers(program, &names, &top, &kinds) < given
            || leaves(&program.top_stmts, &top, &takes)
            || program
                .functions
                .iter()
                .zip(&kinds)
                .any(|(f, k)| leaves(&f.body, k, &takes)));
    let (top, kinds) = gather(program, &names);

    counter_methods(program, &names, &top, &kinds);
    crate::desugar::walk_program_exprs(program, &mut |e| names.plain(e));
    for (f, k) in program.functions.iter_mut().zip(&kinds) {
        fill(&mut f.body, k);
    }
    fill(&mut program.top_stmts, &top);
}

/// What each function and the lines outside of them know their maps by.
fn gather(program: &Program, names: &Names) -> (Kinds, Vec<Kinds>) {
    // The names of each function and the fields of the whole program first.
    let mut fields = Given::default();
    let mut top = Given::default();
    top.read(&program.top_stmts, names, &mut fields);
    for g in &program.globals {
        top.put(g.name.clone(), names.made(&g.init));
    }
    let mut each: Vec<Given> = Vec::with_capacity(program.functions.len());
    for f in &program.functions {
        let mut given = Given::default();
        for p in &f.params {
            given.put(p.name.clone(), None);
        }
        given.read(&f.body, names, &mut fields);
        each.push(given);
    }
    let mut top_kinds = Kinds {
        of: top.maps.clone(),
        carried: false,
    };
    top_kinds.of.extend(fields.maps.clone());
    let mut kinds: Vec<Kinds> = each
        .iter()
        .map(|g| {
            let mut of = top_kinds.of.clone();
            of.retain(|n, _| !g.mixed.contains(n));
            of.extend(g.maps.clone());
            Kinds { of, carried: false }
        })
        .collect();
    handed_on(program, &top_kinds, &mut kinds);
    top_kinds.carried = names.carried;
    kinds.iter_mut().for_each(|k| k.carried = names.carried);
    (top_kinds, kinds)
}

/// How many of the maps a name takes are known by that name afterwards.
fn known_makers(program: &Program, names: &Names, top: &Kinds, kinds: &[Kinds]) -> usize {
    fn count(stmts: &[Stmt], names: &Names, kinds: &Kinds) -> usize {
        stmts
            .iter()
            .map(|s| match s {
                Stmt::Let { name, value, .. } | Stmt::Assign { name, value, .. } => {
                    usize::from(names.made(value).is_some() && kinds.of.contains_key(name))
                }
                Stmt::FieldAssign {
                    field,
                    value,
                    op: None,
                    ..
                } => usize::from(
                    names.made(value).is_some() && kinds.of.contains_key(&format!(".{field}")),
                ),
                Stmt::For { body, .. } | Stmt::While { body, .. } => count(body, names, kinds),
                Stmt::If {
                    then_body,
                    else_body,
                    ..
                } => count(then_body, names, kinds) + count(else_body, names, kinds),
                Stmt::Try { body, handler, .. } => {
                    count(body, names, kinds) + count(handler, names, kinds)
                }
                _ => 0,
            })
            .sum()
    }
    count(&program.top_stmts, names, top)
        + program
            .functions
            .iter()
            .zip(kinds)
            .map(|(f, k)| count(&f.body, names, k))
            .sum::<usize>()
}

/// A function always given the same kind of map in one place knows it by its parameter:
/// `def add(groups, k)`, and what an inner function takes from the one around it.
fn handed_on(program: &Program, top: &Kinds, kinds: &mut [Kinds]) {
    let at: BTreeMap<&str, usize> = program
        .functions
        .iter()
        .enumerate()
        .map(|(i, f)| (f.name.as_str(), i))
        .collect();
    for _ in 0..4 {
        // What each parameter is given over all calls: a map, or something else.
        let mut told: BTreeMap<(usize, usize), Option<Made>> = BTreeMap::new();
        let mut named: BTreeSet<usize> = BTreeSet::new();
        let mut look = |body: &[Stmt], k: &Kinds| {
            let mut body = body.to_vec();
            crate::desugar::walk_stmts(&mut body, &mut |e| match e {
                Expr::Call { name, args, .. } => {
                    let Some(&i) = at.get(name.as_str()) else {
                        return;
                    };
                    for n in 0..program.functions[i].params.len() {
                        let made = args.get(n).and_then(|a| k.made(a)).cloned();
                        told.entry((i, n))
                            .and_modify(|have| {
                                let same = match (&*have, &made) {
                                    (Some(a), Some(b)) => {
                                        a.counter == b.counter && shape(&a.value) == shape(&b.value)
                                    }
                                    _ => false,
                                };
                                if !same {
                                    *have = None;
                                }
                            })
                            .or_insert(made);
                    }
                }
                // Handed about by its name, it may be called from anywhere.
                Expr::Var(n, _) => named.extend(at.get(n.as_str())),
                _ => {}
            });
        };
        look(&program.top_stmts, top);
        for (f, k) in program.functions.iter().zip(kinds.iter()) {
            look(&f.body, k);
        }
        let mut news = false;
        for ((i, n), made) in told {
            let f = &program.functions[i];
            let param = &f.params[n].name;
            // A method is reached through its objects too.
            let method = f.params.first().is_some_and(|p| p.name == "self");
            let (Some(made), false) = (made, method || named.contains(&i)) else {
                continue;
            };
            if !kinds[i].of.contains_key(param) && !assigned(&f.body, param) {
                kinds[i].of.insert(param.clone(), made);
                news = true;
            }
        }
        if !news {
            return;
        }
    }
}

fn assigned(stmts: &[Stmt], name: &str) -> bool {
    stmts.iter().any(|s| match s {
        Stmt::Let { name: n, .. } | Stmt::Assign { name: n, .. } => n == name,
        Stmt::For { var, body, .. } => var == name || assigned(body, name),
        Stmt::While { body, .. } => assigned(body, name),
        Stmt::If {
            then_body,
            else_body,
            ..
        } => assigned(then_body, name) || assigned(else_body, name),
        Stmt::Try { body, handler, .. } => assigned(body, name) || assigned(handler, name),
        _ => false,
    })
}

/// The methods of a `Counter`. Those no other value has are a `Counter`'s wherever it
/// stands: `Counter(xs).most_common(1)`.
fn counter_methods(program: &mut Program, names: &Names, top: &Kinds, kinds: &[Kinds]) {
    let read = |e: &mut Expr, k: &Kinds| {
        let Expr::MethodCall {
            target,
            method,
            args,
            line,
        } = e
        else {
            return;
        };
        let known = k.made(target).is_some_and(|m| m.counter)
            || names.made(target).is_some_and(|m| m.counter);
        let free = names.python && !names.classes.methods.contains_key(method.as_str());
        let helper = match method.as_str() {
            "most_common" if known || free => "__py_most_common",
            "subtract" if known || free => "__py_counter_subtract",
            "total" if known => "__py_counter_total",
            "elements" if known => "__py_counter_elements",
            "update" if known => "__py_counter_update",
            _ => return,
        };
        let mut all = vec![(**target).clone()];
        all.append(args);
        if helper == "__py_most_common" && all.len() == 1 {
            all.push(Expr::UnitLit(*line));
        }
        *e = call(helper, all, *line);
    };
    for m in &mut program.models {
        for d in m.fields.iter_mut().filter_map(|f| f.default.as_mut()) {
            crate::desugar::walk_expr(d, &mut |e| read(e, top));
        }
    }
    for (f, k) in program.functions.iter_mut().zip(kinds) {
        crate::desugar::walk_stmts(&mut f.body, &mut |e| read(e, k));
    }
    crate::desugar::walk_stmts(&mut program.top_stmts, &mut |e| read(e, top));
}

/// A read of a key where it may not be reached (`k in d and d[k]`) or stands once for each
/// round (`[d[k] for k in ks]`, the head of a `while`): the default goes in there and then.
fn read_in_place(e: &mut Expr, kinds: &Kinds) {
    crate::desugar::walk_expr(e, &mut |x| {
        let Expr::Index {
            target,
            index,
            line,
        } = x
        else {
            return;
        };
        let (t, k, line) = ((**target).clone(), (**index).clone(), *line);
        match kinds.made(target) {
            Some(m) if !m.counter => {
                *x = call("__py_setdefault", vec![t, k, m.value.clone()], line)
            }
            _ => {}
        }
    });
}

fn unsure_reads(e: &mut Expr, kinds: &Kinds) {
    crate::desugar::walk_expr(e, &mut |x| match x {
        Expr::Binary {
            op: BinOp::And | BinOp::Or,
            right,
            ..
        } => read_in_place(right, kinds),
        Expr::Cond {
            then_expr,
            else_expr,
            ..
        } => {
            read_in_place(then_expr, kinds);
            read_in_place(else_expr, kinds);
        }
        Expr::ListComp { item, cond, .. } => {
            read_in_place(item, kinds);
            if let Some(c) = cond {
                read_in_place(c, kinds);
            }
        }
        _ => {}
    });
}

/// `s["l"][0]` once `s["l"]` is read by `__py_dget`.
fn asked(e: &Expr) -> bool {
    match e {
        Expr::Call { name, .. } => name == "__py_dget",
        Expr::Index { target, index, .. } => asked(target) && steady(index),
        Expr::FieldAccess { target, .. } => asked(target),
        _ => false,
    }
}

/// In a program whose maps carry their defaults, a read of a key by a name nothing is known
/// about asks for it.
fn carried_reads(e: &mut Expr, kinds: &Kinds) {
    crate::desugar::walk_expr(e, &mut |x| {
        let Expr::Index {
            target,
            index,
            line,
        } = x
        else {
            return;
        };
        if kinds.made(target).is_none()
            && (steady(target) || asked(target))
            && !matches!(**index, Expr::IntLit(..))
        {
            *x = call(
                "__py_dget",
                vec![(**target).clone(), (**index).clone()],
                *line,
            );
        }
    });
}

/// `int` is `0`, `list` is `[]`, `lambda: x` is `x`, a function of the program is its call.
fn default_of(factory: &Expr, line: usize) -> Option<Expr> {
    if let Some((params, body)) = crate::habit_calls::lambda_parts(factory) {
        return params.is_empty().then_some(body);
    }
    let name = match factory {
        Expr::Var(n, _) => n.as_str(),
        Expr::Call { name, args, .. } if args.is_empty() => name.as_str(),
        _ => return None,
    };
    Some(match name {
        "int" => Expr::IntLit(0, line),
        "float" => Expr::FloatLit(0.0, line),
        "str" => Expr::StrLit(String::new(), line),
        "bool" => Expr::BoolLit(false, line),
        "list" | "deque" => Expr::ListLit(Vec::new(), line),
        "dict" => Expr::MapLit(Vec::new(), line),
        other => Expr::Call {
            name: other.to_string(),
            args: Vec::new(),
            line,
        },
    })
}

fn steady(e: &Expr) -> bool {
    match e {
        Expr::Var(..) | Expr::IntLit(..) | Expr::StrLit(..) | Expr::BoolLit(..) => true,
        Expr::Index { target, index, .. } => steady(target) && steady(index),
        Expr::FieldAccess { target, .. } => steady(target),
        Expr::Binary { left, right, .. } => steady(left) && steady(right),
        Expr::Unary { expr, .. } => steady(expr),
        Expr::ListLit(items, _) => items.iter().all(steady),
        _ => false,
    }
}

fn vars_in(e: &Expr, out: &mut BTreeSet<String>) {
    let mut e = e.clone();
    crate::desugar::walk_expr(&mut e, &mut |x| {
        if let Expr::Var(n, _) = x {
            out.insert(n.clone());
        }
    });
}

/// Puts the defaults in before each line that reaches for a key of such a map.
fn fill(stmts: &mut Vec<Stmt>, kinds: &Kinds) {
    let mut i = 0;
    while i < stmts.len() {
        match &mut stmts[i] {
            Stmt::If {
                then_body,
                else_body,
                ..
            } => {
                fill(then_body, kinds);
                fill(else_body, kinds);
            }
            Stmt::While { body, .. } | Stmt::For { body, .. } => fill(body, kinds),
            Stmt::Try { body, handler, .. } => {
                fill(body, kinds);
                fill(handler, kinds);
            }
            _ => {}
        }
        let line = stmts[i].line();
        // A key worked out by a call (`d[len(w)].append(w)`) is worked out once, before the
        // line, so that the default can be put in under it.
        let hoisted = hoist_keys(&mut stmts[i], kinds, line);
        let h = hoisted.len();
        for (k, s) in hoisted.into_iter().enumerate() {
            stmts.insert(i + k, s);
        }
        i += h;
        let in_loop_head = matches!(stmts[i], Stmt::While { .. });
        head(&mut stmts[i], &mut |e| {
            if in_loop_head {
                read_in_place(e, kinds);
            } else {
                unsure_reads(e, kinds);
            }
        });
        let mut ensure: Vec<(Expr, Expr, Expr)> = Vec::new();
        head(&mut stmts[i], &mut |e| {
            // Names a comprehension binds in this line: a key that reads one cannot be put in
            // before the line.
            let mut bound = BTreeSet::new();
            let mut probe = e.clone();
            crate::desugar::walk_expr(&mut probe, &mut |x| {
                if let Expr::ListComp { vars, .. } = x {
                    bound.extend(vars.iter().cloned());
                }
            });
            crate::desugar::walk_expr(e, &mut |x| {
                let Expr::Index {
                    target,
                    index,
                    line,
                } = x
                else {
                    return;
                };
                let Some(made) = kinds.made(target) else {
                    return;
                };
                let (counter, default) = (made.counter, &made.value);
                let mut names = BTreeSet::new();
                vars_in(index, &mut names);
                let local = names.iter().any(|n| bound.contains(n));
                // Python puts the default in on any read; a key worked out inside a
                // comprehension or a loop's condition only gets it.
                if counter || local || in_loop_head || !steady(index) || !steady(target) {
                    // A read: the default, and nothing put in.
                    *x = Expr::MethodCall {
                        target: target.clone(),
                        method: "get".into(),
                        args: vec![(**index).clone(), default.clone()],
                        line: *line,
                    };
                } else if !ensure
                    .iter()
                    .any(|(t, k, _)| same(t, target) && same(k, index))
                {
                    ensure.push(((**target).clone(), (**index).clone(), default.clone()));
                }
            });
        });
        // The place a line changes: `d[k] += 1`, `d[k] = d[k] + 1`, `d[k].append(x)`.
        for (target, index) in changed_key(&stmts[i]) {
            if let Some(made) = kinds.made(&target) {
                if steady(&index)
                    && steady(&target)
                    && !ensure
                        .iter()
                        .any(|(t, k, _)| same(t, &target) && same(k, &index))
                {
                    ensure.push((target, index, made.value.clone()));
                }
            }
        }
        let n = ensure.len();
        for (k, (target, index, default)) in ensure.into_iter().enumerate() {
            stmts.insert(
                i + k,
                Stmt::If {
                    cond: Expr::Unary {
                        op: UnaryOp::Not,
                        expr: Box::new(Expr::MethodCall {
                            target: Box::new(target.clone()),
                            method: "contains".into(),
                            args: vec![index.clone()],
                            line,
                        }),
                        line,
                    },
                    then_body: vec![Stmt::IndexAssign {
                        target,
                        index,
                        op: None,
                        value: default,
                        line,
                    }],
                    else_body: Vec::new(),
                    line,
                },
            );
        }
        i += n;
        if kinds.carried {
            head(&mut stmts[i], &mut |e| carried_reads(e, kinds));
        }
        i += 1;
    }
}

fn hoist_keys(s: &mut Stmt, kinds: &Kinds, line: usize) -> Vec<Stmt> {
    let mut out: Vec<Stmt> = Vec::new();
    if matches!(s, Stmt::While { .. }) {
        return out;
    }
    let take = |index: &mut Expr, out: &mut Vec<Stmt>| {
        let name = format!("__dk_{line}_{}", out.len());
        let value = std::mem::replace(index, Expr::Var(name.clone(), line));
        out.push(Stmt::Let {
            name,
            ty: None,
            value,
            line,
        });
    };
    // A key that is more than a name or a value written out is worked out once, into a
    // name of its own: the test for the key, the default put in and the change then read
    // that name (and a list such a loop changes can be machine code).
    let plain = |index: &Expr| {
        matches!(
            index,
            Expr::Var(..) | Expr::IntLit(..) | Expr::StrLit(..) | Expr::BoolLit(..)
        )
    };
    let wanted = |target: &Expr, index: &Expr| {
        kinds.made(target).is_some_and(|m| !m.counter)
            && !plain(index)
            && steady(target)
            && !has_comprehension(index)
    };
    match s {
        Stmt::IndexAssign {
            target,
            index,
            op: Some(_),
            ..
        } if wanted(target, index)
            || (kinds.made(target).is_some_and(|m| m.counter)
                && !plain(index)
                && steady(target)
                && !has_comprehension(index)) =>
        {
            take(index, &mut out)
        }
        Stmt::IndexAssign { target, .. } | Stmt::FieldAssign { target, .. } => {
            if let Expr::Index {
                target: t,
                index: k,
                ..
            } = target
            {
                if wanted(t, k) {
                    take(k, &mut out);
                }
            }
        }
        _ => {}
    }
    head(s, &mut |e| {
        if has_comprehension(e) {
            return;
        }
        crate::desugar::walk_expr(e, &mut |x| {
            if let Expr::MethodCall { target, .. } = x {
                if let Expr::Index {
                    target: t,
                    index: k,
                    ..
                } = &mut **target
                {
                    if wanted(t, k) {
                        take(k, &mut out);
                    }
                }
            }
        })
    });
    out
}

fn has_comprehension(e: &Expr) -> bool {
    let mut found = false;
    let mut probe = e.clone();
    crate::desugar::walk_expr(&mut probe, &mut |x| {
        found |= matches!(x, Expr::ListComp { .. });
    });
    found
}

/// The element a line changes with `op=`, or whose own element or field it sets.
fn changed_key(s: &Stmt) -> Vec<(Expr, Expr)> {
    let mut out = Vec::new();
    match s {
        Stmt::IndexAssign {
            target, index, op, ..
        } => {
            if let Expr::Index {
                target: t,
                index: k,
                ..
            } = target
            {
                out.push(((**t).clone(), (**k).clone()));
            }
            if op.is_some() {
                out.push((target.clone(), index.clone()));
            }
        }
        Stmt::FieldAssign {
            target:
                Expr::Index {
                    target: t,
                    index: k,
                    ..
                },
            ..
        } => out.push(((**t).clone(), (**k).clone())),
        _ => {}
    }
    out
}

fn same(a: &Expr, b: &Expr) -> bool {
    shape(a) == shape(b)
}

/// A key or place written out without its line numbers.
fn shape(e: &Expr) -> String {
    match e {
        Expr::Var(n, _) => n.clone(),
        Expr::IntLit(v, _) => v.to_string(),
        Expr::StrLit(v, _) => format!("{v:?}"),
        Expr::BoolLit(b, _) => b.to_string(),
        Expr::FieldAccess { target, field, .. } => format!("{}.{field}", shape(target)),
        Expr::Index { target, index, .. } => format!("{}[{}]", shape(target), shape(index)),
        Expr::Binary {
            op, left, right, ..
        } => format!("({} {op:?} {})", shape(left), shape(right)),
        Expr::Unary { op, expr, .. } => format!("({op:?} {})", shape(expr)),
        Expr::ListLit(items, _) => {
            format!(
                "[{}]",
                items.iter().map(shape).collect::<Vec<_>>().join(",")
            )
        }
        Expr::FloatLit(v, _) => format!("{v:?}"),
        Expr::UnitLit(_) => "None".into(),
        Expr::Call { name, args, .. } => format!(
            "{name}({})",
            args.iter().map(shape).collect::<Vec<_>>().join(",")
        ),
        Expr::MapLit(items, _) => format!(
            "{{{}}}",
            items
                .iter()
                .map(|(k, v)| format!("{}:{}", shape(k), shape(v)))
                .collect::<Vec<_>>()
                .join(",")
        ),
        _ => format!("?{e:p}"),
    }
}

/// The expressions a statement holds itself; the blocks under it are left out.
fn head(s: &mut Stmt, f: &mut dyn FnMut(&mut Expr)) {
    match s {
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
            // The element being set is no read; what it is set in, and the value, are.
            if let Expr::Index {
                target: t,
                index: k,
                ..
            } = target
            {
                f(t);
                f(k);
            } else {
                f(target);
            }
            f(index);
            f(value);
        }
        Stmt::FieldAssign { target, value, .. } => {
            if let Expr::Index {
                target: t,
                index: k,
                ..
            } = target
            {
                f(t);
                f(k);
            } else {
                f(target);
            }
            f(value);
        }
        Stmt::Expr { expr, .. } => f(expr),
        Stmt::Return { value: Some(v), .. } => f(v),
        Stmt::If { cond, .. } | Stmt::While { cond, .. } => f(cond),
        Stmt::For { iter, .. } => f(iter),
        _ => {}
    }
}
