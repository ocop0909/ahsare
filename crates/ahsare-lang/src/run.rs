//! Running a program the way `ahsare run` does, for every host (the CLI, the browser build):
//! top-level statements first, then the entry function `ana`/`main` if there is one, else
//! the first function without parameters when the top level printed nothing.

use crate::{AhsareInterpreter, LangError, Value};

/// What one run produced.
#[derive(Debug)]
pub struct ProgramRun {
    /// The lines printed, in order, also those printed before an error.
    pub stdout: Vec<String>,
    /// The entry function's return value (`Unit` when there is none).
    pub return_value: Value,
    /// The error that stopped the program, if any.
    pub error: Option<LangError>,
    /// The source line the error came from, when it is known: the statement that failed at
    /// run time, or the statement the checker rejected.
    pub error_line: Option<usize>,
    /// What the interpreter recorded about the error on its way out: the values the failing
    /// line worked with and the calls that led to it (see [`crate::SourceBundle::format_repair`]).
    pub fault: Option<crate::Fault>,
    /// Runtime errors a `try` block took, when [`crate::set_caught_reported`] is on, and how
    /// many more there were.
    pub caught: (Vec<crate::CaughtError>, usize),
}

/// Runs `source` (one file, its imports already joined) on the interpreter.
pub fn run_source(source: &str) -> ProgramRun {
    let mut interp = match AhsareInterpreter::from_source_keeping_output(source) {
        Ok(interp) => interp,
        Err((e, printed)) => {
            return ProgramRun {
                stdout: printed,
                return_value: Value::Unit,
                error: Some(e),
                error_line: crate::error::fault_line(),
                fault: crate::fault::take(),
                caught: crate::fault::take_caught(),
            }
        }
    };
    let module = interp.lower_to_binary_ast("run_mod");
    let entry = if module.functions.iter().any(|f| f.name == "ana") {
        Some("ana".to_string())
    } else if module.functions.iter().any(|f| f.name == "main") {
        Some("main".to_string())
    } else if interp.logs().is_empty() {
        module
            .functions
            .first()
            .filter(|f| f.params.is_empty() && !crate::desugar::generated_fn(&f.name))
            .map(|f| f.name.clone())
    } else {
        None
    };
    let (return_value, error) = match entry {
        Some(name) => match interp.eval_fn(&name, &[]) {
            Ok(v) => (v, None),
            Err(e) => (Value::Unit, Some(e)),
        },
        None => (Value::Unit, None),
    };
    let error_line = error.as_ref().and_then(|_| crate::error::fault_line());
    let fault = error.as_ref().and_then(|_| crate::fault::take());
    ProgramRun {
        stdout: interp.logs().to_vec(),
        return_value,
        error,
        error_line,
        fault,
        caught: crate::fault::take_caught(),
    }
}
