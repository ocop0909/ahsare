//! Execution tracer and call-tree profiler for Ahsare programs.

use crate::interpreter::AhsareInterpreter;
use crate::{LangError, Value};
use std::time::Instant;

/// Maximum number of trace events captured per traced run to bound memory under deep recursion.
pub(crate) const MAX_TRACE_EVENTS: usize = 500;

/// Single user-defined function invocation recorded during traced execution.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TraceEvent {
    /// Zero-based call stack depth (`0` for the entry call).
    pub depth: usize,
    /// Name of the invoked user-defined function.
    pub fn_name: String,
    /// Formatted argument values passed into the call.
    pub args: Vec<String>,
    /// Formatted return value produced by the call.
    pub result: String,
    /// Wall-clock duration of the call in microseconds.
    pub elapsed_us: u64,
}

/// Complete execution trace report returned by [`trace_source`].
#[derive(Debug, Clone)]
pub struct TraceReport {
    /// Return value of the entry function (or `Value::Unit` for top-level script execution).
    pub return_value: Value,
    /// Lines emitted via `print` / `println` / `yaz` during execution.
    pub logs: Vec<String>,
    /// Chronological trace of user-defined function calls (capped at 500 events).
    pub events: Vec<TraceEvent>,
    /// Total execution duration in microseconds.
    pub total_us: u64,
}

/// Formats a runtime [`Value`] for trace output without exposing secret-tainted data.
pub(crate) fn format_trace_value(val: &Value) -> String {
    if val.contains_secret() {
        "<secret>".to_string()
    } else {
        val.to_string()
    }
}

/// Parses, checks, and executes `source` with function-call tracing enabled.
///
/// Entry-point selection mirrors `ahsare run`: `ana` if present, otherwise `main`,
/// otherwise the first declared function, or top-level statements if present.
pub fn trace_source(source: &str) -> Result<TraceReport, LangError> {
    let total_start = Instant::now();
    let mut interp = AhsareInterpreter::from_source_traced(source)?;

    let return_value = if interp.has_fn("ana") {
        interp.eval_fn("ana", &[])?
    } else if interp.has_fn("main") {
        interp.eval_fn("main", &[])?
    } else if !interp.has_top_stmts() {
        if let Some(first_fn) = interp.first_fn_name().map(str::to_string) {
            interp.eval_fn(&first_fn, &[])?
        } else {
            Value::Unit
        }
    } else {
        Value::Unit
    };

    let total_us = total_start.elapsed().as_micros() as u64;
    let logs = interp.logs().to_vec();
    let events = interp.take_trace_events();

    Ok(TraceReport {
        return_value,
        logs,
        events,
        total_us,
    })
}
