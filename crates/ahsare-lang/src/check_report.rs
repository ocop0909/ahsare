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
//! * every diagnostic has a stable `id` (kind, file, symbol and message, not the line), so
//!   [`diff_reports`] (`ahsare check --json --since old.json`) can return only the new and the
//!   closed diagnostics; a full report has `kind: "snapshot"`, a diff `kind: "diff"`, and a
//!   diff is only computed against a snapshot of the same file and report version;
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
pub const CHECK_REPORT_VERSION: u32 = 6;

/// Version of the `ahsare verify` record (a CLI command: it runs programs, which the library
/// and the MCP server do not).
pub const VERIFY_REPORT_VERSION: u32 = 1;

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

pub(crate) fn type_name(ann: &TypeAnn) -> String {
    match ann {
        TypeAnn::Int64 => "Int".into(),
        TypeAnn::Float64 => "Float".into(),
        TypeAnn::Bool => "Bool".into(),
        TypeAnn::Str => "String".into(),
        TypeAnn::Unit => "Unit".into(),
        TypeAnn::List => "List".into(),
        TypeAnn::ListOf(inner) => format!("List[{}]", type_name(inner)),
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
pub(crate) fn classify(err: &LangError) -> (&'static str, &'static str, Option<usize>) {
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
        // A call with written-out arguments that a `requires` line of its function rules out.
        LangError::RuntimeError(m) if crate::error::contract_message(m) => (
            "contract",
            "the call does not meet a `requires` line of the function it calls",
            None,
        ),
        LangError::RuntimeError(_) | LangError::Raised(_) => ("semantic", "see the message", None),
    }
}

fn diagnostic(err: &LangError, fallback_line: Option<usize>) -> Json {
    let (kind, help, line) = classify(err);
    // A habit from another language gets the Ahsare spelling instead of the general advice.
    let help = crate::hints::hint(err).unwrap_or(help);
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
        .filter(|f| !crate::desugar::generated_fn(&f.name))
        .map(|f| {
            let mut decl = json!({
                "name": f.name,
                "line": f.line,
                "params": f.params.iter().map(|p| json!({
                    "name": p.name,
                    "type": opt_type(p.ty.as_ref()),
                })).collect::<Vec<_>>(),
                "returns": opt_type(f.return_type.as_ref()),
                "uses": f.capabilities.names(),
            });
            // The contract lines, as written; a function without any has no such keys.
            if let Some(c) = program.contracts.iter().find(|c| c.fn_name == f.name) {
                let texts = |lines: &[crate::ast::ContractLine]| {
                    lines.iter().map(|l| l.text.clone()).collect::<Vec<_>>()
                };
                if !c.requires.is_empty() {
                    decl["requires"] = json!(texts(&c.requires));
                }
                if !c.ensures.is_empty() {
                    decl["ensures"] = json!(texts(&c.ensures));
                }
            }
            let examples: Vec<&str> = program
                .examples
                .iter()
                .filter(|e| e.of.as_deref() == Some(f.name.as_str()))
                .map(|e| e.text.as_str())
                .collect();
            if !examples.is_empty() {
                decl["examples"] = json!(examples);
            }
            decl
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

/// [`check_report`] with explicit options.
pub fn check_report_with(source: &str, filename: &str, opts: &CheckOptions) -> Json {
    check_bundle(&SourceBundle::single(filename, source), opts)
}

/// Schema name of [`capabilities`]; the suffix changes when fields change meaning.
pub const CAPABILITIES_SCHEMA: &str = "ahsare.capabilities.v1";

/// What this build offers, so an agent can tell which build it talks to and what it may ask
/// for before writing any code: version and commit, report versions, engines and limits.
/// `commit` is the git commit of the binary (the CLI knows it; a library user passes its own).
pub fn capabilities(commit: &str) -> Json {
    let clang = std::process::Command::new("clang")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success());
    json!({
        "schema": CAPABILITIES_SCHEMA,
        "ahsare_version": env!("CARGO_PKG_VERSION"),
        "commit": commit,
        "check_report_version": CHECK_REPORT_VERSION,
        "verify_report_version": VERIFY_REPORT_VERSION,
        "test_report_version": crate::TEST_REPORT_VERSION,
        "check_report_kinds": ["snapshot", "diff"],
        "engines": {
            "interpreter": { "available": true, "scope": "every program" },
            "jit": {
                "available": cfg!(feature = "jit"),
                "scope": "integer and boolean programs; others fall back to the interpreter unless --require-jit",
            },
            "native": {
                "available": clang,
                "needs": "clang",
                "scope": "see native_build in a --native check report; view and route are interpreter-only",
            },
        },
        "limits": limits(),
        "semantics": {
            "integer_division": "truncates toward zero (-5 / 2 == -2; Python's // gives -3)",
            "implicit_print": "a bare expression statement prints its value",
            "else": "`a else b` recovers from value errors and raise, never from overflow or limit errors",
            "contracts": "a broken `requires` or `ensures` line of a function stops the program; neither `try` nor `else` takes it",
        },
    })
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
            let mut report = json!({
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
                    "id": diagnostic_id(kind, &e.file, TOP, &message, &path.display().to_string()),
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
                // The program's files could not all be read, so no source is named.
                "source_id": Json::Null,
            });
            finish_snapshot(&mut report, opts);
            report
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
/// 48-bit FNV-1a hash of `parts`, each followed by a zero byte.
fn fnv48<'a>(parts: impl IntoIterator<Item = &'a str>) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for part in parts {
        for b in part.bytes().chain([0]) {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
    }
    h & 0xffff_ffff_ffff
}

/// The id of a diagnostic. Paths enter it relative to the entry file's directory, so the same
/// program gets the same ids whether it is checked as `main.ahs`, `proj/main.ahs` or by its
/// absolute path, from the CLI or from the MCP server.
fn diagnostic_id(kind: &str, file: &str, symbol: &str, message: &str, entry: &str) -> String {
    let dir = Path::new(entry)
        .parent()
        .map(|p| p.display().to_string())
        .unwrap_or_default();
    let (file, message) = (id_text(file, &dir), id_text(message, &dir));
    format!(
        "{kind}-{:012x}",
        fnv48([kind, file.as_str(), symbol, message.as_str()])
    )
}

/// `text` as it enters an id: `/` for every separator, no Windows verbatim prefix (`\\?\`,
/// which canonical paths carry), and paths relative to the entry directory `dir`.
fn id_text(text: &str, dir: &str) -> String {
    let normal = |t: &str| t.replace('\\', "/").replace("//?/", "");
    let (text, dir) = (normal(text), normal(dir));
    if dir.is_empty() {
        text
    } else {
        text.replace(&format!("{dir}/"), "")
    }
}

/// The identity of the program text that was checked: a BLAKE3 hash of the entry file and
/// every module it resolved, each with its path relative to the entry directory (so a
/// machine's absolute paths do not enter it). Any edit, a comment included, changes it, while
/// the diagnostics and `report_id` may stay the same; an agent uses it to tell whether a
/// report, or a test result, belongs to the source it is about to run.
fn source_id(bundle: &SourceBundle) -> String {
    let dir = Path::new(bundle.entry())
        .parent()
        .map(|p| p.display().to_string())
        .unwrap_or_default();
    let mut h = blake3::Hasher::new();
    for (path, text) in bundle.file_texts() {
        let path = id_text(path, &dir);
        h.update(&(path.len() as u64).to_le_bytes());
        h.update(path.as_bytes());
        h.update(&(text.len() as u64).to_le_bytes());
        h.update(text.as_bytes());
    }
    let hex = h.finalize().to_hex();
    format!("source-{}", &hex[..16])
}

/// The id of a diagnostic without its `-N` instance suffix.
fn base_id(id: &str) -> &str {
    match id.rsplit_once('-') {
        Some((base, n)) if base.contains('-') && n.bytes().all(|b| b.is_ascii_digit()) => base,
        _ => id,
    }
}

/// Fills the fields every snapshot carries besides its findings: `kind`, `options`, `counts`
/// and `report_id`, the identity of the findings (a hash of the version, file, phases and
/// diagnostic ids): two reports with the same findings have the same `report_id` even when
/// the source differs. `source_id` names the source.
fn finish_snapshot(report: &mut Json, opts: &CheckOptions) {
    let diags = report["diagnostics"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let errors = diags.iter().filter(|d| d["severity"] == "error").count();
    let mut ids: Vec<String> = diags
        .iter()
        .map(|d| d["id"].as_str().unwrap_or("").to_string())
        .collect();
    ids.sort();
    let phases = report["completed_phases"].to_string();
    let truncated = report["truncated"].to_string();
    let file = report["file"].as_str().unwrap_or("").to_string();
    let head = [
        env!("CARGO_PKG_VERSION"),
        file.as_str(),
        &phases,
        &truncated,
    ];
    let id = fnv48(head.into_iter().chain(ids.iter().map(String::as_str)));
    report["kind"] = json!("snapshot");
    report["report_id"] = json!(format!("report-{id:012x}"));
    report["options"] = json!({ "native": opts.native, "max_errors": opts.max_errors });
    report["counts"] = json!({ "errors": errors, "warnings": diags.len() - errors });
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

/// Where names set aside stay unknown: from the removed statement to the end of the block that
/// held it (blocks scope their names), inside one function or route.
#[derive(Clone)]
struct Scope {
    symbol: String,
    from: usize,
    to: usize,
}

/// Removes the innermost statement on `line` from `stmts`; returns the names it defined and
/// the line range in which they would have been visible.
fn remove_stmt(stmts: &mut Vec<Stmt>, line: usize) -> Option<(Vec<String>, (usize, usize))> {
    let block_end = last_line(stmts);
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
            return Some((names, (line, block_end)));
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
/// The warnings of [`check_report`] for a source that parses, as `(line, message, help)` in
/// line order: likely mistakes that are no errors (a path without `return`, an assignment
/// that hides a script name, ...). The text mode of `ahsare check` prints them.
pub fn warnings(source: &str) -> Vec<(usize, String, String)> {
    let Ok(program) = crate::lexer::lex(source).and_then(|tokens| crate::parser::parse(&tokens))
    else {
        return Vec::new();
    };
    let mut all = crate::lint::lint(&program, source);
    all.extend(crate::lint::lint_source(source));
    let mut out: Vec<(usize, String, String)> = all
        .iter()
        .map(|w| {
            (
                w["line"].as_u64().unwrap_or(0) as usize,
                w["message"].as_str().unwrap_or_default().to_string(),
                w["help"].as_str().unwrap_or_default().to_string(),
            )
        })
        .collect();
    out.sort_by_key(|w| w.0);
    out
}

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
fn set_aside(program: &mut Program, line: usize) -> Option<(Option<Scope>, Vec<String>)> {
    let symbol = symbol_at(program, line);
    let scope = |(from, to): (usize, usize)| Scope {
        symbol: symbol.clone(),
        from,
        to,
    };
    for f in &mut program.functions {
        if let Some((names, range)) = remove_stmt(&mut f.body, line) {
            return Some((Some(scope(range)), names));
        }
    }
    for r in &mut program.routes {
        if let Some((names, range)) = remove_stmt(&mut r.body, line) {
            return Some((Some(scope(range)), names));
        }
    }
    if let Some((names, _)) = remove_stmt(&mut program.top_stmts, line) {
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
    let mut removed: Vec<(Option<Scope>, String)> = Vec::new();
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
                let here = line.map(|l| (symbol_at(program, l), l));
                removed.iter().any(|(scope, n)| {
                    n == name
                        && match (scope, &here) {
                            (None, _) => true,
                            (Some(s), Some((symbol, l))) => {
                                *symbol == s.symbol && s.from <= *l && *l <= s.to
                            }
                            (Some(_), None) => false,
                        }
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
            let mut warnings = crate::lint::lint(&program, source);
            warnings.extend(crate::lint::lint_source(source));
            warnings.sort_by_key(|w| w["line"].as_u64().unwrap_or(0));
            for mut w in warnings {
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
                filename,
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
    let mut report = json!({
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
        "source_id": source_id(bundle),
    });
    finish_snapshot(&mut report, opts);
    report
}

/// The change from `previous` to `current`, two snapshots of the same file.
///
/// `previous` must be a full report (`kind: "snapshot"`) of the same `file` and
/// `report_version`; a diff, another file's report, an older report shape or arbitrary JSON is
/// rejected with an explanation, because comparing against it would report errors as new or
/// closed that never changed.
///
/// * `new`: in `current` only, and `previous` had checked that phase to the end;
/// * `first_seen`: in `current` only, but `previous` was cut short (a parse error, or
///   `--max-errors`) and may simply not have listed it;
/// * `closed`: in `previous` only, and `current` checked its phase to the end;
/// * `unknown`: in `previous` only, but `current` did not recheck its phase completely;
/// * `ambiguous`: a diagnostic repeated in one symbol whose instance count changed. Instances
///   are numbered in order (`-2`, `-3`), so the ids cannot tell which instance was fixed or
///   added: the group appears here with its counts only, and none of its instances is listed
///   as new, closed or unchanged. Read the full report's lines instead.
pub fn diff_reports(previous: &Json, current: &Json) -> Result<Json, String> {
    if !previous.is_object() || (previous["kind"].is_null() && previous["report_version"].is_null())
    {
        return Err("it is not a check report (no kind and no report_version)".into());
    }
    if previous["kind"] == "diff" {
        return Err("it is a diff, not a full report; save full reports with --save-report and pass one of those".into());
    }
    if previous["report_version"] != json!(CHECK_REPORT_VERSION) {
        return Err(format!(
            "it has report_version {}, this ahsare writes {CHECK_REPORT_VERSION}; check again without --since to get a new full report",
            previous["report_version"]
        ));
    }
    if previous["kind"] != "snapshot" || !previous["diagnostics"].is_array() {
        return Err("it is not a full check report (no kind \"snapshot\" with diagnostics)".into());
    }
    if previous["file"] != current["file"] {
        return Err(format!(
            "it is the report of {}, not of {}",
            previous["file"], current["file"]
        ));
    }
    let diags =
        |r: &Json| -> Vec<Json> { r["diagnostics"].as_array().cloned().unwrap_or_default() };
    let id = |d: &Json| d["id"].as_str().unwrap_or("").to_string();
    let (before, after) = (diags(previous), diags(current));
    let before_ids: Vec<String> = before.iter().map(id).collect();
    let after_ids: Vec<String> = after.iter().map(id).collect();
    // Whether `report` checked the phase of diagnostic `d` to the end.
    let rechecked = |report: &Json, d: &Json| -> bool {
        let phases: Vec<&str> = report["completed_phases"]
            .as_array()
            .map(|a| a.iter().filter_map(Json::as_str).collect())
            .unwrap_or_default();
        let truncated = report["truncated"].as_bool().unwrap_or(true);
        let phase = d["phase"]
            .as_str()
            .unwrap_or(if d["kind"] == "parse" || d["kind"] == "lex" {
                "parse"
            } else {
                "check"
            });
        phases.contains(&phase) && !(phase == "check" && truncated)
    };
    let count = |ids: &[String], base: &str| ids.iter().filter(|i| base_id(i) == base).count();
    let mut bases: Vec<&str> = before_ids
        .iter()
        .chain(&after_ids)
        .map(|i| base_id(i))
        .collect();
    bases.sort_unstable();
    bases.dedup();
    let mut ambiguous_bases: Vec<&str> = Vec::new();
    let ambiguous: Vec<Json> = bases
        .into_iter()
        .filter_map(|base| {
            let (b, a) = (count(&before_ids, base), count(&after_ids, base));
            let changed = b > 0 && a > 0 && b != a;
            if changed {
                ambiguous_bases.push(base);
            }
            changed.then(|| json!({ "id": base, "before": b, "after": a }))
        })
        .collect();
    let settled = |i: &String| !ambiguous_bases.contains(&base_id(i));
    let (mut new, mut first_seen) = (Vec::new(), Vec::new());
    for d in after
        .iter()
        .filter(|d| !before_ids.contains(&id(d)) && settled(&id(d)))
    {
        if rechecked(previous, d) {
            new.push(d.clone());
        } else {
            first_seen.push(d.clone());
        }
    }
    let (mut closed, mut unknown) = (Vec::new(), Vec::new());
    for d in before
        .iter()
        .filter(|d| !after_ids.contains(&id(d)) && settled(&id(d)))
    {
        if rechecked(current, d) {
            closed.push(json!(id(d)));
        } else {
            unknown.push(json!(id(d)));
        }
    }
    let unchanged = after_ids
        .iter()
        .filter(|a| before_ids.contains(a) && settled(a))
        .count();
    Ok(json!({
        "kind": "diff",
        "report_version": CHECK_REPORT_VERSION,
        "ahsare_version": env!("CARGO_PKG_VERSION"),
        "file": current["file"],
        "previous_report_id": previous["report_id"],
        "report_id": current["report_id"],
        "previous_source_id": previous["source_id"],
        "source_id": current["source_id"],
        "source_changed": previous["source_id"] != current["source_id"],
        "ok": current["ok"],
        "executed": current["executed"],
        "complete": current["complete"],
        "truncated": current["truncated"],
        "completed_phases": current["completed_phases"],
        "counts": current["counts"],
        "new": new,
        "first_seen": first_seen,
        "closed": closed,
        "unknown": unknown,
        "ambiguous": ambiguous,
        "unchanged": unchanged,
        "suppressed": current["suppressed"],
    }))
}

#[cfg(test)]
mod tests {
    use super::check_report;

    /// The diff of two reports that are valid inputs for it.
    fn diff_reports_ok(
        previous: &serde_json::Value,
        current: &serde_json::Value,
    ) -> serde_json::Value {
        super::diff_reports(previous, current).expect("both are snapshots of one file")
    }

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
        assert_eq!(r["limits"]["loop_iterations"], 1_000_000);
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
    fn ids_see_the_same_path_however_it_was_spelt() {
        let id_text = super::id_text;
        assert_eq!(id_text("lib/geo.ahs", ""), "lib/geo.ahs");
        assert_eq!(id_text("/p/proj/lib/geo.ahs", "/p/proj"), "lib/geo.ahs");
        assert_eq!(id_text("proj/lib/geo.ahs", "proj"), "lib/geo.ahs");
        // Windows: backslashes, and the verbatim prefix of canonical paths.
        assert_eq!(
            id_text("C:\\p\\proj\\lib\\geo.ahs", "C:\\p\\proj"),
            "lib/geo.ahs"
        );
        assert_eq!(
            id_text("\\\\?\\C:\\p\\proj\\lib/geo.ahs", "\\\\?\\C:\\p\\proj"),
            "lib/geo.ahs"
        );
        assert_eq!(id_text("lib\\geo.ahs", ""), "lib/geo.ahs");
        assert_eq!(
            id_text(
                "error in \\\\?\\C:\\p\\proj\\lib\\geo.ahs line 2",
                "C:\\p\\proj"
            ),
            "error in lib/geo.ahs line 2"
        );
    }

    #[test]
    fn diagnostic_ids_survive_moved_lines_and_diffs_show_only_changes() {
        let before = check_report("print(nope)\nprint(other)\n", "t.ahs");
        let after = check_report("print(1)\nprint(nope)\n", "t.ahs");
        assert_eq!(
            before["diagnostics"][0]["id"],
            after["diagnostics"][0]["id"]
        );
        let diff = diff_reports_ok(&before, &after);
        assert_eq!(diff["new"].as_array().unwrap().len(), 0);
        assert_eq!(diff["closed"].as_array().unwrap().len(), 1);
        assert_eq!(diff["unchanged"], 1);
        let fixed = check_report("print(1)\n", "t.ahs");
        let diff = diff_reports_ok(&after, &fixed);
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
        // Which copy was fixed cannot be told from ids: the change is reported as a count.
        let diff = diff_reports_ok(&two, &one);
        assert_eq!(diff["closed"].as_array().unwrap().len(), 0, "{diff}");
        assert_eq!(diff["ambiguous"][0]["before"], 2, "{diff}");
        let back = diff_reports_ok(&one, &two);
        assert_eq!(back["new"].as_array().unwrap().len(), 0, "{back}");
        assert_eq!(back["ambiguous"][0]["after"], 2, "{back}");
        // The same error in two functions: fixing one closes exactly one.
        let both = check_report("f():\n    print(nope)\ng():\n    print(nope)\n", "t.ahs");
        let fixed_f = check_report("f():\n    print(1)\ng():\n    print(nope)\n", "t.ahs");
        assert_ne!(ids(&both)[0], ids(&both)[1]);
        let diff = diff_reports_ok(&both, &fixed_f);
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
        let diff = diff_reports_ok(&first, &broken);
        assert_eq!(diff["closed"].as_array().unwrap().len(), 0, "{diff}");
        assert_eq!(diff["unknown"].as_array().unwrap().len(), 3, "{diff}");
        // A fourth error ahead of them pushes one past --max-errors: it is unknown too.
        let more = check_report(&format!("fn z():\n    print(x0)\n{three}"), "t.ahs");
        assert_eq!(more["truncated"], true, "{more}");
        assert_eq!(more["complete"], false);
        let diff = diff_reports_ok(&first, &more);
        assert_eq!(diff["closed"].as_array().unwrap().len(), 0, "{diff}");
        assert_eq!(diff["unknown"].as_array().unwrap().len(), 1, "{diff}");
        assert_eq!(diff["new"].as_array().unwrap().len(), 1, "{diff}");
        // A complete report closes what it no longer lists.
        let fixed = check_report("fn a():\n    print(1)\n", "t.ahs");
        let diff = diff_reports_ok(&first, &fixed);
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

    #[test]
    fn a_diff_only_accepts_a_full_report_of_the_same_file() {
        let first = check_report("print(nope)\n", "t.ahs");
        assert_eq!(first["kind"], "snapshot");
        assert_eq!(first["counts"]["errors"], 1);
        assert!(first["report_id"].as_str().unwrap().starts_with("report-"));
        let again = check_report("print(nope)\n", "t.ahs");
        assert_eq!(first["report_id"], again["report_id"]);
        let diff = diff_reports_ok(&first, &again);
        assert_eq!(diff["kind"], "diff");
        assert_eq!(diff["unchanged"], 1);
        assert_eq!(diff["previous_report_id"], first["report_id"]);
        assert_eq!(diff["executed"], false);
        assert_eq!(diff["completed_phases"], first["completed_phases"]);

        let refuse = |previous: serde_json::Value, why: &str| {
            let err = super::diff_reports(&previous, &again).unwrap_err();
            assert!(err.contains(why), "{err}");
        };
        // Chaining a diff would report the unchanged error as new.
        refuse(diff, "is a diff");
        refuse(serde_json::json!({}), "not a check report");
        refuse(serde_json::json!([1, 2]), "not a check report");
        refuse(
            check_report("print(nope)\n", "other.ahs"),
            "report of \"other.ahs\"",
        );
        let mut old = first.clone();
        old["report_version"] = serde_json::json!(4);
        refuse(old, "report_version 4");
        let mut stripped = first.clone();
        stripped.as_object_mut().unwrap().remove("diagnostics");
        refuse(stripped, "not a full check report");
    }

    #[test]
    fn errors_an_incomplete_baseline_could_not_list_are_first_seen() {
        let three = "fn a():\n    print(x1)\nfn b():\n    print(x2)\nfn c():\n    print(x3)\n";
        // The baseline stopped at a syntax error: its check errors were never looked for.
        let broken = check_report(&format!("{three}fn d(:\n"), "t.ahs");
        let fixed_syntax = check_report(three, "t.ahs");
        let diff = diff_reports_ok(&broken, &fixed_syntax);
        assert_eq!(diff["new"].as_array().unwrap().len(), 0, "{diff}");
        assert_eq!(diff["first_seen"].as_array().unwrap().len(), 3, "{diff}");
        assert_eq!(diff["closed"].as_array().unwrap().len(), 1, "{diff}");
        // From a complete baseline, a freshly written error is new.
        let added = check_report(&format!("{three}print(x4)\n"), "t.ahs");
        let one = check_report("fn a():\n    print(x1)\n", "t.ahs");
        let diff = diff_reports_ok(
            &one,
            &check_report("fn a():\n    print(x1)\nprint(x4)\n", "t.ahs"),
        );
        assert_eq!(diff["new"].as_array().unwrap().len(), 1, "{diff}");
        assert_eq!(diff["first_seen"].as_array().unwrap().len(), 0, "{diff}");
        assert_eq!(added["truncated"], true);
    }

    #[test]
    fn a_changed_count_of_repeated_diagnostics_is_ambiguous() {
        // Removing the FIRST of two identical errors renumbers the second: the ids alone would
        // say the second closed. The diff flags the base id so the agent reads the lines.
        let two = check_report("f():\n    print(nope)\n    print(nope)\nf()\n", "t.ahs");
        let first_removed = check_report("f():\n    print(1)\n    print(nope)\nf()\n", "t.ahs");
        let diff = diff_reports_ok(&two, &first_removed);
        let amb = diff["ambiguous"].as_array().unwrap();
        assert_eq!(amb.len(), 1, "{diff}");
        assert_eq!(amb[0]["before"], 2);
        assert_eq!(amb[0]["after"], 1);
        let base = amb[0]["id"].as_str().unwrap();
        assert_eq!(first_removed["diagnostics"][0]["id"], base);
        // The ids alone would call `-2` closed and the survivor unchanged; neither is known.
        assert_eq!(diff["closed"].as_array().unwrap().len(), 0, "{diff}");
        assert_eq!(diff["unchanged"], 0, "{diff}");
        // An unchanged count is not ambiguous.
        let diff = diff_reports_ok(&two, &two.clone());
        assert_eq!(diff["ambiguous"].as_array().unwrap().len(), 0);
        assert_eq!(
            super::base_id("unknown_symbol-0123456789ab-12"),
            "unknown_symbol-0123456789ab"
        );
        assert_eq!(
            super::base_id("unknown_symbol-0123456789ab"),
            "unknown_symbol-0123456789ab"
        );
    }

    #[test]
    fn removing_the_first_middle_or_last_copy_closes_nothing_for_certain() {
        let opts = super::CheckOptions {
            native: false,
            max_errors: 10,
        };
        let check = |src: &str| super::check_report_with(src, "t.ahs", &opts);
        let three = check(
            "f():\n    print(nope)\n    print(nope)\n    print(nope)\n    print(gone)\nf()\n",
        );
        for line in 1..=3 {
            let mut lines = [
                "f():",
                "    print(nope)",
                "    print(nope)",
                "    print(nope)",
            ];
            lines[line] = "    print(1)";
            let src = format!("{}\n    print(gone)\nf()\n", lines.join("\n"));
            let two = check(&src);
            let diff = diff_reports_ok(&three, &two);
            assert_eq!(diff["ambiguous"][0]["before"], 3, "copy {line}: {diff}");
            assert_eq!(diff["ambiguous"][0]["after"], 2, "copy {line}: {diff}");
            assert_eq!(
                diff["closed"].as_array().unwrap().len(),
                0,
                "copy {line}: {diff}"
            );
            assert_eq!(
                diff["new"].as_array().unwrap().len(),
                0,
                "copy {line}: {diff}"
            );
            // The unrelated error is still compared exactly.
            assert_eq!(diff["unchanged"], 1, "copy {line}: {diff}");
            let fixed = check(&src.replace("print(gone)", "print(2)"));
            let diff = diff_reports_ok(&two, &fixed);
            assert_eq!(diff["closed"].as_array().unwrap().len(), 1, "{diff}");
            assert_eq!(diff["unchanged"], 2, "{diff}");
        }
    }

    #[test]
    fn source_id_follows_the_text_while_report_id_follows_the_findings() {
        let one = check_report("print(1)\n", "t.ahs");
        let two = check_report("print(2)\n", "t.ahs");
        let commented = check_report("# note\nprint(1)\n", "t.ahs");
        assert_eq!(one["report_id"], two["report_id"]);
        assert_ne!(one["source_id"], two["source_id"]);
        assert_ne!(one["source_id"], commented["source_id"]);
        assert_eq!(
            one["source_id"],
            check_report("print(1)\n", "t.ahs")["source_id"]
        );
        assert!(one["source_id"].as_str().unwrap().starts_with("source-"));
        let diff = diff_reports_ok(&one, &two);
        assert_eq!(diff["source_changed"], true);
        assert_eq!(diff["previous_source_id"], one["source_id"]);
        assert_eq!(diff_reports_ok(&one, &one.clone())["source_changed"], false);
    }

    #[test]
    fn source_id_covers_imported_files_but_not_where_the_project_lives() {
        let root = std::env::temp_dir().join(format!("ahsare_srcid_{}", std::process::id()));
        let report = |dir: &std::path::Path, lib: &str| {
            std::fs::create_dir_all(dir).unwrap();
            std::fs::write(dir.join("lib.ahs"), lib).unwrap();
            std::fs::write(
                dir.join("main.ahs"),
                "import \"lib.ahs\"\nprint(twice(2))\n",
            )
            .unwrap();
            let opts = super::CheckOptions::default();
            super::check_report_file_with(&dir.join("main.ahs"), &opts)
        };
        let a = report(&root.join("a"), "fn twice(n) = n * 2\n");
        let b = report(&root.join("b"), "fn twice(n) = n * 2\n");
        let c = report(&root.join("a"), "fn twice(n) = n + n\n");
        let _ = std::fs::remove_dir_all(&root);
        assert_eq!(a["ok"], true, "{a}");
        assert_eq!(a["source_id"], b["source_id"]);
        assert_ne!(a["source_id"], c["source_id"]);
        assert_eq!(a["report_id"], c["report_id"]);
    }

    #[test]
    fn suppression_stays_inside_the_block_that_lost_the_name() {
        // `x` set aside in the first `if` explains `print(x)` there, not the one in the second
        // block of the same function, where `x` was never defined.
        let r = check_report(
            "g():\n    if true:\n        x = 1.0 Meter + 2.0 Second\n        print(x)\n    if false:\n        print(x)\n",
            "t.ahs",
        );
        let kinds: Vec<(&str, u64)> = r["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .map(|d| (d["kind"].as_str().unwrap(), d["line"].as_u64().unwrap()))
            .collect();
        assert_eq!(
            kinds,
            [("dimension_mismatch", 3), ("unknown_symbol", 6)],
            "{r}"
        );
        assert_eq!(r["suppressed"], 1);
    }
}
