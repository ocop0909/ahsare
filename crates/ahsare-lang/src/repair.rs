//! Puts what an uncaught error knows into words (docs/DESIGN_V11.md): after the message and
//! the source line come
//!
//! * `= here:` the names of the failing line, the loop variables around it and the
//!   parameters of its function, each with the value it held;
//! * `= called from line N:` one line per call that led there, with the values of that line;
//! * `= fix:` what to change, worked out from those values and from the program text: the
//!   closest key a map does have, the indexes a list does have, the function that ended
//!   without `return`.
//!
//! Nothing here runs unless an error has already stopped the program, so the program is parsed
//! a second time for the declarations the repair line quotes.

use crate::ast::{Expr, FnDecl, Program, Stmt};
use crate::fault::{Fault, FaultFrame, Role};
use crate::stdlib::type_name;
use crate::{LangError, Value};

/// Characters of one value before it is cut.
const VALUE_WIDTH: usize = 72;
/// Characters of a `here:` line before each name gets a line of its own.
const LINE_WIDTH: usize = 104;

// ----- values -------------------------------------------------------------------------------

/// `v` as a program would write it, cut after about `width` characters. A cut list or map
/// says how much is missing.
pub(crate) fn show(v: &Value, width: usize) -> String {
    if v.contains_secret() {
        return "<secret>".to_string();
    }
    let mut out = String::new();
    put(v, width, &mut out);
    out
}

fn put(v: &Value, width: usize, out: &mut String) {
    match v {
        Value::Str(s) => {
            let n = s.chars().count();
            if n > width.max(12) {
                let head: String = s.chars().take(width.max(12) - 4).collect();
                out.push_str(&format!("{head:?}"));
                out.pop();
                out.push_str(&format!("…\" ({n} characters)"));
            } else {
                out.push_str(&format!("{s:?}"));
            }
        }
        Value::Float(x) => {
            let text = x.to_string();
            let whole = !text.contains(['.', 'e', 'N', 'i']);
            out.push_str(&text);
            if whole {
                out.push_str(".0");
            }
        }
        Value::List(items) => {
            out.push('[');
            let start = out.chars().count();
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                if out.chars().count() - start > width {
                    out.push_str(&format!("… {} more", items.len() - i));
                    break;
                }
                put(&item, width / 2, out);
            }
            out.push(']');
            if items.len() > 3 {
                out.push_str(&format!(" (len {})", items.len()));
            }
        }
        Value::Map(map) => {
            out.push('{');
            let start = out.chars().count();
            for (i, (k, item)) in map.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                if out.chars().count() - start > width {
                    out.push_str(&format!("… {} more", map.len() - i));
                    break;
                }
                out.push_str(&format!("{k:?}: "));
                put(item, width / 2, out);
            }
            out.push('}');
            if map.len() > 3 {
                out.push_str(&format!(" ({} keys)", map.len()));
            }
        }
        Value::Model(record) => {
            out.push_str(record.name());
            out.push('(');
            let start = out.chars().count();
            for (i, (k, item)) in record.fields().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                if out.chars().count() - start > width {
                    out.push('…');
                    break;
                }
                out.push_str(&format!("{k}: "));
                put(item, width / 2, out);
            }
            out.push(')');
        }
        other => out.push_str(&other.to_string()),
    }
}

// ----- the program text ---------------------------------------------------------------------

fn last_line(stmts: &[Stmt]) -> usize {
    stmts
        .iter()
        .map(|s| {
            let nested = match s {
                Stmt::If {
                    then_body,
                    else_body,
                    ..
                } => last_line(then_body).max(last_line(else_body)),
                Stmt::While { body, .. } | Stmt::For { body, .. } => last_line(body),
                Stmt::Try { body, handler, .. } => last_line(body).max(last_line(handler)),
                _ => 0,
            };
            nested.max(s.line())
        })
        .max()
        .unwrap_or(0)
}

/// The function whose text holds `line`.
pub(crate) fn function_at(program: &Program, line: usize) -> Option<&FnDecl> {
    program
        .functions
        .iter()
        .filter(|f| !f.name.starts_with("__"))
        .filter(|f| f.line <= line && line <= last_line(&f.body).max(f.line))
        .max_by_key(|f| f.line)
}

/// Whether every way through `stmts` ends in `return value` or `raise`.
fn always_returns(stmts: &[Stmt]) -> bool {
    match stmts.last() {
        Some(Stmt::Return { value: Some(_), .. } | Stmt::Raise { .. }) => true,
        Some(Stmt::If {
            then_body,
            else_body,
            ..
        }) => always_returns(then_body) && always_returns(else_body),
        Some(Stmt::Try {
            body,
            handler,
            recover_only: false,
            ..
        }) => always_returns(body) && always_returns(handler),
        Some(Stmt::While {
            cond: Expr::BoolLit(true, _),
            body,
            ..
        }) => !has_break(body),
        _ => false,
    }
}

fn has_break(stmts: &[Stmt]) -> bool {
    stmts.iter().any(|s| match s {
        Stmt::Break { .. } => true,
        Stmt::If {
            then_body,
            else_body,
            ..
        } => has_break(then_body) || has_break(else_body),
        Stmt::Try { body, handler, .. } => has_break(body) || has_break(handler),
        _ => false,
    })
}

/// Whether some statement of `stmts` is `return value`.
pub(crate) fn returns_a_value(stmts: &[Stmt]) -> bool {
    stmts.iter().any(|s| match s {
        Stmt::Return { value: Some(_), .. } => true,
        Stmt::If {
            then_body,
            else_body,
            ..
        } => returns_a_value(then_body) || returns_a_value(else_body),
        Stmt::While { body, .. } | Stmt::For { body, .. } => returns_a_value(body),
        Stmt::Try { body, handler, .. } => returns_a_value(body) || returns_a_value(handler),
        _ => false,
    })
}

/// A function that can come to its end without `return value`: a call of it can give `()`.
pub(crate) fn can_end_without_value(f: &FnDecl) -> bool {
    !always_returns(&f.body)
}

/// The line where a body that does not always return can run out: its last statement.
pub(crate) fn runs_out_at(f: &FnDecl) -> usize {
    last_line(&f.body).max(f.line)
}

/// Every statement of the program with the function it is in.
fn each_stmt<'p>(program: &'p Program, f: &mut dyn FnMut(Option<&'p FnDecl>, &'p Stmt)) {
    fn go<'p>(
        owner: Option<&'p FnDecl>,
        stmts: &'p [Stmt],
        f: &mut dyn FnMut(Option<&'p FnDecl>, &'p Stmt),
    ) {
        for s in stmts {
            f(owner, s);
            match s {
                Stmt::If {
                    then_body,
                    else_body,
                    ..
                } => {
                    go(owner, then_body, f);
                    go(owner, else_body, f);
                }
                Stmt::While { body, .. } | Stmt::For { body, .. } => go(owner, body, f),
                Stmt::Try { body, handler, .. } => {
                    go(owner, body, f);
                    go(owner, handler, f);
                }
                _ => {}
            }
        }
    }
    for func in program
        .functions
        .iter()
        .filter(|f| !f.name.starts_with("__"))
    {
        go(Some(func), &func.body, f);
    }
    go(None, &program.top_stmts, f);
}

/// The user functions `stmt` calls itself (not the statements inside it).
fn calls_of(stmt: &Stmt) -> Vec<String> {
    let mut own = match stmt {
        Stmt::If { cond, line, .. } | Stmt::While { cond, line, .. } => vec![Stmt::Expr {
            expr: cond.clone(),
            line: *line,
        }],
        Stmt::For { iter, line, .. } => vec![Stmt::Expr {
            expr: iter.clone(),
            line: *line,
        }],
        Stmt::Try { .. } => Vec::new(),
        other => vec![other.clone()],
    };
    let mut names = Vec::new();
    crate::desugar::walk_stmts(&mut own, &mut |e| {
        if let Expr::Call { name, .. } = e {
            if !names.contains(name) {
                names.push(name.clone());
            }
        }
    });
    names
}

/// Edit distance between two short texts, counted in characters.
fn distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.iter().enumerate() {
        let mut diag = row[0];
        row[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let next = (diag + usize::from(ca != cb))
                .min(row[j] + 1)
                .min(row[j + 1] + 1);
            diag = row[j + 1];
            row[j + 1] = next;
        }
    }
    row[b.len()]
}

/// The candidate closest to `want`, with what sets the two apart, when one is close enough to
/// be a likely slip.
fn closest<'c>(want: &str, candidates: impl Iterator<Item = &'c str>) -> Option<(&'c str, String)> {
    let mut best: Option<(usize, &str, String)> = None;
    for c in candidates.filter(|c| *c != want).take(2000) {
        let (cost, why) = if c.to_lowercase() == want.to_lowercase() {
            (0, "differs only in upper and lower case".to_string())
        } else if c.trim() == want.trim() {
            (0, "differs only in spaces at the ends".to_string())
        } else if c.trim().to_lowercase() == want.trim().to_lowercase() {
            (0, "differs only in case and spaces".to_string())
        } else {
            let d = distance(c, want);
            let short = c.chars().count().min(want.chars().count());
            if d > 2 || d >= short {
                continue;
            }
            let plural = if d == 1 { "" } else { "s" };
            (d, format!("{d} character{plural} apart"))
        };
        if best.as_ref().is_none_or(|(b, _, _)| cost < *b) {
            best = Some((cost, c, why));
        }
    }
    best.map(|(_, c, why)| (c, why))
}

fn quoted_list<'a>(items: impl Iterator<Item = &'a str>, limit: usize, quote: bool) -> String {
    let all: Vec<&str> = items.collect();
    let mut out: Vec<String> = all
        .iter()
        .take(limit)
        .map(|k| {
            if quote {
                format!("{k:?}")
            } else {
                format!("`{k}`")
            }
        })
        .collect();
    if all.len() > limit {
        out.push(format!("… {} more", all.len() - limit));
    }
    out.join(", ")
}

// ----- one frame ----------------------------------------------------------------------------

/// The names of a frame in the order they are shown: as the line writes them, then loop
/// variables, then parameters the line does not name.
fn names<'f>(frame: &'f FaultFrame, func: Option<&FnDecl>, text: &str) -> Vec<(String, &'f Value)> {
    let mut on_line: Vec<(usize, String, &Value)> = Vec::new();
    let mut rest: Vec<(String, &Value)> = Vec::new();
    for v in &frame.here {
        match v.role {
            Role::OnLine => {
                // A name shown once is enough, and the variable of a comprehension on the
                // line (`for j in 0..lo` inside `all([..])`) holds nothing outside it.
                if on_line.iter().any(|(_, n, _)| *n == v.name)
                    || (matches!(v.value, Value::Unit) && in_comprehension(text, &v.name))
                {
                    continue;
                }
                let at = word_at(text, &v.name).unwrap_or(usize::MAX);
                on_line.push((at, v.name.clone(), &v.value));
            }
            Role::LoopVar => rest.push((v.name.clone(), &v.value)),
            Role::Param(i) => {
                if let Some(p) = func.and_then(|f| f.params.get(i)) {
                    rest.push((p.name.clone(), &v.value));
                }
            }
        }
    }
    on_line.sort_by_key(|(at, _, _)| *at);
    let mut out: Vec<(String, &Value)> = on_line.into_iter().map(|(_, n, v)| (n, v)).collect();
    for (name, val) in rest {
        // A name the line already shows.
        if out.iter().any(|(n, _)| *n == name) {
            continue;
        }
        out.push((name, val));
    }
    out
}

/// Whether `name` is bound by a `for` inside an expression of the line (a comprehension),
/// not by the line's own `for` statement.
fn in_comprehension(text: &str, name: &str) -> bool {
    let trimmed = text.trim_start();
    let own = trimmed
        .strip_prefix("for ")
        .or_else(|| trimmed.strip_prefix("için "))
        .is_some_and(|rest| rest.trim_start().starts_with(name));
    let pattern = format!("for {name} in");
    let found = text.matches(&pattern).count();
    found > usize::from(own)
}

/// Where `name` stands in `text` as a whole word.
fn word_at(text: &str, name: &str) -> Option<usize> {
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    let mut from = 0;
    while let Some(at) = text[from..].find(name) {
        let start = from + at;
        let end = start + name.len();
        let before = text[..start].chars().next_back().is_some_and(is_word);
        let after = text[end..].chars().next().is_some_and(is_word);
        if !before && !after {
            return Some(start);
        }
        from = end;
    }
    None
}

fn listed(names: &[(String, &Value)]) -> Vec<String> {
    names
        .iter()
        .map(|(n, v)| format!("{n} = {}", show(v, VALUE_WIDTH)))
        .collect()
}

/// `label` followed by the values, on one line when they fit; otherwise one value per line
/// under it.
fn value_lines(label: &str, shown: &[String], out: &mut Vec<String>) {
    let one = format!("{label}{}", shown.join(", "));
    if one.chars().count() <= LINE_WIDTH || shown.len() == 1 {
        out.push(one);
        return;
    }
    out.push(label.trim_end().to_string());
    for s in shown {
        out.push(format!("    {s}"));
    }
}

// ----- the repair line ----------------------------------------------------------------------

fn between<'a>(msg: &'a str, open: &str, close: &str) -> Option<&'a str> {
    let rest = &msg[msg.find(open)? + open.len()..];
    Some(&rest[..rest.find(close)?])
}

fn message_of(err: &LangError) -> Option<&str> {
    match err {
        LangError::RuntimeError(m) | LangError::Raised(m) => Some(m),
        _ => None,
    }
}

/// The names of the innermost frame that hold a value of the type the runtime calls `ty`.
fn of_type<'n>(names: &'n [(String, &Value)], ty: &str) -> Vec<&'n (String, &'n Value)> {
    names.iter().filter(|(_, v)| type_name(v) == ty).collect()
}

/// Why a name holds `()`: the function it was last set from can end without `return`.
fn unit_source(program: &Program, line: usize, name: Option<&str>) -> Option<String> {
    let here = function_at(program, line).map(|f| f.name.as_str());
    let mut found: Option<(usize, String)> = None;
    each_stmt(program, &mut |owner, s| {
        if owner.map(|f| f.name.as_str()) != here || s.line() > line {
            return;
        }
        let sets = match (s, name) {
            (Stmt::Let { name: n, .. } | Stmt::Assign { name: n, .. }, Some(want)) => n == want,
            (_, None) => s.line() == line,
            _ => false,
        };
        if !sets {
            return;
        }
        for callee in calls_of(s) {
            let Some(f) = program.functions.iter().find(|f| f.name == callee) else {
                continue;
            };
            if !can_end_without_value(f) {
                continue;
            }
            let how = if returns_a_value(&f.body) {
                format!(
                    "`{callee}` (line {}) can reach its end (line {}) without `return`",
                    f.line,
                    runs_out_at(f)
                )
            } else {
                format!("`{callee}` (line {}) has no `return value` at all", f.line)
            };
            let text = match name {
                Some(n) if s.line() != line => {
                    format!(
                        "`{n}` was set on line {} from `{callee}(…)`, and {how}",
                        s.line()
                    )
                }
                _ => how,
            };
            if found.as_ref().is_none_or(|(l, _)| *l <= s.line()) {
                found = Some((s.line(), text));
            }
        }
    });
    found.map(|(_, text)| {
        format!("{text}: a call that ends that way gives `()`. Add the missing `return value` there (a line that is only a value prints it, it does not return it)")
    })
}

/// What to change, from the message, the values and the program text. The flag says that the
/// generic `help` line of the message would now mislead and is left out.
fn recipe(
    err: &LangError,
    program: Option<&Program>,
    line: Option<usize>,
    here: &[(String, &Value)],
) -> Option<(String, bool)> {
    if let LangError::UnknownSymbol(sym) = err {
        return unknown_name(sym, program?, line).map(|t| (t, false));
    }
    let msg = message_of(err)?;
    let text_index = msg.starts_with("String index ");
    if let Some(rest) = msg
        .strip_prefix("List index ")
        .or_else(|| msg.strip_prefix("String index "))
    {
        let index: i64 = rest.split(' ').next()?.parse().ok()?;
        let len: i64 = between(msg, "(len=", ")")?.parse().ok()?;
        let list = here.iter().find(|(_, v)| match v {
            Value::List(l) => !text_index && l.len() as i64 == len,
            Value::Str(s) => text_index && s.chars().count() as i64 == len,
            _ => false,
        });
        let (kind, items) = match (text_index, len) {
            (true, 1) => ("the text", "character"),
            (true, _) => ("the text", "characters"),
            (false, 1) => ("the list", "item"),
            (false, _) => ("the list", "items"),
        };
        let what = list.map_or(kind.to_string(), |(n, _)| format!("`{n}`"));
        let who = here
            .iter()
            .find(|(_, v)| matches!(v, Value::Int(i) if *i == index))
            .map_or(format!("the index was {index}"), |(n, _)| {
                format!("`{n}` was {index}")
            });
        let text = if len == 0 {
            format!("{what} is empty here, so it has no index at all; {who}. Test `.len > 0` before the read, or write `value[i] else fallback`")
        } else if index == len {
            format!("{what} has {len} {items}, so its indexes are 0 to {} (`[-1]` is the last); {who}, one past the end. A loop over the indexes is `for i in 0..{}.len`, and the last one is `[{}]`", len - 1, list.map_or("xs", |(n, _)| n.as_str()), len - 1)
        } else {
            format!("{what} has {len} {items}, so its indexes are 0 to {} (or -1 to -{len} from the end); {who}", len - 1)
        };
        return Some((text, false));
    }
    if let Some(key) = msg
        .strip_prefix("Key `")
        .and_then(|r| r.strip_suffix("` not found in map"))
    {
        let map = here.iter().find_map(|(n, v)| match v {
            Value::Map(m) if !m.contains_key(key) => Some((n, m)),
            _ => None,
        });
        let Some((name, map)) = map else {
            return Some((format!("the map has no key {key:?}. Write `m[k] else fallback` or test `m.contains(k)` when a key may be missing"), false));
        };
        let mut text = if map.is_empty() {
            format!("`{name}` is an empty map here, so no key is found")
        } else {
            let keys = quoted_list(map.keys().map(|k| k.as_str()), 8, true);
            match closest(key, map.keys().map(|k| k.as_str())) {
                Some((c, why)) => format!(
                    "`{name}` has no key {key:?}, but it has {c:?} ({why}). Its keys: {keys}"
                ),
                None => format!("`{name}` has no key {key:?}. Its keys: {keys}"),
            }
        };
        text.push_str(&format!(". If a key may be missing, write `{name}[k] else fallback` or test `{name}.contains(k)` first"));
        return Some((text, false));
    }
    if msg.starts_with("Model `") && msg.contains("` has no field `") {
        let model = between(msg, "Model `", "`")?;
        let field = between(msg, "has no field `", "`")?;
        let decl = program?.models.iter().find(|m| m.name == model)?;
        let fields = quoted_list(decl.fields.iter().map(|f| f.name.as_str()), 12, false);
        let near = closest(field, decl.fields.iter().map(|f| f.name.as_str()))
            .map(|(c, why)| format!(" Closest: `{c}` ({why})."))
            .unwrap_or_default();
        return Some((
            format!("`{model}` (line {}) has the fields {fields}.{near} Read one of those, or add `{field}` to the `model` line", decl.line),
            false,
        ));
    }
    let two_types = msg
        .strip_prefix("Cannot apply `")
        .and_then(|r| r.split_once("` to "))
        .and_then(|(op, r)| r.split_once(" and ").map(|(a, b)| (op, a, b)))
        .or_else(|| {
            let r = msg.strip_prefix("Cannot compare ")?;
            let (types, op) = r.split_once(" with `")?;
            let (a, b) = types.split_once(" and ")?;
            Some((op.trim_end_matches('`'), a, b))
        });
    if let Some((op, a, b)) = two_types {
        if a == "Unit" || b == "Unit" {
            let unit = of_type(here, "Unit");
            let name = unit.first().map(|(n, _)| n.as_str());
            let lead = name.map_or("one side is `()` (no value)".to_string(), |n| {
                format!("`{n}` is `()` (no value)")
            });
            let why = program
                .zip(line)
                .and_then(|(p, l)| unit_source(p, l, name).or_else(|| unit_source(p, l, None)))
                .unwrap_or_else(|| {
                    "`()` is what a function gives when it ends without `return value`".to_string()
                });
            return Some((format!("{lead}. {why}"), false));
        }
        let number = |t: &str| t == "Int" || t == "Float";
        if (a == "String" && number(b)) || (number(a) && b == "String") {
            let text = of_type(here, "String");
            let numeric = text.iter().find_map(|(n, v)| match v {
                Value::Str(s) if s.trim().parse::<i64>().is_ok() => Some((n, "int")),
                Value::Str(s) if s.trim().parse::<f64>().is_ok() => Some((n, "float")),
                _ => None,
            });
            if let Some((n, conv)) = numeric {
                return Some((
                    format!("`{n}` holds text that reads as a number. To calculate with it write `{conv}({n})`; to join text instead write `\"{{a}}{{b}}\"`"),
                    true,
                ));
            }
            if op != "+" {
                let who = text
                    .first()
                    .map_or("one side".to_string(), |(n, _)| format!("`{n}`"));
                return Some((format!("{who} is text and the other side a number: `{op}` needs two numbers (`int(text)`, `float(text)`), or two values of one kind"), false));
            }
            return None;
        }
        if op == "+" && (a == "List") != (b == "List") {
            return Some((
                "to add one item to a list write `xs.push(v)`, or `xs + [v]` for a new list"
                    .to_string(),
                false,
            ));
        }
        return None;
    }
    if msg == "Division by zero" || msg == "Modulo by zero" {
        let zero = here.iter().find(|(_, v)| match v {
            Value::Int(0) => true,
            Value::Float(x) => *x == 0.0,
            _ => false,
        });
        let empty = here
            .iter()
            .find(|(_, v)| matches!(v, Value::List(l) if l.is_empty()));
        let who = match (zero, empty) {
            (Some((n, _)), _) => format!("`{n}` is 0 here"),
            (None, Some((n, _))) => format!("`{n}` is empty here, so its `.len` and `.sum` are 0"),
            _ => "the right side is 0 here".to_string(),
        };
        return Some((format!("{who}. Decide what the answer is in that case and test for it before dividing (`if d == 0: ...`), or write `a / d else fallback`"), false));
    }
    if let Some(rest) = msg.strip_prefix("Cannot convert \"") {
        let to = if msg.ends_with("to Float") {
            "float"
        } else {
            "int"
        };
        let text = rest.rsplit_once("\" to ").map_or(rest, |(t, _)| t);
        let why = if text.is_empty() {
            "the text is empty".to_string()
        } else if to == "int" && text.parse::<f64>().is_ok() {
            "the text is a number with a fraction: use `float(text)`, then `int(...)` to cut it"
                .to_string()
        } else {
            let bad: String = text
                .chars()
                .filter(|c| !(c.is_ascii_digit() || matches!(c, '-' | '+' | '.')))
                .take(6)
                .collect();
            format!("it holds {bad:?}, which is no part of a number")
        };
        return Some((format!("`{to}()` reads digits with an optional sign, and {why}. Clean the text first, or write `{to}(text) else fallback` to handle input that is no number"), false));
    }
    if let Some(rest) = msg.strip_prefix("Function `") {
        let name = rest.split('`').next()?;
        let f = program?.functions.iter().find(|f| f.name == name)?;
        let params: Vec<&str> = f.params.iter().map(|p| p.name.as_str()).collect();
        return Some((
            format!("`{name}` is declared on line {} as `{name}({})`: pass exactly those values; a function has no default arguments", f.line, params.join(", ")),
            false,
        ));
    }
    if let Some(found) = msg
        .strip_prefix("Map key must be a string, a number, a Bool or a list of these, found ")
        .or_else(|| msg.strip_prefix("Map key must be a String, found "))
    {
        return Some((format!("a map key is a text, a number, a Bool, `()` or a list of these, and this key is a {found}: key the map by one of its fields (`m[p.name]`)"), false));
    }
    if msg.starts_with("Maximum call depth") {
        return Some(("the calls never reached a case that returns without calling again. Compare the values of the calls listed above: the argument that should shrink toward the stopping case does not get there. A loop (`while`) has no depth limit".to_string(), false));
    }
    if msg.starts_with("Loop iteration limit") {
        return Some(("this loop ran 10000000 times without ending. Check that its condition can become false: the name it tests must change inside the loop".to_string(), false));
    }
    if msg.contains("Unit") || msg.ends_with("on ()") {
        let unit = of_type(here, "Unit");
        let name = unit.first().map(|(n, _)| n.as_str());
        let why = program
            .zip(line)
            .and_then(|(p, l)| unit_source(p, l, name).or_else(|| unit_source(p, l, None)))?;
        let lead = name.map_or(String::new(), |n| format!("`{n}` is `()` (no value). "));
        return Some((format!("{lead}{why}"), false));
    }
    None
}

/// Every name the program gives a value where the code on `line` could mean it.
fn unknown_name(sym: &str, program: &Program, line: Option<usize>) -> Option<String> {
    let here = line.and_then(|l| function_at(program, l));
    let mut names: Vec<(String, usize)> = Vec::new();
    let mut add = |n: &str, l: usize| {
        if !n.starts_with("__") && !names.iter().any(|(have, _)| have == n) {
            names.push((n.to_string(), l));
        }
    };
    if let Some(f) = here {
        for p in &f.params {
            add(&p.name, f.line);
        }
    }
    each_stmt(program, &mut |owner, s| {
        let same = match (owner, here) {
            (None, _) => true,
            (Some(a), Some(b)) => a.name == b.name,
            _ => false,
        };
        if !same {
            return;
        }
        match s {
            Stmt::Let { name, line, .. } | Stmt::Assign { name, line, .. } => add(name, *line),
            Stmt::For { var, line, .. } => add(var, *line),
            _ => {}
        }
    });
    for g in &program.globals {
        add(&g.name, g.line);
    }
    for f in &program.functions {
        add(&f.name, f.line);
    }
    for m in &program.models {
        add(&m.name, m.line);
    }
    let (near, why) = closest(sym, names.iter().map(|(n, _)| n.as_str()))?;
    let at = names.iter().find(|(n, _)| n == near).map_or(0, |(_, l)| *l);
    Some(format!(
        "no `{sym}` exists here, but `{near}` does (line {at}; {why}). If that is the name you mean, write `{near}`"
    ))
}

// ----- the whole report ---------------------------------------------------------------------

/// What [`crate::SourceBundle::format_repair`] adds to a diagnostic.
pub(crate) struct Repair {
    /// The lines after the source excerpt, without their `   = ` lead.
    pub(crate) lines: Vec<String>,
    /// The generic `help` line of the message is left out.
    pub(crate) drop_help: bool,
}

/// The lines for `err`, which stopped the program on `line` of `source`. `place` names a
/// line for the reader (`line 6`, or `file:6` in an imported file) and `text` gives its text.
pub(crate) fn repair(
    err: &LangError,
    source: &str,
    line: Option<usize>,
    fault: Option<&Fault>,
    place: &dyn Fn(usize) -> String,
    text: &dyn Fn(usize) -> String,
) -> Repair {
    let program = crate::lexer::lex(source)
        .and_then(|tokens| crate::parser::parse(&tokens))
        .ok();
    let program = program.as_ref();
    let mut lines = Vec::new();
    let func_of = |l: usize| program.and_then(|p| function_at(p, l));
    // `a else b` runs `a` in a function of its own on the same line: its frame and the frame
    // of the statement around it are shown as one.
    let mut merged: Vec<FaultFrame> = Vec::new();
    for frame in fault.map_or(&[][..], |f| &f.frames) {
        match merged.last_mut() {
            Some(last) if last.line == frame.line && last.body != frame.body => {
                for v in &frame.here {
                    let shown = last
                        .here
                        .iter()
                        .any(|h| h.role == v.role && h.name == v.name);
                    if v.role == Role::OnLine && !shown {
                        last.here.push(v.clone());
                    }
                }
                // The parameters of the generated function are no parameters of the line's own.
                last.here.retain(|h| !matches!(h.role, Role::Param(_)));
                for v in &frame.here {
                    if !matches!(v.role, Role::OnLine) {
                        last.here.push(v.clone());
                    }
                }
            }
            _ => merged.push(frame.clone()),
        }
    }
    let frames: &[FaultFrame] = &merged;
    let inner = frames.first();
    let inner_text = inner.map(|f| text(f.line)).unwrap_or_default();
    let here = inner.map_or(Vec::new(), |f| names(f, func_of(f.line), &inner_text));
    if !here.is_empty() {
        let label = match inner.and_then(|f| func_of(f.line)) {
            Some(f) => format!("here, in `{}`: ", f.name),
            None => "here: ".to_string(),
        };
        value_lines(&label, &listed(&here), &mut lines);
    }
    let (mut fix, drop_help) = match recipe(err, program, line.or(inner.map(|f| f.line)), &here) {
        Some((text, drop)) => (Some(text), drop),
        None => (None, false),
    };
    // A `()` that came in as an argument: the calling lines know where it was made.
    if let Some(program) = program {
        let unit_here = here.iter().any(|(_, v)| matches!(v, Value::Unit));
        let found = fix
            .as_ref()
            .is_some_and(|f| f.contains("without `return`") || f.contains("no `return value`"));
        if unit_here && !found {
            let source = frames.iter().skip(1).find_map(|frame| {
                let src = text(frame.line);
                names(frame, func_of(frame.line), &src)
                    .iter()
                    .filter(|(_, v)| matches!(v, Value::Unit))
                    .find_map(|(n, _)| {
                        unit_source(program, frame.line, Some(n)).map(|why| {
                            format!("on {}, `{n}` is `()` (no value). {why}", place(frame.line))
                        })
                    })
                    .or_else(|| {
                        unit_source(program, frame.line, None)
                            .map(|why| format!("the `()` comes from {}. {why}", place(frame.line)))
                    })
            });
            if let Some(source) = source {
                fix = Some(source);
            }
        }
    }
    let outer = frames.len().saturating_sub(1);
    for (i, frame) in frames.iter().enumerate().skip(1) {
        if i == outer && fault.is_some_and(|f| f.skipped > 0) {
            lines.push(format!(
                "… {} more calls like these …",
                fault.map_or(0, |f| f.skipped)
            ));
        }
        let src = text(frame.line);
        let vals = listed(&names(frame, func_of(frame.line), &src));
        let label = format!("called from {}: `{}`", place(frame.line), src.trim());
        if vals.is_empty() {
            lines.push(label);
        } else {
            value_lines(&format!("{label}, where "), &vals, &mut lines);
        }
    }
    if let Some(fix) = fix {
        lines.push(format!("fix: {fix}"));
    }
    // A broken line of the program's own: `ahsare prove` checks every such line of every
    // function at once and gives the smallest call that breaks each.
    let text = err.to_string();
    let message = text.strip_prefix("Runtime error: ").unwrap_or(&text);
    if crate::error::contract_message(message) && !message.starts_with(crate::error::TEST_BUDGET) {
        lines.push(
            "also: `ahsare prove` on this file checks the lines of every function at once and prints the smallest call that breaks each one".to_string(),
        );
    }
    Repair { lines, drop_help }
}
