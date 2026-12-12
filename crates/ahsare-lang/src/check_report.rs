//! Machine-readable static check (`ahsare check --json`) for editors and AI agents.
//!
//! The report is produced without running the program: it lexes, parses and statically checks
//! the source and lists its declarations. An agent reads every diagnostic's kind, line and
//! message, fixes them and checks again, without parsing human-oriented diagnostics:
//!
//! * up to [`CheckOptions::max_errors`] independent errors come in one report: after an error
//!   the failing statement is set aside and the rest is checked again; errors that only follow
//!   from a removed statement (an unknown name it would have defined) are counted in
//!   `suppressed`, not listed;
//! * every diagnostic has a stable `id` (kind, file and message, not the line), so
//!   [`diff_reports`] (`ahsare check --json --since old.json`) can return only the new and the
//!   closed diagnostics;
//! * whether `ahsare build` can compile the program (`native_build`) is only analysed when
//!   asked ([`CheckOptions::native`], `--native`), because that analysis runs the code
//!   generators; a quick check does no code generation;
//! * `limits` is the execution profile every engine enforces (`limits.rs`).

use crate::ast::{Program, Stmt, TypeAnn};
use crate::modules::{load_bundle, SourceBundle};
use crate::{checker, lexer, parser, value, LangError};
use serde_json::{json, Value as Json};
use std::path::Path;

/// Version of the report's JSON shape; bumped when fields change meaning or disappear.
pub const CHECK_REPORT_VERSION: u32 = 4;

/// What a check report contains.
#[derive(Clone, Copy, Debug)]
pub struct CheckOptions {
    /// Analyse native compilation (`native_build`); runs the C code generators.
    pub native: bool,
    /// Maximum number of independent errors listed.
    pub max_errors: usize,
}

impl Default for CheckOptions {
    fn default() -> Self {
        Self {
            native: true,
            max_errors: 3,
        }
    }
}

fn type_name(ann: &TypeAnn) -> String {
    match ann {
        TypeAnn::Int64 => "Int".into(),
        TypeAnn::Float64 => "Float".into(),
        TypeAnn::Bool => "Bool".into(),
        TypeAnn::Str => "String".into(),
        TypeAnn::Unit => "Unit".into(),
        TypeAnn::List => "List".into(),
        TypeAnn::Map => "Map".into(),
        TypeAnn::Model(name) => name.clone(),
        TypeAnn::Qty(dim) => value::format_dim(*dim),
        TypeAnn::Secret(inner) => format!("secret({})", type_name(inner)),
    }
}

fn opt_type(ann: Option<&TypeAnn>) -> Json {
    ann.map_or(Json::Null, |a| Json::String(type_name(a)))
}

/// Stable kind name, a short fix hint, and the line (when the error carries one).
fn classify(err: &LangError) -> (&'static str, &'static str, Option<usize>) {
    match err {
        LangError::LexError { line, .. } => ("lex", "fix the token at this line", Some(*line)),
        LangError::ParseError { line, .. } => ("parse", "fix the syntax at this line", Some(*line)),
        LangError::DimensionMismatch { .. } => (
            "dimension_mismatch",
            "both operands of + - and comparisons need the same unit",
            None,
        ),
        LangError::SecretLeak(_) => (
            "secret_leak",
            "secret values cannot be printed, compared, branched on or returned unwrapped",
            None,
        ),
        LangError::CapabilityViolation { .. } => (
            "capability",
            "declare the missing permission with `uses` / `yetki` on the function",
            None,
        ),
        LangError::UnknownSymbol(_) => (
            "unknown_symbol",
            "declare the name before use or fix its spelling",
            None,
        ),
        LangError::RuntimeError(_) | LangError::Raised(_) => ("semantic", "see the message", None),
    }
}

fn diagnostic(err: &LangError, fallback_line: Option<usize>) -> Json {
    let (kind, help, line) = classify(err);
    json!({
        "severity": "error",
        "kind": kind,
        "line": line.or(fallback_line),
        "message": err.to_string(),
        "help": help,
    })
}

fn declarations(program: &Program) -> Json {
    let functions: Vec<Json> = program
        .functions
        .iter()
        .map(|f| {
            json!({
                "name": f.name,
                "line": f.line,
                "params": f.params.iter().map(|p| json!({
                    "name": p.name,
                    "type": opt_type(p.ty.as_ref()),
                })).collect::<Vec<_>>(),
                "returns": opt_type(f.return_type.as_ref()),
                "uses": f.capabilities.names(),
            })
        })
        .collect();
    let models: Vec<Json> = program
        .models
        .iter()
        .map(|m| {
            json!({
                "name": m.name,
                "line": m.line,
                "fields": m.fields.iter().map(|f| json!({
                    "name": f.name,
                    "type": opt_type(f.ty.as_ref()),
                    "has_default": f.default.is_some(),
                })).collect::<Vec<_>>(),
            })
        })
        .collect();
    let globals: Vec<Json> = program
        .globals
        .iter()
        .map(|g| json!({ "name": g.name, "line": g.line, "type": opt_type(g.ty.as_ref()) }))
        .collect();
    json!({
        "functions": functions,
        "models": models,
        "globals": globals,
        "views": program.views.len(),
        "routes": program.routes.len(),
        "top_level_statements": program.top_stmts.len(),
    })
}

fn native_build(program: &Program, filename: &str) -> Json {
    match crate::aot::native_backend(program, filename) {
        Ok(backend) => json!({
            "analysed": true,
            "supported": true,
            "backend": backend.name(),
            "reason": Json::Null,
        }),
        Err(e) => json!({
            "analysed": true,
            "supported": false,
            "backend": Json::Null,
            "reason": e.to_string(),
        }),
    }
}

fn limits() -> Json {
    json!({
        "call_depth": crate::limits::MAX_CALL_DEPTH,
        "loop_iterations": crate::limits::MAX_LOOP_ITERATIONS,
        "eval_depth": crate::limits::MAX_EVAL_DEPTH,
    })
}

/// Statically checks `source` and returns the JSON report (the program is not executed).
/// `import` lines are not resolved here; use [`check_report_file`] for programs on disk.
pub fn check_report(source: &str, filename: &str) -> Json {
    check_bundle(
        &SourceBundle::single(filename, source),
        &CheckOptions::default(),
    )
}

/// Loads `path` with its imported modules and returns the JSON report for the whole program.
/// Every `line` in the report is paired with the `file` it belongs to.
pub fn check_report_file(path: &Path) -> Json {
    check_report_file_with(path, &CheckOptions::default())
}

/// [`check_report_file`] with explicit options.
pub fn check_report_file_with(path: &Path, opts: &CheckOptions) -> Json {
    match load_bundle(path) {
        Ok(bundle) => check_bundle(&bundle, opts),
        Err(e) => {
            let (kind, help, _) = classify(&e.error);
            let (kind, help, message) = if e.is_import {
                let msg = match &e.error {
                    LangError::ParseError { msg, .. } => msg.clone(),
                    other => other.to_string(),
                };
                ("import", "fix the import or the imported module", msg)
            } else {
                (kind, help, e.error.to_string())
            };
            json!({
                "report_version": CHECK_REPORT_VERSION,
                "ahsare_version": env!("CARGO_PKG_VERSION"),
                "file": path.display().to_string(),
                "files": [path.display().to_string()],
                "ok": false,
                "executed": false,
                "complete": false,
                "truncated": false,
                "completed_phases": [],
                "diagnostics": [{
                    "id": diagnostic_id(kind, &e.file, TOP, &message),
                    "severity": "error",
                    "phase": "parse",
                    "symbol": TOP,
                    "kind": kind,
                    "file": e.file,
                    "line": if e.line == 0 { Json::Null } else { json!(e.line) },
                    "message": message,
                    "help": help,
                }],
                "suppressed": 0,
                "declarations": Json::Null,
                "native_build": Json::Null,
                "limits": limits(),
            })
        }
    }
}

/// Replaces each bundle `line` under `value` with the file's own line and adds `file`.
fn relocate_lines(value: &mut Json, bundle: &SourceBundle) {
    match value {
        Json::Object(map) => {
            if let Some(line) = map.get("line").and_then(Json::as_u64) {
                let (file, local) = bundle.locate(line as usize);
                map.insert("file".into(), json!(file));
                map.insert("line".into(), json!(local));
            }
            for (key, child) in map.iter_mut() {
                if key != "line" && key != "file" {
                    relocate_lines(child, bundle);
                }
            }
        }
        Json::Array(items) => items.iter_mut().for_each(|v| relocate_lines(v, bundle)),
        _ => {}
    }
}

/// Shows internal names of namespaced declarations as written (`geo.alan`) in every string.
fn demangle_strings(v: &mut Json, bundle: &SourceBundle) {
    match v {
        Json::String(s) => *s = bundle.demangle(s),
        Json::Object(map) => map.values_mut().for_each(|v| demangle_strings(v, bundle)),
        Json::Array(items) => items.iter_mut().for_each(|v| demangle_strings(v, bundle)),
        _ => {}
    }
}

/// Stable identifier of a diagnostic: kind, file, enclosing symbol and message, not the line
/// (lines move when the code above changes). Repeats of the same diagnostic in the same symbol
/// get `-2`, `-3`, ... in line order, so every instance has its own id.
fn diagnostic_id(kind: &str, file: &str, symbol: &str, message: &str) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in kind
        .bytes()
        .chain([0])
        .chain(file.bytes())
        .chain([0])
        .chain(symbol.bytes())
        .chain([0])
        .chain(message.bytes())
    {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{kind}-{:012x}", h & 0xffff_ffff_ffff)
}

/// Names a statement defines (so a later "unknown symbol" error for them is a cascade).
fn defined_names(stmt: &Stmt, out: &mut Vec<String>) {
    match stmt {
        Stmt::Let { name, .. } | Stmt::Assign { name, .. } => out.push(name.clone()),
        Stmt::For { var, body, .. } => {
            out.push(var.clone());
            body.iter().for_each(|s| defined_names(s, out));
        }
        Stmt::If {
            then_body,
            else_body,
            ..
        } => {
            then_body.iter().for_each(|s| defined_names(s, out));
            else_body.iter().for_each(|s| defined_names(s, out));
        }
        Stmt::While { body, .. } => body.iter().for_each(|s| defined_names(s, out)),
        Stmt::Try {
            body,
            err_name,
            handler,
            ..
        } => {
            out.extend(err_name.iter().cloned());
            body.iter()
                .chain(handler.iter())
                .for_each(|s| defined_names(s, out));
        }
        _ => {}
    }
}

/// Removes the innermost statement on `line` from `stmts`; returns the names it defined.
fn remove_stmt(stmts: &mut Vec<Stmt>, line: usize) -> Option<Vec<String>> {
    for i in 0..stmts.len() {
        let nested = match &mut stmts[i] {
            Stmt::If {
                then_body,
                else_body,
                ..
            } => remove_stmt(then_body, line).or_else(|| remove_stmt(else_body, line)),
            Stmt::While { body, .. } | Stmt::For { body, .. } => remove_stmt(body, line),
            Stmt::Try { body, handler, .. } => {
                remove_stmt(body, line).or_else(|| remove_stmt(handler, line))
            }
            _ => None,
        };
        if nested.is_some() {
            return nested;
        }
        if stmts[i].line() == line {
            let mut names = Vec::new();
            defined_names(&stmts[i], &mut names);
            stmts.remove(i);
            return Some(names);
        }
    }
    None
}

/// The symbol a scope belongs to: a function's name, `route <path>`, or [`TOP`].
const TOP: &str = "<top>";

/// The last line `stmts` cover, nested blocks included.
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
            s.line().max(nested)
        })
        .max()
        .unwrap_or(0)
}

/// The function or route whose body holds `line`, or [`TOP`]. Helper functions the desugaring
/// creates (`__...`) belong to the code they were lifted from.
fn symbol_at(program: &Program, line: usize) -> String {
    let functions = program
        .functions
        .iter()
        .filter(|f| !f.name.starts_with("__"))
        .map(|f| (f.line, last_line(&f.body).max(f.line), f.name.clone()));
    let routes = program.routes.iter().map(|r| {
        (
            r.line,
            last_line(&r.body).max(r.line),
            format!("route {}", r.path),
        )
    });
    functions
        .chain(routes)
        .filter(|(start, end, _)| *start <= line && line <= *end)
        .max_by_key(|(start, _, _)| *start)
        .map(|(_, _, name)| name)
        .unwrap_or_else(|| TOP.to_string())
}

/// Sets aside what failed on `line` (a statement, else a declaration on that line); returns the
/// scope whose names no longer exist and those names, or `None` when nothing on that line can be
/// removed. Names removed from the script's top level or a declaration are visible everywhere.
fn set_aside(program: &mut Program, line: usize) -> Option<(Option<String>, Vec<String>)> {
    for f in &mut program.functions {
        if let Some(names) = remove_stmt(&mut f.body, line) {
            let scope = (!f.name.starts_with("__")).then(|| f.name.clone());
            return Some((scope, names));
        }
    }
    for r in &mut program.routes {
        if let Some(names) = remove_stmt(&mut r.body, line) {
            return Some((Some(format!("route {}", r.path)), names));
        }
    }
    if let Some(names) = remove_stmt(&mut program.top_stmts, line) {
        return Some((None, names));
    }
    if let Some(i) = program.functions.iter().position(|f| f.line == line) {
        return Some((None, vec![program.functions.remove(i).name]));
    }
    if let Some(i) = program.globals.iter().position(|g| g.line == line) {
        return Some((None, vec![program.globals.remove(i).name]));
    }
    None
}

/// What [`collect_errors`] found: up to `max` independent errors as (error, line), the number
/// of cascading errors suppressed, and whether the check stopped before seeing the whole
/// program (more independent errors exist, or a failing line could not be set aside).
struct Collected {
    errors: Vec<(LangError, Option<usize>)>,
    suppressed: usize,
    truncated: bool,
    finished: bool,
}

/// Checks `program`, setting aside each failing statement and checking again.
fn collect_errors(program: &Program, max: usize) -> Collected {
    let max = max.max(1);
    let mut work = program.clone();
    let mut out = Collected {
        errors: Vec::new(),
        suppressed: 0,
        truncated: false,
        finished: false,
    };
    // (scope, name) of every definition set aside; `None` scope: visible everywhere.
    let mut removed: Vec<(Option<String>, String)> = Vec::new();
    // Each round removes one statement, so this always ends; the bound keeps it cheap.
    for _ in 0..(max * 8 + 8) {
        let Err(e) = checker::check_program(&work) else {
            out.finished = true;
            break;
        };
        let line = match classify(&e).2 {
            Some(l) => Some(l),
            None => Some(checker::last_checked_line()).filter(|l| *l > 0),
        };
        let cascade = match &e {
            LangError::UnknownSymbol(name) => {
                let here = line.map(|l| symbol_at(program, l));
                removed.iter().any(|(scope, n)| {
                    n == name && (scope.is_none() || scope.as_deref() == here.as_deref())
                })
            }
            _ => false,
        };
        if cascade {
            out.suppressed += 1;
        } else if out.errors.len() == max {
            // One more independent error exists beyond the ones reported.
            out.truncated = true;
            break;
        } else {
            out.errors.push((e, line));
        }
        match line.and_then(|l| set_aside(&mut work, l)) {
            Some((scope, names)) => removed.extend(names.into_iter().map(|n| (scope.clone(), n))),
            None => break,
        }
    }
    out
}

fn check_bundle(bundle: &SourceBundle, opts: &CheckOptions) -> Json {
    let source = bundle.source.as_str();
    let filename = bundle.entry();
    let program = lexer::lex(source).and_then(|tokens| parser::parse(&tokens));
    let mut phases: Vec<&str> = Vec::new();
    let mut truncated = false;
    let (ok, diagnostics, suppressed, decls, native) = match program {
        Err(e) => {
            let mut d = diagnostic(&e, None);
            d["phase"] = json!("parse");
            d["symbol"] = json!(TOP);
            (false, vec![d], 0, Json::Null, Json::Null)
        }
        Ok(program) => {
            phases.push("parse");
            let decls = declarations(&program);
            let found = collect_errors(&program, opts.max_errors);
            truncated = found.truncated;
            if found.finished {
                phases.push("check");
            }
            let mut diags: Vec<Json> = found
                .errors
                .iter()
                .map(|(e, line)| {
                    let mut d = diagnostic(e, *line);
                    d["phase"] = json!("check");
                    d["symbol"] =
                        json!(line.map_or_else(|| TOP.to_string(), |l| symbol_at(&program, l)));
                    d
                })
                .collect();
            // Warnings come from the syntax alone, so they are complete whenever parsing is.
            for mut w in crate::lint::lint(&program) {
                let line = w["line"].as_u64().unwrap_or(0) as usize;
                w["phase"] = json!("lint");
                w["symbol"] = json!(symbol_at(&program, line));
                diags.push(w);
            }
            phases.push("lint");
            let ok = found.errors.is_empty();
            let native = if !ok {
                Json::Null
            } else if opts.native {
                native_build(&program, filename)
            } else {
                json!({ "analysed": false, "hint": "pass --native to analyse native compilation" })
            };
            (ok, diags, found.suppressed, decls, native)
        }
    };
    let complete = phases.len() == 3 && !truncated;
    let mut diagnostics = Json::Array(diagnostics);
    let mut decls = decls;
    relocate_lines(&mut diagnostics, bundle);
    relocate_lines(&mut decls, bundle);
    demangle_strings(&mut diagnostics, bundle);
    demangle_strings(&mut decls, bundle);
    if let Json::Array(items) = &mut diagnostics {
        let mut seen: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
        for d in items {
            let base = diagnostic_id(
                d["kind"].as_str().unwrap_or(""),
                d["file"].as_str().unwrap_or(filename),
                d["symbol"].as_str().unwrap_or(TOP),
                d["message"].as_str().unwrap_or(""),
            );
            let n = seen.entry(base.clone()).or_insert(0);
            *n += 1;
            d["id"] = json!(if *n == 1 { base } else { format!("{base}-{n}") });
        }
    }
    let mut native = native;
    if let Some(reason) = native.get("reason").and_then(Json::as_str) {
        native["reason"] = json!(bundle.relocate_message(reason));
    }
    json!({
        "report_version": CHECK_REPORT_VERSION,
        "ahsare_version": env!("CARGO_PKG_VERSION"),
        "file": filename,
        "files": bundle.files(),
        "ok": ok,
        "executed": false,
        "complete": complete,
        "truncated": truncated,
        "completed_phases": phases,
        "diagnostics": diagnostics,
        "suppressed": suppressed,
        "declarations": decls,
        "native_build": native,
        "limits": limits(),
    })
}

/// The change from `previous` to `current` (two check reports): the diagnostics that are new,
/// the ids of those that were closed, those whose state is unknown, and how many stayed.
///
/// A diagnostic missing from `current` is closed only when `current` checked its phase to the
/// end: a parse error hides every check error, and a report cut at `--max-errors` may not list
/// an error that still exists. Such diagnostics are `unknown`, never `closed`.
pub fn diff_reports(previous: &Json, current: &Json) -> Json {
    let diags =
        |r: &Json| -> Vec<Json> { r["diagnostics"].as_array().cloned().unwrap_or_default() };
    let id = |d: &Json| d["id"].as_str().unwrap_or("").to_string();
    let (before, after) = (diags(previous), diags(current));
    let before_ids: Vec<String> = before.iter().map(id).collect();
    let after_ids: Vec<String> = after.iter().map(id).collect();
    let phases: Vec<&str> = current["completed_phases"]
        .as_array()
        .map(|a| a.iter().filter_map(Json::as_str).collect())
        .unwrap_or_default();
    let truncated = current["truncated"].as_bool().unwrap_or(true);
    let rechecked = |d: &Json| -> bool {
        let phase = d["phase"]
            .as_str()
            .unwrap_or(if d["kind"] == "parse" || d["kind"] == "lex" {
                "parse"
            } else {
                "check"
            });
        phases.contains(&phase) && !(phase == "check" && truncated)
    };
    let new: Vec<Json> = after
        .iter()
        .filter(|d| !before_ids.contains(&id(d)))
        .cloned()
        .collect();
    let (mut closed, mut unknown) = (Vec::new(), Vec::new());
    for d in before.iter().filter(|d| !after_ids.contains(&id(d))) {
        if rechecked(d) {
            closed.push(json!(id(d)));
        } else {
            unknown.push(json!(id(d)));
        }
    }
    let unchanged = after_ids.iter().filter(|a| before_ids.contains(a)).count();
    json!({
        "report_version": CHECK_REPORT_VERSION,
        "ok": current["ok"],
        "complete": current["complete"],
        "new": new,
        "closed": closed,
        "unknown": unknown,
        "unchanged": unchanged,
        "suppressed": current["suppressed"],
    })
}

#[cfg(test)]
mod tests {
    use super::check_report;

    #[test]
    fn clean_program_lists_declarations_and_native_support() {
        let r = check_report(
            "model P:\n    a: Int = 2\n    b: String\nfn add(x: Int, y) -> Int:\n    return x + y\nprint(add(1, 2), [P(b: \"q\")])\n",
            "t.ahs",
        );
        assert_eq!(r["ok"], true);
        assert_eq!(r["executed"], false);
        assert_eq!(r["diagnostics"].as_array().unwrap().len(), 0);
        let f = &r["declarations"]["functions"][0];
        assert_eq!(f["name"], "add");
        assert_eq!(f["params"][0]["type"], "Int");
        assert!(f["params"][1]["type"].is_null());
        assert_eq!(f["returns"], "Int");
        let m = &r["declarations"]["models"][0];
        assert_eq!(m["fields"][0]["has_default"], true);
        assert_eq!(m["fields"][1]["type"], "String");
        assert_eq!(r["native_build"]["supported"], true);
        assert_eq!(r["native_build"]["backend"], "runtime");
        assert_eq!(r["limits"]["call_depth"], 64);
        assert_eq!(r["limits"]["loop_iterations"], 100_000);
    }

    #[test]
    fn errors_carry_kind_and_line() {
        let parse = check_report("fn f(:\n", "t.ahs");
        assert_eq!(parse["ok"], false);
        assert_eq!(parse["diagnostics"][0]["kind"], "parse");
        assert_eq!(parse["diagnostics"][0]["line"], 1);
        assert!(parse["declarations"].is_null());

        let leak = check_report(
            "fn main():\n    let a = 1\n    let s = secret(5)\n    print(s)\n",
            "t.ahs",
        );
        assert_eq!(leak["diagnostics"][0]["kind"], "secret_leak");
        assert_eq!(leak["diagnostics"][0]["line"], 4);
        assert_eq!(leak["declarations"]["functions"][0]["name"], "main");

        let units = check_report(
            "let a = 1.0 Meter\nlet b = 2.0 Second\nlet c = a + b\n",
            "t.ahs",
        );
        assert_eq!(units["diagnostics"][0]["kind"], "dimension_mismatch");
        assert_eq!(units["diagnostics"][0]["line"], 3);

        let unknown = check_report("print(1)\nprint(nope)\n", "t.ahs");
        assert_eq!(unknown["diagnostics"][0]["kind"], "unknown_symbol");
        assert_eq!(unknown["diagnostics"][0]["line"], 2);
    }

    #[test]
    fn checking_does_not_run_the_program() {
        // A runtime error (division by zero) is not a static error, and nothing is printed.
        let r = check_report("print(1 / (1 - 1))\n", "t.ahs");
        assert_eq!(r["ok"], true);
    }

    #[test]
    fn native_support_reports_the_reason() {
        let r = check_report("fn main():\n    print(table_count(\"t\"))\n", "t.ahs");
        assert_eq!(r["ok"], true);
        assert_eq!(r["native_build"]["supported"], false);
        assert!(r["native_build"]["reason"]
            .as_str()
            .unwrap()
            .contains("line 2"));
        let typed = check_report("fn main():\n    print(2 + 3)\n", "t.ahs");
        assert_eq!(typed["native_build"]["backend"], "typed");
    }

    #[test]
    fn independent_errors_come_together_and_cascades_are_suppressed() {
        let src = "fn a():\n    let x = 1.0 Meter + 2.0 Second\n    print(x)\nfn b():\n    print(nope)\nfn c():\n    let s = secret(1)\n    print(s)\n";
        let r = check_report(src, "t.ahs");
        let d = r["diagnostics"].as_array().unwrap();
        let kinds: Vec<&str> = d.iter().map(|d| d["kind"].as_str().unwrap()).collect();
        assert_eq!(
            kinds,
            ["dimension_mismatch", "unknown_symbol", "secret_leak"],
            "{r}"
        );
        let lines: Vec<u64> = d.iter().map(|d| d["line"].as_u64().unwrap()).collect();
        assert_eq!(lines, [2, 5, 8]);
        // `print(x)` would fail only because line 2 was set aside: suppressed, not listed.
        assert_eq!(r["suppressed"], 1);
    }

    #[test]
    fn diagnostic_ids_survive_moved_lines_and_diffs_show_only_changes() {
        let before = check_report("print(nope)\nprint(other)\n", "t.ahs");
        let after = check_report("print(1)\nprint(nope)\n", "t.ahs");
        assert_eq!(
            before["diagnostics"][0]["id"],
            after["diagnostics"][0]["id"]
        );
        let diff = super::diff_reports(&before, &after);
        assert_eq!(diff["new"].as_array().unwrap().len(), 0);
        assert_eq!(diff["closed"].as_array().unwrap().len(), 1);
        assert_eq!(diff["unchanged"], 1);
        let fixed = check_report("print(1)\n", "t.ahs");
        let diff = super::diff_reports(&after, &fixed);
        assert_eq!(diff["ok"], true);
        assert_eq!(diff["closed"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn a_quick_check_generates_no_code() {
        let opts = super::CheckOptions {
            native: false,
            max_errors: 3,
        };
        let dir = std::env::temp_dir().join(format!("ahsare_check_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("q.ahs");
        std::fs::write(&path, "fn main():\n    print(table_count(\"t\"))\n").unwrap();
        let r = super::check_report_file_with(&path, &opts);
        assert_eq!(r["ok"], true);
        assert_eq!(r["native_build"]["analysed"], false);
        let full = super::check_report_file(&path);
        assert_eq!(full["native_build"]["analysed"], true);
        assert_eq!(full["native_build"]["supported"], false);
    }

    #[test]
    fn warnings_flag_nested_it_and_misspelt_assignments_without_failing() {
        let r = check_report(
            "rows = [[1, 2], [3]]\nfor rows:\n    for it:\n        it\ntotal = 0\nfor x in [1, 2]:\n    totl = total + x\ntotal\n",
            "t.ahs",
        );
        assert_eq!(r["ok"], true, "{r}");
        let d = r["diagnostics"].as_array().unwrap();
        let kinds: Vec<(&str, u64)> = d
            .iter()
            .map(|w| (w["kind"].as_str().unwrap(), w["line"].as_u64().unwrap()))
            .collect();
        assert!(kinds.contains(&("shadowed_it", 3)), "{r}");
        assert!(kinds.contains(&("unused_assignment", 7)), "{r}");
        assert!(d.iter().all(|w| w["severity"] == "warning"));
        // Clean code has no warnings.
        let clean = check_report(
            "total = 0\nfor x in [1, 2]:\n    total = total + x\ntotal\n",
            "t.ahs",
        );
        assert_eq!(clean["diagnostics"].as_array().unwrap().len(), 0, "{clean}");
    }

    #[test]
    fn repeated_diagnostics_are_separate_instances() {
        // The same error twice in one function: two ids; fixing one closes exactly one.
        let two = check_report("f():\n    print(nope)\n    print(nope)\nf()\n", "t.ahs");
        let one = check_report("f():\n    print(1)\n    print(nope)\nf()\n", "t.ahs");
        let ids = |r: &serde_json::Value| -> Vec<String> {
            r["diagnostics"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|d| d["kind"] == "unknown_symbol")
                .map(|d| d["id"].as_str().unwrap().to_string())
                .collect()
        };
        let (a, b) = (ids(&two), ids(&one));
        assert_eq!(a.len(), 2, "{two}");
        assert_ne!(a[0], a[1]);
        let diff = super::diff_reports(&two, &one);
        assert_eq!(diff["closed"].as_array().unwrap().len(), 1, "{diff}");
        assert_eq!(diff["unchanged"], 1);
        let back = super::diff_reports(&one, &two);
        assert_eq!(back["new"].as_array().unwrap().len(), 1, "{back}");
        // The same error in two functions: fixing one closes exactly one.
        let both = check_report("f():\n    print(nope)\ng():\n    print(nope)\n", "t.ahs");
        let fixed_f = check_report("f():\n    print(1)\ng():\n    print(nope)\n", "t.ahs");
        assert_ne!(ids(&both)[0], ids(&both)[1]);
        let diff = super::diff_reports(&both, &fixed_f);
        assert_eq!(diff["closed"].as_array().unwrap().len(), 1, "{diff}");
        assert_eq!(diff["new"].as_array().unwrap().len(), 0, "{diff}");
        assert_eq!(b, vec![ids(&two)[0].clone()]);
    }

    #[test]
    fn errors_a_report_did_not_recheck_stay_unknown() {
        let three = "fn a():\n    print(x1)\nfn b():\n    print(x2)\nfn c():\n    print(x3)\n";
        let first = check_report(three, "t.ahs");
        assert_eq!(first["complete"], true, "{first}");
        assert_eq!(first["truncated"], false);
        // A syntax error hides the check: the three errors are unknown, not closed.
        let broken = check_report(&format!("{three}fn d(:\n"), "t.ahs");
        assert_eq!(broken["complete"], false);
        let diff = super::diff_reports(&first, &broken);
        assert_eq!(diff["closed"].as_array().unwrap().len(), 0, "{diff}");
        assert_eq!(diff["unknown"].as_array().unwrap().len(), 3, "{diff}");
        // A fourth error ahead of them pushes one past --max-errors: it is unknown too.
        let more = check_report(&format!("fn z():\n    print(x0)\n{three}"), "t.ahs");
        assert_eq!(more["truncated"], true, "{more}");
        assert_eq!(more["complete"], false);
        let diff = super::diff_reports(&first, &more);
        assert_eq!(diff["closed"].as_array().unwrap().len(), 0, "{diff}");
        assert_eq!(diff["unknown"].as_array().unwrap().len(), 1, "{diff}");
        assert_eq!(diff["new"].as_array().unwrap().len(), 1, "{diff}");
        // A complete report closes what it no longer lists.
        let fixed = check_report("fn a():\n    print(1)\n", "t.ahs");
        let diff = super::diff_reports(&first, &fixed);
        assert_eq!(diff["closed"].as_array().unwrap().len(), 3, "{diff}");
        assert_eq!(diff["unknown"].as_array().unwrap().len(), 0);
    }

    #[test]
    fn suppression_stays_inside_the_scope_that_lost_the_name() {
        // `x` set aside in `f` explains `print(x)` in `f`, not the unrelated one in `g`.
        let r = check_report(
            "f():\n    x = 1.0 Meter + 2.0 Second\n    print(x)\ng():\n    print(x)\n",
            "t.ahs",
        );
        let d = r["diagnostics"].as_array().unwrap();
        let kinds: Vec<(&str, u64)> = d
            .iter()
            .map(|d| (d["kind"].as_str().unwrap(), d["line"].as_u64().unwrap()))
            .collect();
        assert_eq!(
            kinds,
            [("dimension_mismatch", 2), ("unknown_symbol", 5)],
            "{r}"
        );
        assert_eq!(r["suppressed"], 1);
        assert_eq!(d[1]["symbol"], "g");
    }

    #[test]
    fn warnings_are_reported_alongside_errors() {
        let r = check_report(
            "total = 0\nfor x in [1, 2]:\n    totl = total + x\ntotal\nprint(nope)\n",
            "t.ahs",
        );
        assert_eq!(r["ok"], false);
        let kinds: Vec<&str> = r["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .map(|d| d["kind"].as_str().unwrap())
            .collect();
        assert!(
            kinds.contains(&"unknown_symbol") && kinds.contains(&"unused_assignment"),
            "{r}"
        );
    }
}
