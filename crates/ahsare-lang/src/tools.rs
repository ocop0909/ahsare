//! Tool calls: `tool("server.name", {"key": value})` (docs/DESIGN_V13.md).
//!
//! A program reaches the world outside it in two ways only: the file built-ins and `tool`.
//! This crate does neither by itself for a tool: the host that runs the program (the `ahsare`
//! command) installs a function that carries a call out, and without one every `tool` call
//! fails. The arguments leave and the result comes back as JSON text, so the host needs
//! nothing of this crate's values. The host can also switch the file built-ins off, which
//! leaves `tool` as the program's only door: that is the sandbox of `ahsare run --sandbox`.
//!
//! Only the interpreter runs `tool`; the JIT hands such a program back and `ahsare build`
//! refuses it.

use crate::ast::{Expr, Program};
use crate::{LangError, Value};
use std::cell::{Cell, RefCell};

/// Why a tool call gave no result.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolError {
    /// What the program (and the model that wrote it) reads.
    pub message: String,
    /// `true` when the whole run has to stop: a limit of the host, a call the host does not
    /// allow, a change that is not in the approved plan. Neither `try` nor `a else b` takes
    /// such an error. `false` for a failure of this one call (the tool said no, a bad
    /// argument), which the program may handle.
    pub fatal: bool,
}

/// Carries one tool call out: the tool's name as the program wrote it and its arguments as
/// the text of a JSON object. Answers the result as JSON text.
pub type ToolHost = Box<dyn FnMut(&str, &str) -> Result<String, ToolError>>;

thread_local! {
    static HOST: RefCell<Option<ToolHost>> = const { RefCell::new(None) };
    static FILES_OFF: Cell<bool> = const { Cell::new(false) };
}

/// Installs (or with `None` removes) what answers the `tool` calls of the programs that run
/// on this thread.
pub fn set_tool_host(host: Option<ToolHost>) {
    HOST.with(|h| *h.borrow_mut() = host);
}

/// `false`: `file_read` and `file_write` fail in the programs that run on this thread.
pub fn set_file_access(on: bool) {
    FILES_OFF.with(|f| f.set(!on));
}

pub(crate) fn files_allowed(fn_name: &str, path: &str) -> Result<(), LangError> {
    if FILES_OFF.with(|f| f.get()) {
        return Err(LangError::RuntimeError(format!(
            "{fn_name} failed for `{path}`: this run has no file access (sandbox); only `tool` calls reach outside"
        )));
    }
    Ok(())
}

/// How a message starts when the host stopped the whole run (see [`ToolError::fatal`]).
pub(crate) const STOPPED: &str = "Tool run stopped";

#[cold]
#[inline(never)]
pub(crate) fn call(name: &str, args_json: &str) -> Result<Value, LangError> {
    // The host is taken out for the call, so a host that runs a program itself finds none.
    let Some(mut host) = HOST.with(|h| h.borrow_mut().take()) else {
        return Err(LangError::RuntimeError(format!(
            "{STOPPED}: no tools are connected, so `tool(\"{name}\", ..)` cannot run; \
             start the program with `ahsare run --tools <config.json>`"
        )));
    };
    let answer = host(name, args_json);
    HOST.with(|h| {
        let mut slot = h.borrow_mut();
        if slot.is_none() {
            *slot = Some(host);
        }
    });
    match answer {
        Ok(json) => crate::interpreter::json_decode_value(&json).map_err(|e| {
            LangError::RuntimeError(format!(
                "Tool `{name}` failed: its result is not JSON ({e})"
            ))
        }),
        Err(e) if e.fatal => Err(LangError::RuntimeError(format!("{STOPPED}: {}", e.message))),
        Err(e) => Err(LangError::RuntimeError(format!(
            "Tool `{name}` failed: {}",
            e.message
        ))),
    }
}

/// The kind of a written-out argument value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArgKind {
    /// `3`
    Int,
    /// `3.5`
    Float,
    /// `true`
    Bool,
    /// `"text"`, with or without `{..}` parts.
    Str,
    /// `[..]` or a comprehension.
    List,
    /// `{..}`
    Map,
    /// Anything whose kind only a run shows: a name, a call, arithmetic.
    Other,
}

/// One `tool(..)` call as the program wrote it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolCallSite {
    /// The source line.
    pub line: usize,
    /// The tool's name, when it is written out as plain text.
    pub name: Option<String>,
    /// The argument keys with the kind of each value, when the arguments are a written-out
    /// map whose keys are plain text. `Some(vec![])` for `tool("name")`.
    pub args: Option<Vec<(String, ArgKind)>>,
}

/// Every `tool(..)` call in `source`, in no particular order, without running anything: what
/// a host compares with the tools it has before the program starts. Empty when the program
/// declares a function named `tool` of its own.
pub fn tool_call_sites(source: &str) -> Result<Vec<ToolCallSite>, LangError> {
    let tokens = crate::lexer::lex(source)?;
    let mut program: Program = crate::parser::parse(&tokens)?;
    if program.functions.iter().any(|f| f.name == "tool") {
        return Ok(Vec::new());
    }
    let mut sites = Vec::new();
    crate::desugar::walk_program_exprs(&mut program, &mut |e| {
        let Expr::Call { name, args, line } = e else {
            return;
        };
        if name != "tool" || args.is_empty() {
            return;
        }
        let tool_name = match &args[0] {
            Expr::StrLit(s, _) => Some(s.clone()),
            _ => None,
        };
        let arg_kinds = match args.get(1) {
            None => Some(Vec::new()),
            Some(Expr::MapLit(pairs, _)) => pairs
                .iter()
                .map(|(k, v)| match k {
                    Expr::StrLit(key, _) => Some((key.clone(), kind_of(v))),
                    _ => None,
                })
                .collect(),
            Some(_) => None,
        };
        sites.push(ToolCallSite {
            line: *line,
            name: tool_name,
            args: arg_kinds,
        });
    });
    sites.sort_by_key(|s| s.line);
    Ok(sites)
}

fn kind_of(e: &Expr) -> ArgKind {
    match e {
        Expr::IntLit(..) => ArgKind::Int,
        Expr::FloatLit(..) => ArgKind::Float,
        Expr::BoolLit(..) => ArgKind::Bool,
        Expr::StrLit(..) | Expr::StrInterp(..) => ArgKind::Str,
        Expr::ListLit(..) | Expr::ListComp { .. } => ArgKind::List,
        Expr::MapLit(..) => ArgKind::Map,
        _ => ArgKind::Other,
    }
}
