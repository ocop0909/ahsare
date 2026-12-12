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
pub const CHECK_REPORT_VERSION: u32 = 3;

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
        LangError::RuntimeError(_) => ("semantic", "see the message", None),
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
                "diagnostics": [{
                    "id": diagnostic_id(kind, &e.file, &message),
                    "severity": "error",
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

/// Stable identifier of a diagnostic: kind, file and message, not the line (lines move when
/// the code above changes).
fn diagnostic_id(kind: &str, file: &str, message: &str) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in kind
        .bytes()
        .chain([0])
        .chain(file.bytes())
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

/// Sets aside what failed on `line` (a statement, else a declaration on that line); returns
/// the names that no longer exist, or `None` when nothing on that line can be removed.
fn set_aside(program: &mut Program, line: usize) -> Option<Vec<String>> {
    for f in &mut program.functions {
        if let Some(names) = remove_stmt(&mut f.body, line) {
            return Some(names);
        }
    }
    for r in &mut program.routes {
        if let Some(names) = remove_stmt(&mut r.body, line) {
            return Some(names);
        }
    }
    if let Some(names) = remove_stmt(&mut program.top_stmts, line) {
        return Some(names);
    }
    if let Some(i) = program.functions.iter().position(|f| f.line == line) {
        return Some(vec![program.functions.remove(i).name]);
    }
    if let Some(i) = program.globals.iter().position(|g| g.line == line) {
        return Some(vec![program.globals.remove(i).name]);
    }
    None
}

/// Checks `program`, collecting up to `max` independent errors as (error, line) and the number
/// of cascading errors suppressed.
fn collect_errors(program: &Program, max: usize) -> (Vec<(LangError, Option<usize>)>, usize) {
    let mut work = program.clone();
    let mut errors = Vec::new();
    let mut removed: Vec<String> = Vec::new();
    let mut suppressed = 0;
    // Each round removes one statement, so this always ends; the bound keeps it cheap.
    for _ in 0..(max.max(1) * 8) {
        let Err(e) = checker::check_program(&work) else {
            break;
        };
        let line = match classify(&e).2 {
            Some(l) => Some(l),
            None => Some(checker::last_checked_line()).filter(|l| *l > 0),
        };
        let cascade = matches!(&e, LangError::UnknownSymbol(name) if removed.contains(name));
        if cascade {
            suppressed += 1;
        } else {
            errors.push((e, line));
            if errors.len() >= max.max(1) {
                break;
            }
        }
        match line.and_then(|l| set_aside(&mut work, l)) {
            Some(names) => removed.extend(names),
            None => break,
        }
    }
    (errors, suppressed)
}

fn check_bundle(bundle: &SourceBundle, opts: &CheckOptions) -> Json {
    let source = bundle.source.as_str();
    let filename = bundle.entry();
    let program = lexer::lex(source).and_then(|tokens| parser::parse(&tokens));
    let mut warnings: Vec<Json> = Vec::new();
    let (ok, diagnostics, suppressed, decls, native) = match program {
        Err(e) => (false, vec![diagnostic(&e, None)], 0, Json::Null, Json::Null),
        Ok(program) => {
            let decls = declarations(&program);
            let (errors, suppressed) = collect_errors(&program, opts.max_errors);
            if errors.is_empty() {
                warnings = crate::lint::lint(&program);
                let native = if opts.native {
                    native_build(&program, filename)
                } else {
                    json!({ "analysed": false, "hint": "pass --native to analyse native compilation" })
                };
                (true, Vec::new(), suppressed, decls, native)
            } else {
                let diags = errors
                    .iter()
                    .map(|(e, line)| diagnostic(e, *line))
                    .collect();
                (false, diags, suppressed, decls, Json::Null)
            }
        }
    };
    let mut diagnostics = diagnostics;
    diagnostics.extend(warnings);
    let mut diagnostics = Json::Array(diagnostics);
    let mut decls = decls;
    relocate_lines(&mut diagnostics, bundle);
    relocate_lines(&mut decls, bundle);
    demangle_strings(&mut diagnostics, bundle);
    demangle_strings(&mut decls, bundle);
    if let Json::Array(items) = &mut diagnostics {
        for d in items {
            let id = diagnostic_id(
                d["kind"].as_str().unwrap_or(""),
                d["file"].as_str().unwrap_or(filename),
                d["message"].as_str().unwrap_or(""),
            );
            d["id"] = json!(id);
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
        "diagnostics": diagnostics,
        "suppressed": suppressed,
        "declarations": decls,
        "native_build": native,
        "limits": limits(),
    })
}

/// The change from `previous` to `current` (two check reports): the diagnostics that are new,
/// the ids of those that were closed, and how many stayed.
pub fn diff_reports(previous: &Json, current: &Json) -> Json {
    let ids = |r: &Json| -> Vec<String> {
        r["diagnostics"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|d| d["id"].as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default()
    };
    let (before, after) = (ids(previous), ids(current));
    let new: Vec<Json> = current["diagnostics"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter(|d| {
                    d["id"]
                        .as_str()
                        .is_some_and(|id| !before.iter().any(|b| b == id))
                })
                .cloned()
                .collect()
        })
        .unwrap_or_default();
    let closed: Vec<&String> = before.iter().filter(|b| !after.contains(b)).collect();
    let unchanged = after.iter().filter(|a| before.contains(a)).count();
    json!({
        "report_version": CHECK_REPORT_VERSION,
        "ok": current["ok"],
        "new": new,
        "closed": closed,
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
}
