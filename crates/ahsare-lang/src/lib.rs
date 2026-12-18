//! Bilingual (Turkish & English) lexer, indentation/colon parser, static type/unit/secret
//! checker, live state-preserving interpreter, UI renderer, route dispatcher, and `.ahsr`
//! binary AST lowerer for the Ahsare programming language.

mod aot;
mod aot_dyn;
mod ast;
mod case_map;
mod check_report;
mod checker;
mod contracts;
mod desugar;
mod effects;
mod error;
mod eval;
mod formatter;
mod hints;
mod interpreter;
#[cfg(feature = "jit")]
mod jit;
mod json_numbers;
mod lexer;
pub mod limits;
mod lint;
mod lower;
mod modules;
pub mod packages;
mod parser;
mod resolve;
mod run;
mod scopes;
pub mod stack;
mod stdlib;
mod tracer;
mod ui;
mod value;
mod vm;

/// The one-page language reference `ahsare guide` prints (docs/QUICK_REFERENCE.md). Its
/// program is run by the test suite and prints what the page says.
pub const QUICK_REFERENCE: &str = include_str!("quick_reference.md");

pub use ahsare_ast::{AstModule, CapabilityMask, DimVec, NodeHash};
pub use aot::{compile_general_native, emit_general_c99, AotBuildReport, NativeBackend};
pub use check_report::{
    capabilities, check_report, check_report_file, check_report_file_with, check_report_with,
    diff_reports, CheckOptions, CAPABILITIES_SCHEMA, CHECK_REPORT_VERSION, VERIFY_REPORT_VERSION,
};
pub use contracts::{
    test_source, Counterexample, ExampleResult, FunctionResult, TestOptions, TestReport,
    TEST_REPORT_VERSION,
};
pub use desugar::set_contracts_checked;
pub use error::LangError;

/// Source line of the statement the last failed check or run on this thread stopped at,
/// when it is known (see [`ProgramRun::error_line`]).
pub fn last_error_line() -> Option<usize> {
    error::fault_line()
}
pub use formatter::format_source;
pub use interpreter::AhsareInterpreter;
#[cfg(feature = "jit")]
pub use jit::{jit_run, JitOutcome, JitRun};
pub use json_numbers::to_text as json_text;
pub use modules::{bundle_from, load_bundle, ModuleError, SourceBundle, MAX_MODULES};
pub use run::{run_source, ProgramRun};
pub use tracer::{trace_source, TraceEvent, TraceReport};
pub use ui::UiNode;
pub use value::{Record, Value};

#[cfg(test)]
mod aot_dyn_tests;

#[cfg(test)]
mod case_map_tests;

#[cfg(test)]
mod fuzz_tests;

#[cfg(all(test, feature = "jit"))]
mod jit_tests;

#[cfg(test)]
mod sharing_tests;

#[cfg(test)]
mod stdlib_tests;

#[cfg(test)]
mod tests;

#[cfg(test)]
mod v2_tests;

#[cfg(test)]
mod v10_tests;
#[cfg(test)]
mod v4_tests;
#[cfg(test)]
mod v5_tests;
