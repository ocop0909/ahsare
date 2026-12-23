//! `ahsare why`: where a line of output, or the error a program stopped with, came from
//! (docs/DESIGN_V73.md).
//!
//! The program is run once more with a note taken at every statement of it: which names the
//! statement read, what it gave a name, which condition it stood under. The notes form a
//! graph; the answer is the part of it that leads to the line asked about, one row for each
//! source line, with the values it had.

use crate::ast::*;
use crate::pyrt::WHY_FN;
use crate::value::Value;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// Notes one run may take.
const MOST: usize = 3_000_000;
/// Rows of an answer that was not asked for whole.
const ROWS: usize = 16;
/// Characters of a value.
const WIDE: usize = 48;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// A statement begins; what it reads.
    At,
    /// The condition of an `if` or `while` is about to be asked.
    Asked,
    /// The statement gave the name a value.
    Gave,
    /// The statement changed what the name holds.
    Changed,
    /// A function begins.
    Enter,
    /// A parameter has its value.
    Param,
    /// The function gives a value back.
    Back,
    /// The statement is over: what it printed is known.
    Over,
    /// `raise`.
    Raise,
    /// How deep the calls are, to come back to it in a handler.
    Depth,
    /// A handler begins.
    Caught,
}

struct Site {
    kind: Kind,
    line: usize,
    name: String,
    reads: Vec<String>,
    /// The site of the condition the statement stands under.
    under: Option<usize>,
}

struct Note {
    site: u32,
    shown: Option<String>,
    from: Vec<u32>,
    under: Option<u32>,
    /// Files read, commands run.
    outside: Vec<String>,
}

#[derive(Default)]
struct Frame {
    /// What gave each name its value last, and the object it holds.
    names: HashMap<String, (u32, Option<usize>)>,
    asked: HashMap<usize, u32>,
    now: Option<u32>,
}

#[derive(Default)]
struct State {
    sites: Vec<Site>,
    notes: Vec<Note>,
    frames: Vec<Frame>,
    /// What changed an object last, by where it is kept (one object under many names).
    changed: HashMap<usize, u32>,
    /// Objects seen, so that no other takes their place in memory.
    held: Vec<Value>,
    /// The first and last line of output of each printing statement.
    printed: Vec<(usize, usize, u32)>,
    raised: Option<u32>,
    full: bool,
}

thread_local! {
    static ON: Cell<bool> = const { Cell::new(false) };
    static STATE: RefCell<State> = RefCell::new(State::default());
}

/// Whether the program is run to be asked about.
pub(crate) fn on() -> bool {
    ON.with(Cell::get)
}

pub(crate) fn begin() {
    ON.with(|o| o.set(true));
    STATE.with(|s| *s.borrow_mut() = State::default());
}

pub(crate) fn end() {
    ON.with(|o| o.set(false));
}

// ---- the notes in the program ----

struct Marker {
    sites: Vec<Site>,
    fresh: usize,
}

fn note(site: usize, value: Expr) -> Expr {
    Expr::Call {
        name: WHY_FN.to_string(),
        args: vec![Expr::IntLit(site as i64, 0), value],
        line: 0,
    }
}

fn say(site: usize, value: Expr, line: usize) -> Stmt {
    Stmt::Expr {
        expr: note(site, value),
        line,
    }
}

fn var(name: &str) -> Expr {
    Expr::Var(name.to_string(), 0)
}

fn reads(exprs: &[&Expr]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for e in exprs {
        crate::desugar::walk_expr(&mut (*e).clone(), &mut |e| {
            if let Expr::Var(n, _) = e {
                if !out.contains(n) {
                    out.push(n.clone());
                }
            }
        });
    }
    out
}

/// The name whose object a line on its own may change: `xs.append(v)`, `__py_set_add(s, v)`.
fn changes(e: &Expr) -> Option<String> {
    match e {
        Expr::MethodCall { target, .. } => crate::effects::place_root(target).map(str::to_string),
        Expr::Call { name, args, .. } if name == "__show" => changes(args.first()?),
        Expr::Call { name, args, .. } if name.starts_with("__py_") => {
            crate::effects::place_root(args.first()?).map(str::to_string)
        }
        _ => None,
    }
}

impl Marker {
    fn site(
        &mut self,
        kind: Kind,
        line: usize,
        name: &str,
        reads: Vec<String>,
        under: Option<usize>,
    ) -> usize {
        self.sites.push(Site {
            kind,
            line,
            name: name.to_string(),
            reads,
            under,
        });
        self.sites.len() - 1
    }

    fn at(&mut self, out: &mut Vec<Stmt>, line: usize, exprs: &[&Expr], under: Option<usize>) {
        let site = self.site(Kind::At, line, "", reads(exprs), under);
        out.push(say(site, Expr::UnitLit(0), line));
    }

    fn block(&mut self, body: Vec<Stmt>, under: Option<usize>) -> Vec<Stmt> {
        let mut out = Vec::with_capacity(body.len() * 3);
        let mut under = under;
        for s in body {
            // `if x: continue`: what follows runs only when `x` did not hold.
            let leaves = matches!(&s, Stmt::If { then_body, else_body, .. }
            if else_body.is_empty()
                && matches!(
                    then_body.last(),
                    Some(
                        Stmt::Continue { .. }
                            | Stmt::Break { .. }
                            | Stmt::Return { .. }
                            | Stmt::Raise { .. }
                    )
                ));
            let first = self.sites.len();
            self.stmt(s, under, &mut out);
            if leaves {
                under = Some(first);
            }
        }
        out
    }

    fn gave(&mut self, out: &mut Vec<Stmt>, kind: Kind, line: usize, name: &str) {
        let site = self.site(kind, line, name, Vec::new(), None);
        out.push(say(site, var(name), line));
    }

    fn stmt(&mut self, s: Stmt, under: Option<usize>, out: &mut Vec<Stmt>) {
        match s {
            Stmt::Let {
                ref name,
                ref value,
                line,
                ..
            }
            | Stmt::Assign {
                ref name,
                ref value,
                line,
            } => {
                let name = name.clone();
                self.at(out, line, &[value], under);
                out.push(s);
                self.gave(out, Kind::Gave, line, &name);
            }
            Stmt::CompoundAssign {
                ref name,
                ref value,
                line,
                ..
            } => {
                let name = name.clone();
                self.at(out, line, &[value, &var(&name)], under);
                out.push(s);
                self.gave(out, Kind::Gave, line, &name);
            }
            Stmt::IndexAssign {
                ref target,
                ref index,
                ref value,
                line,
                ..
            } => {
                let root = crate::effects::place_root(target).map(str::to_string);
                self.at(out, line, &[target, index, value], under);
                out.push(s);
                if let Some(root) = root {
                    self.gave(out, Kind::Changed, line, &root);
                }
            }
            Stmt::FieldAssign {
                ref target,
                ref value,
                line,
                ..
            } => {
                let root = crate::effects::place_root(target).map(str::to_string);
                self.at(out, line, &[target, value], under);
                out.push(s);
                if let Some(root) = root {
                    self.gave(out, Kind::Changed, line, &root);
                }
            }
            Stmt::If {
                cond,
                then_body,
                else_body,
                line,
            } => {
                let asked = self.site(Kind::Asked, line, "", reads(&[&cond]), under);
                out.push(say(asked, Expr::UnitLit(0), line));
                out.push(Stmt::If {
                    then_body: self.block(then_body, Some(asked)),
                    else_body: self.block(else_body, Some(asked)),
                    cond,
                    line,
                });
            }
            Stmt::While { cond, body, line } => {
                let asked = self.site(Kind::Asked, line, "", reads(&[&cond]), under);
                out.push(say(asked, Expr::UnitLit(0), line));
                let mut inner = vec![say(asked, Expr::UnitLit(0), line)];
                inner.extend(self.block(body, Some(asked)));
                out.push(Stmt::While {
                    cond,
                    body: inner,
                    line,
                });
            }
            Stmt::For {
                var: name,
                iter,
                body,
                line,
            } => {
                self.at(out, line, &[&iter], under);
                let mut inner = Vec::new();
                self.at(&mut inner, line, &[&iter], under);
                self.gave(&mut inner, Kind::Gave, line, &name);
                inner.extend(self.block(body, under));
                out.push(Stmt::For {
                    var: name,
                    iter,
                    body: inner,
                    line,
                });
            }
            Stmt::Return { value, line } => {
                let value = value.unwrap_or(Expr::UnitLit(line));
                self.at(out, line, &[&value], under);
                self.fresh += 1;
                let held = format!("__why_{}", self.fresh);
                out.push(Stmt::Let {
                    name: held.clone(),
                    ty: None,
                    value,
                    line,
                });
                self.gave(out, Kind::Back, line, &held);
                out.push(Stmt::Return {
                    value: Some(var(&held)),
                    line,
                });
            }
            Stmt::Expr { ref expr, line } => {
                self.at(out, line, &[expr], under);
                let root = changes(expr);
                out.push(s);
                if let Some(root) = root {
                    self.gave(out, Kind::Changed, line, &root);
                }
                let over = self.site(Kind::Over, line, "", Vec::new(), None);
                out.push(say(over, Expr::UnitLit(0), line));
            }
            Stmt::Raise { value, line } => {
                let site = self.site(Kind::Raise, line, "", reads(&[&value]), under);
                out.push(say(site, Expr::UnitLit(0), line));
                out.push(Stmt::Raise { value, line });
            }
            Stmt::Try {
                body,
                err_name,
                handler,
                recover_only,
                line,
            } => {
                self.fresh += 1;
                let depth = format!("__why_{}", self.fresh);
                let site = self.site(Kind::Depth, line, "", Vec::new(), None);
                out.push(Stmt::Let {
                    name: depth.clone(),
                    ty: None,
                    value: note(site, Expr::UnitLit(0)),
                    line,
                });
                let caught = self.site(
                    Kind::Caught,
                    line,
                    err_name.as_deref().unwrap_or(""),
                    Vec::new(),
                    under,
                );
                let mut inner = vec![say(caught, var(&depth), line)];
                inner.extend(self.block(handler, under));
                out.push(Stmt::Try {
                    body: self.block(body, under),
                    err_name,
                    handler: inner,
                    recover_only,
                    line,
                });
            }
            Stmt::Break { .. } | Stmt::Continue { .. } => out.push(s),
        }
    }
}

/// Puts the notes into a program that was read and checked.
pub(crate) fn mark(program: &mut Program) {
    let mut m = Marker {
        sites: Vec::new(),
        fresh: 0,
    };
    let globals: BTreeSet<String> = program.globals.iter().map(|g| g.name.clone()).collect();
    for f in &mut program.functions {
        // Line 0: the library and the helpers of the language.
        let made = f.name.starts_with("__") && !f.name.starts_with("__py_c_");
        if f.line == 0 || made {
            continue;
        }
        let body = m.block(std::mem::take(&mut f.body), None);
        let enter = m.site(Kind::Enter, f.line, &f.name, Vec::new(), None);
        let mut all = vec![say(enter, Expr::UnitLit(0), f.line)];
        for p in &f.params {
            let site = m.site(Kind::Param, f.line, &p.name, Vec::new(), None);
            all.push(say(site, var(&p.name), f.line));
        }
        all.extend(body);
        let back = m.site(Kind::Back, f.line, "", Vec::new(), None);
        all.push(say(back, Expr::UnitLit(0), f.line));
        all.push(Stmt::Return {
            value: Some(Expr::UnitLit(0)),
            line: f.line,
        });
        f.body = all;
    }
    let mut out = Vec::new();
    for g in &globals {
        // A declared global has its first value before any statement runs.
        let line = program
            .globals
            .iter()
            .find(|x| x.name == *g)
            .map_or(0, |x| x.line);
        let from = program
            .globals
            .iter()
            .find(|x| x.name == *g)
            .map(|x| reads(&[&x.init]))
            .unwrap_or_default();
        let site = m.site(Kind::At, line, "", from, None);
        out.push(say(site, Expr::UnitLit(0), line));
        m.gave(&mut out, Kind::Gave, line, g);
    }
    out.extend(m.block(std::mem::take(&mut program.top_stmts), None));
    program.top_stmts = out;
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        s.sites = m.sites;
        s.frames = vec![Frame::default()];
    });
}

// ---- while it runs ----

fn brief(v: &Value) -> String {
    let mut out = String::new();
    if crate::dict::python_rules_running() {
        crate::pyrt::python_text(v, true, &mut out);
    } else {
        out = crate::stdlib::brief(v);
    }
    if out.chars().count() > WIDE {
        out = out.chars().take(WIDE - 1).chain(['…']).collect();
    }
    out
}

impl State {
    fn origins(&self, reads: &[String]) -> Vec<u32> {
        let mut out = Vec::new();
        for r in reads {
            let found = self
                .frames
                .last()
                .and_then(|f| f.names.get(r))
                .or_else(|| self.frames.first().and_then(|f| f.names.get(r)));
            if let Some(&(note, at)) = found {
                out.push(note);
                if let Some(&changed) = at.and_then(|a| self.changed.get(&a)) {
                    if changed != note {
                        out.push(changed);
                    }
                }
            }
        }
        out
    }

    fn add(&mut self, site: usize, from: Vec<u32>) -> u32 {
        let under = self.sites[site]
            .under
            .and_then(|u| self.frames.last().and_then(|f| f.asked.get(&u)).copied());
        self.notes.push(Note {
            site: site as u32,
            shown: None,
            from,
            under,
            outside: Vec::new(),
        });
        if self.notes.len() >= MOST {
            self.full = true;
        }
        (self.notes.len() - 1) as u32
    }

    fn address(&mut self, v: &Value) -> Option<usize> {
        // Only by Python's rules can two names hold one object.
        if !crate::dict::python_rules_running() {
            return None;
        }
        let at = match v {
            Value::List(l) => l.address(),
            other => crate::value::address(other)?,
        };
        if self.held.len() < 1_000_000 {
            self.held.push(v.clone());
        }
        Some(at)
    }

    fn take(&mut self, site: usize, value: &Value, lines: usize) -> Value {
        let Some(kind) = self.sites.get(site).map(|s| s.kind) else {
            return Value::Unit;
        };
        if self.full {
            return Value::Unit;
        }
        match kind {
            Kind::At | Kind::Asked | Kind::Raise => {
                let reads = std::mem::take(&mut self.sites[site].reads);
                let from = self.origins(&reads);
                self.sites[site].reads = reads;
                let n = self.add(site, from);
                if kind == Kind::Raise {
                    self.raised = Some(n);
                }
                // Lines printed so far, for the statement that prints next.
                self.notes[n as usize].outside.clear();
                if let Some(f) = self.frames.last_mut() {
                    f.now = Some(n);
                    if kind == Kind::Asked {
                        f.asked.insert(site, n);
                    }
                }
                self.printed.push((lines, lines, n));
            }
            Kind::Gave | Kind::Changed => {
                let at = self.address(value);
                let name = self.sites[site].name.clone();
                let Some(n) = self.frames.last().and_then(|f| f.now) else {
                    return Value::Unit;
                };
                self.notes[n as usize].shown = Some(format!("{name} = {}", brief(value)));
                let deep = self.frames.len() - 1;
                if kind == Kind::Changed {
                    if let Some(at) = at {
                        self.changed.insert(at, n);
                    }
                    // A name of the script changed in a function stays the script's.
                    let own = self.frames[deep].names.contains_key(&name);
                    let f = if own { deep } else { 0 };
                    self.frames[f].names.insert(name, (n, at));
                } else {
                    self.frames[deep].names.insert(name, (n, at));
                }
            }
            Kind::Enter => {
                let caller = self.frames.last().and_then(|f| f.now);
                self.frames.push(Frame {
                    now: caller,
                    ..Frame::default()
                });
            }
            Kind::Param => {
                let at = self.address(value);
                let name = self.sites[site].name.clone();
                let from = self.frames.last().and_then(|f| f.now).into_iter().collect();
                let n = self.add(site, from);
                self.notes[n as usize].shown = Some(format!("{name} = {}", brief(value)));
                if let Some(f) = self.frames.last_mut() {
                    f.names.insert(name, (n, at));
                }
            }
            Kind::Back => {
                let given = self.sites[site].name.is_empty();
                let n = self.frames.last().and_then(|f| f.now);
                if self.frames.len() > 1 {
                    self.frames.pop();
                }
                if let (Some(n), false) = (n, given) {
                    self.notes[n as usize].shown = Some(format!("gives {}", brief(value)));
                    if let Some(c) = self.frames.last().and_then(|f| f.now) {
                        if c != n {
                            self.notes[c as usize].from.push(n);
                        }
                    }
                }
            }
            Kind::Over => {
                if let Some(n) = self.frames.last().and_then(|f| f.now) {
                    // The statement's own beginning is the last one with its note.
                    if let Some(p) = self
                        .printed
                        .iter_mut()
                        .rev()
                        .take(100_000)
                        .find(|p| p.2 == n)
                    {
                        p.1 = lines;
                    }
                }
            }
            Kind::Depth => return Value::Int(self.frames.len() as i64),
            Kind::Caught => {
                if let Value::Int(d) = value {
                    self.frames.truncate((*d).max(1) as usize);
                }
                let from = self.raised.take().into_iter().collect();
                let n = self.add(site, from);
                let name = self.sites[site].name.clone();
                if let Some(f) = self.frames.last_mut() {
                    f.now = Some(n);
                    if !name.is_empty() {
                        f.names.insert(name, (n, None));
                    }
                }
            }
        }
        Value::Unit
    }
}

/// The call the notes make: the number of the place, and a value.
pub(crate) fn take(args: &[Value], lines: usize) -> Value {
    let Some(Value::Int(site)) = args.first() else {
        return Value::Unit;
    };
    let value = args.get(1).cloned().unwrap_or(Value::Unit);
    STATE.with(|s| s.borrow_mut().take(*site as usize, &value, lines))
}

/// The program asked something outside itself (`tape.rs`): it stands with the statement.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn outside(text: &str) {
    if !on() {
        return;
    }
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        let Some(n) = s.frames.last().and_then(|f| f.now) else {
            return;
        };
        let o = &mut s.notes[n as usize].outside;
        if o.len() < 5 && !o.iter().any(|t| t == text) {
            o.push(text.to_string());
        }
    });
}

// ---- the answer ----

/// What is asked about.
pub enum About<'a> {
    /// The last line of output that holds the text; the last line for an empty one.
    Text(&'a str),
    /// The error the program stopped with.
    Error,
}

struct Row {
    text: String,
    under: Vec<Row>,
}

struct Teller<'a> {
    s: &'a State,
    lines: Vec<&'a str>,
}

/// A row still to be written: where it hangs, and the notes it stands for.
struct Open {
    path: Vec<usize>,
    notes: BTreeSet<u32>,
}

impl Teller<'_> {
    fn code(&self, line: usize) -> String {
        let text = self
            .lines
            .get(line.wrapping_sub(1))
            .map_or("", |l| l.trim());
        cut(text, 90)
    }

    fn site(&self, n: u32) -> &Site {
        &self.s.sites[self.s.notes[n as usize].site as usize]
    }

    /// Everything that led to the note, by source place.
    fn all_before(&self, first: u32) -> HashMap<u32, BTreeSet<u32>> {
        let mut out: HashMap<u32, BTreeSet<u32>> = HashMap::new();
        let mut todo = vec![first];
        while let Some(n) = todo.pop() {
            let note = &self.s.notes[n as usize];
            if out.entry(note.site).or_default().insert(n) {
                todo.extend(&note.from);
                todo.extend(note.under);
            }
        }
        out
    }

    /// A note nobody would look for: a name the language made, the object of a method.
    fn hidden(&self, n: u32) -> bool {
        let site = self.site(n);
        site.line == 0
            || self.s.notes[n as usize]
                .shown
                .as_deref()
                .is_some_and(|s| s.starts_with("__"))
            || site.kind == Kind::Asked
            || (site.kind == Kind::Param && matches!(site.name.as_str(), "self" | "cls"))
    }

    /// The notes `from`, hidden ones replaced by what they came from: one set for each
    /// source place, the latest first.
    fn places(&self, from: BTreeSet<u32>) -> Vec<BTreeSet<u32>> {
        let mut by: BTreeMap<usize, BTreeSet<u32>> = BTreeMap::new();
        let mut todo: Vec<u32> = from.into_iter().collect();
        let mut seen: BTreeSet<u32> = todo.iter().copied().collect();
        while let Some(n) = todo.pop() {
            if self.hidden(n) {
                for &f in &self.s.notes[n as usize].from {
                    if seen.insert(f) {
                        todo.push(f);
                    }
                }
            } else {
                by.entry(self.s.notes[n as usize].site as usize)
                    .or_default()
                    .insert(n);
            }
        }
        let mut all: Vec<BTreeSet<u32>> = by.into_values().collect();
        all.sort_by_key(|g| std::cmp::Reverse(g.last().copied()));
        all
    }

    fn values(&self, all: &BTreeSet<u32>) -> String {
        let shown: Vec<&str> = all
            .iter()
            .filter_map(|n| self.s.notes[*n as usize].shown.as_deref())
            .collect();
        let Some(last) = shown.last() else {
            return String::new();
        };
        let n = shown.len();
        if n == 1 {
            return format!("   -> {last}");
        }
        let value = |s: &str| {
            let v = s.split_once(" = ").map_or(s, |(_, v)| v);
            cut(v.strip_prefix("gives ").unwrap_or(v), 20)
        };
        // Long values say little one after the other.
        if shown.iter().any(|s| value(s).ends_with('…')) {
            return format!("   -> {last}   (the last of {n})");
        }
        let some: Vec<String> = if n <= 5 {
            shown.iter().map(|s| value(s)).collect()
        } else {
            let mut some: Vec<String> = shown[..2].iter().map(|s| value(s)).collect();
            some.push("…".into());
            some.extend(shown[n - 2..].iter().map(|s| value(s)));
            some
        };
        format!("   -> {last}   ({n} times: {})", some.join(", "))
    }

    /// The conditions the notes stood under, nearest first, each with how often it let the
    /// program through; and what they read.
    fn conditions(
        &self,
        all: &BTreeSet<u32>,
        told: &mut BTreeSet<usize>,
        from: &mut BTreeSet<u32>,
    ) -> Vec<String> {
        let mut out = Vec::new();
        let line = all.first().map_or(0, |n| self.site(*n).line);
        let mut under: BTreeSet<u32> = all
            .iter()
            .filter_map(|n| self.s.notes[*n as usize].under)
            .collect();
        while let Some(&u) = under.first() {
            let asked = self.s.notes[u as usize].site as usize;
            let site = &self.s.sites[asked];
            // A `for` the language turned into a `while` is not a condition of the program.
            let text = self.code(site.line);
            if site.line != line && !text.starts_with("for ") && told.insert(asked) {
                let total = self
                    .s
                    .notes
                    .iter()
                    .filter(|n| n.site as usize == asked)
                    .count();
                let times = if total > under.len() {
                    format!("   ({} of {total} times)", under.len())
                } else {
                    String::new()
                };
                out.push(format!("because of line {}: {text}{times}", site.line));
                for n in &under {
                    from.extend(self.s.notes[*n as usize].from.iter());
                }
            }
            under = under
                .iter()
                .filter_map(|n| self.s.notes[*n as usize].under)
                .collect();
        }
        out
    }

    /// The rows: what is nearest to the question first, so that a long answer is cut where
    /// it matters least.
    fn tell(&self, first: u32, most: usize) -> (Vec<Row>, bool) {
        let mut top: Vec<Row> = Vec::new();
        let mut told: BTreeSet<usize> = BTreeSet::new();
        let before = self.all_before(first);
        let mut rows = 0;
        let mut queue = std::collections::VecDeque::from([Open {
            path: Vec::new(),
            notes: BTreeSet::from([first]),
        }]);
        while let Some(open) = queue.pop_front() {
            let Some(&one) = open.notes.first() else {
                continue;
            };
            let place = self.s.notes[one as usize].site as usize;
            if told.contains(&place) {
                continue;
            }
            if rows >= most {
                return (top, true);
            }
            told.insert(place);
            rows += 1;
            let all = before.get(&(place as u32)).cloned().unwrap_or_default();
            let mut from: BTreeSet<u32> = all
                .iter()
                .flat_map(|n| self.s.notes[*n as usize].from.iter().copied())
                .filter(|f| self.s.notes[*f as usize].site as usize != place)
                .collect();
            let site = self.site(one);
            let head = match site.kind {
                Kind::Param => format!(
                    "line {}: given to `{}`",
                    site.line,
                    self.function_of(site.line)
                ),
                _ => format!("line {}: {}", site.line, self.code(site.line)),
            };
            let mut row = Row {
                text: format!("{head}{}", self.values(&all)),
                under: Vec::new(),
            };
            for text in self.conditions(&all, &mut told, &mut from) {
                rows += 1;
                row.under.push(Row {
                    text,
                    under: Vec::new(),
                });
            }
            let outside: BTreeSet<&String> = all
                .iter()
                .flat_map(|n| &self.s.notes[*n as usize].outside)
                .collect();
            for o in outside.into_iter().take(3) {
                rows += 1;
                row.under.push(Row {
                    text: format!("from outside: {o}"),
                    under: Vec::new(),
                });
            }
            let mut list = &mut top;
            for at in &open.path {
                list = &mut list[*at].under;
            }
            list.push(row);
            let mut path = open.path.clone();
            path.push(list.len() - 1);
            for notes in self.places(from) {
                queue.push_back(Open {
                    path: path.clone(),
                    notes,
                });
            }
        }
        (top, false)
    }

    fn function_of(&self, line: usize) -> String {
        self.s
            .sites
            .iter()
            .find(|x| x.kind == Kind::Enter && x.line == line)
            .map(|x| {
                // `__py_c_Cart_add`: the method `add` of `Cart`.
                x.name
                    .strip_prefix("__py_c_")
                    .map_or(x.name.clone(), |m| m.replacen('_', ".", 1))
            })
            .unwrap_or_default()
    }
}

fn cut(text: &str, most: usize) -> String {
    if text.chars().count() <= most {
        return text.to_string();
    }
    text.chars().take(most - 1).chain(['…']).collect()
}

fn write(rows: &[Row], depth: usize, out: &mut String) {
    for r in rows {
        out.push_str(&" ".repeat(depth));
        out.push_str(&r.text);
        out.push('\n');
        write(&r.under, depth + 1, out);
    }
}

/// The answer, for a run that just ended on this thread; `Err` says why there is none.
pub(crate) fn answer(
    about: About<'_>,
    source: &str,
    printed: &[String],
    all: bool,
) -> Result<String, String> {
    STATE.with(|s| {
        let s = s.borrow();
        let (head, note) = match about {
            About::Error => (
                None,
                s.frames
                    .last()
                    .and_then(|f| f.now)
                    .ok_or("the program stopped before its first statement")?,
            ),
            About::Text(text) => {
                let at = printed
                    .iter()
                    .rposition(|l| l.contains(text))
                    .ok_or_else(|| {
                        if printed.is_empty() {
                            "the program printed nothing".to_string()
                        } else {
                            format!("no line of the output holds {text:?}")
                        }
                    })?;
                // The innermost statement that printed it: the last to begin before it.
                let note = s
                    .printed
                    .iter()
                    .filter(|(a, b, _)| *a <= at && at < *b)
                    .map(|p| p.2)
                    .next_back()
                    .ok_or("what printed that line is not known")?;
                (Some(printed[at].clone()), note)
            }
        };
        let t = Teller {
            s: &s,
            lines: source.lines().collect(),
        };
        let mut out = String::new();
        if let Some(head) = head {
            out.push_str(&format!("{}\n", cut(&head, 200)));
        }
        let (rows, more) = t.tell(note, if all { usize::MAX } else { ROWS });
        write(&rows, 1, &mut out);
        if more {
            out.push_str("(the nearest; `--all` shows the rest)\n");
        }
        if s.full {
            out.push_str("The run was too long to note all of it: what came later is missing.\n");
        }
        Ok(out)
    })
}
