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
    /// The status the program ended itself with (`sys.exit(3)`), when it did; `error` is
    /// `None` then.
    pub exit_status: Option<i32>,
    /// Whether the last line of `stdout` was left without its end (`print(x, end="")`,
    /// `sys.stdout.write("x")` as the last thing written).
    pub unfinished_line: bool,
    /// Whether the program was read and checked, and its first line began to run.
    pub began: bool,
}

impl ProgramRun {
    /// A run that stopped with `error` after printing `stdout`. A program that ended itself
    /// is not an error: its status is kept instead.
    fn stopped(stdout: Vec<String>, return_value: Value, error: Option<LangError>) -> Self {
        let exit_status = error.as_ref().and_then(crate::pyrt::exit_status);
        let error = if exit_status.is_some() { None } else { error };
        let error_line = error.as_ref().and_then(|_| crate::error::fault_line());
        let fault = crate::fault::take().filter(|_| error.is_some());
        ProgramRun {
            stdout,
            return_value,
            error,
            error_line,
            fault,
            caught: crate::fault::take_caught(),
            exit_status,
            unfinished_line: crate::pyrt::take_line_open(),
            began: BEGAN.with(std::cell::Cell::get),
        }
    }
}

/// Runs `source` (one file, its imports already joined) on the interpreter.
pub fn run_source(source: &str) -> ProgramRun {
    BEGAN.with(|b| b.set(false));
    let mut interp = match AhsareInterpreter::from_source_keeping_output(source) {
        Ok(interp) => interp,
        Err((e, printed)) => return ProgramRun::stopped(printed, Value::Unit, Some(e)),
    };
    // The functions as written (not lowered and hashed: only their names and parameters
    // say which one starts the run).
    let functions = interp.functions();
    let entry = if functions.iter().any(|f| f.name == "ana") {
        Some("ana".to_string())
    } else if functions.iter().any(|f| f.name == "main") {
        Some("main".to_string())
    } else if interp.logs().is_empty() {
        functions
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
    let run = ProgramRun::stopped(interp.logs().to_vec(), return_value, error);
    if RUN_ENDS_PROCESS.with(std::cell::Cell::get) {
        // The process ends now: the system takes all its memory back at once, which is far
        // quicker than freeing every list, map and text the program kept one by one.
        std::mem::forget(interp);
    }
    run
}

thread_local! {
    static RUN_ENDS_PROCESS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static BEGAN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The program's first line is about to run.
pub(crate) fn began() {
    BEGAN.with(|b| b.set(true));
}

/// Says that the process ends right after the next [`run_source`] on this thread: the values
/// the program kept are then left to the system instead of being freed one by one. Only for
/// a host that exits after the run (the `ahsare run` command); a host that runs many
/// programs leaves it off.
pub fn set_run_ends_process(on: bool) {
    RUN_ENDS_PROCESS.with(|c| c.set(on));
}

/// Runs a program and tells where the line of its output that holds `about`, or the error it
/// stopped with, came from (docs/DESIGN_V73.md): the run, and the answer or why there is none. `all`: not only
/// what is nearest.
pub fn run_and_ask(
    source: &str,
    about: Option<&str>,
    all: bool,
) -> (ProgramRun, Result<String, String>) {
    crate::why::begin();
    let run = run_source(source);
    let ended = run.error.is_some() || run.exit_status.unwrap_or(0) != 0;
    let about = match about {
        None if ended => crate::About::Error,
        text => crate::About::Text(text.unwrap_or("")),
    };
    let answer = crate::why::answer(about, source, &run.stdout, all);
    crate::why::end();
    (run, answer)
}
