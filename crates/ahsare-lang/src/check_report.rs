//! Machine-readable static check (`ahsare check --json`) for editors and AI agents.
//!
//! The report is produced without running the program: it lexes, parses and statically checks
//! the source, lists its declarations, and says whether `ahsare build` can compile it natively.
//! An agent can read the first error's kind, line and message, fix it and check again, without
//! parsing human-oriented diagnostics.

use crate::ast::{Program, TypeAnn};
use crate::modules::{load_bundle, SourceBundle};
use crate::{checker, lexer, parser, value, LangError};
use serde_json::{json, Value as Json};
use std::path::Path;

/// Version of the report's JSON shape; bumped when fields change meaning or disappear.
pub const CHECK_REPORT_VERSION: u32 = 2;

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

fn native_build(source: &str, filename: &str) -> Json {
    match crate::emit_general_c99(source, filename) {
        Ok(c) => json!({
            "supported": true,
            "backend": if c.contains("dynamic runtime") { "runtime" } else { "typed" },
            "reason": Json::Null,
        }),
        Err(e) => json!({
            "supported": false,
            "backend": Json::Null,
            "reason": e.to_string(),
        }),
    }
}

/// Statically checks `source` and returns the JSON report (the program is not executed).
/// `import` lines are not resolved here; use [`check_report_file`] for programs on disk.
pub fn check_report(source: &str, filename: &str) -> Json {
    check_bundle(&SourceBundle::single(filename, source))
}

/// Loads `path` with its imported modules and returns the JSON report for the whole program.
/// Every `line` in the report is paired with the `file` it belongs to.
pub fn check_report_file(path: &Path) -> Json {
    match load_bundle(path) {
        Ok(bundle) => check_bundle(&bundle),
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
                    "severity": "error",
                    "kind": kind,
                    "file": e.file,
                    "line": if e.line == 0 { Json::Null } else { json!(e.line) },
                    "message": message,
                    "help": help,
                }],
                "declarations": Json::Null,
                "native_build": Json::Null,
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

fn check_bundle(bundle: &SourceBundle) -> Json {
    let source = bundle.source.as_str();
    let filename = bundle.entry();
    let program = lexer::lex(source).and_then(|tokens| parser::parse(&tokens));
    let (ok, diagnostics, decls, native) = match program {
        Err(e) => (false, vec![diagnostic(&e, None)], Json::Null, Json::Null),
        Ok(program) => {
            let decls = declarations(&program);
            match checker::check_program(&program) {
                Err(e) => {
                    let line = Some(checker::last_checked_line()).filter(|l| *l > 0);
                    (false, vec![diagnostic(&e, line)], decls, Json::Null)
                }
                Ok(()) => (true, Vec::new(), decls, native_build(source, filename)),
            }
        }
    };
    let mut diagnostics = Json::Array(diagnostics);
    let mut decls = decls;
    relocate_lines(&mut diagnostics, bundle);
    relocate_lines(&mut decls, bundle);
    demangle_strings(&mut diagnostics, bundle);
    demangle_strings(&mut decls, bundle);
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
        "declarations": decls,
        "native_build": native,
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
}
