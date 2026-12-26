//! Bilingual (Turkish & English) lexer, indentation/colon parser, static type/unit/secret
//! checker, live state-preserving interpreter, UI renderer, route dispatcher, and `.ahsr`
//! binary AST lowerer for the Ahsare programming language.

mod aot;
mod aot_dyn;
mod ast;
mod bigint;
mod case_map;
mod check_report;
mod checker;
mod contracts;
mod desugar;
mod det_math;
mod dict;
#[cfg(not(target_arch = "wasm32"))]
pub mod disk;
mod effects;
mod error;
mod eval;
mod fault;
mod formatter;
mod habit_anyall;
mod habit_calls;
mod habit_dict;
mod habit_lift;
mod habit_loopvar;
mod habit_ops;
mod habit_py;
mod habit_set;
mod habits;
mod hints;
mod interpreter;
#[cfg(feature = "jit")]
mod jit;
mod json_numbers;
mod lexer;
pub mod limits;
mod lint;
mod list;
mod lookahead;
mod lower;
mod map_keys;
mod modules;
mod native_run;
pub mod packages;
mod par;
mod parser;
mod prove;
mod prove_faults;
mod prove_report;
mod prove_solver;
mod pybytes;
mod pyfmt;
mod pylib;
mod pyre;
mod pyrt;
mod pysys;
mod repair;
mod resolve;
mod run;
mod scopes;
pub mod stack;
mod stdlib;
#[cfg(not(target_arch = "wasm32"))]
mod tape;
mod text;
mod tools;
mod tracer;
mod ui;
mod value;
mod vm;
mod vmjit;
#[cfg(all(feature = "jit", not(target_arch = "wasm32")))]
mod vmjit_cg;
mod why;

/// The one-page language reference `ahsare guide` prints (docs/QUICK_REFERENCE.md). Its
/// program is run by the test suite and prints what the page says.
pub const QUICK_REFERENCE: &str = include_str!("quick_reference.md");

pub use ahsare_ast::{AstModule, CapabilityMask, DimVec, NodeHash};
pub use aot::{
    compile_general_native, emit_general_c99, set_quick_native_build, AotBuildReport, NativeBackend,
};
pub use check_report::{
    capabilities, check_report, check_report_file, check_report_file_with, check_report_with,
    diff_reports, warnings, CheckOptions, CAPABILITIES_SCHEMA, CHECK_REPORT_VERSION,
    VERIFY_REPORT_VERSION,
};
pub use contracts::{
    test_source, Counterexample, ExampleResult, FunctionResult, TestOptions, TestReport,
    TEST_REPORT_VERSION,
};
pub use desugar::{set_contracts_checked, set_proved_known, set_proved_skipped, take_proved_found};
pub use error::LangError;
pub use fault::{set_caught_reported, CaughtError, Fault, FaultFrame, FaultValue, Role};
pub use prove_report::{
    proof_race_allowed, prove_source, proved_lines_text, with_example_lines, FaultReport, LoopEnd,
    ProveOptions, ProveReport, ProvedFunction, ProvedLine, UnnoticedFault, PROVE_REPORT_VERSION,
};

/// Source line of the statement the last failed check or run on this thread stopped at,
/// when it is known (see [`ProgramRun::error_line`]).
pub fn last_error_line() -> Option<usize> {
    error::fault_line()
}
/// What the interpreter recorded about the last uncaught error on this thread: the values of
/// the failing line and the calls that led to it (see [`ProgramRun::fault`]).
pub fn last_fault() -> Option<Fault> {
    fault::take()
}
pub use dict::Dict;
pub use formatter::format_source;
pub use interpreter::AhsareInterpreter;
#[cfg(feature = "jit")]
pub use jit::{jit_run, JitOutcome, JitRun};
pub use json_numbers::to_text as json_text;
pub use lexer::{has_python_rules, source_for_path, PYTHON_RULES_LINE};
pub use lookahead::{set_tool_lookahead, ToolAheadHost, ANSWER_KEY};
pub use modules::{
    bundle_from, load_bundle, load_bundle_text, ModuleError, SourceBundle, MAX_MODULES,
};
pub use native_run::{native_run_refusal, PARENT_PID_ENV, SHOW_RETURN_ENV};
pub use pyrt::{program_args_now, set_program_args, set_program_stdin};
pub use run::{run_and_ask, run_source, set_run_ends_process, ProgramRun};
pub use text::Text;
pub use tools::{
    set_file_access, set_tool_host, tool_call_sites, ArgKind, ToolCallSite, ToolError, ToolHost,
};
pub use tracer::{trace_source, TraceEvent, TraceReport};
pub use ui::UiNode;
pub use value::{List, ListView, Record, Value};
pub use why::About;

#[cfg(test)]
mod aot_dyn_tests;

#[cfg(test)]
mod aot_dyn_fast_tests;

#[cfg(test)]
mod case_map_tests;

#[cfg(test)]
mod fuzz_tests;

#[cfg(all(test, feature = "jit"))]
mod jit_tests;

#[cfg(test)]
mod prove_fuzz_tests;
#[cfg(test)]
mod prove_text_fuzz_tests;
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
mod v11_tests;

#[cfg(test)]
mod v13_tests;

#[cfg(test)]
mod v15_tests;
#[cfg(test)]
mod v16_tests;
#[cfg(test)]
mod v20_tests;
#[cfg(test)]
mod v21_tests;
#[cfg(test)]
mod v22_tests;
#[cfg(test)]
mod v23_tests;
#[cfg(test)]
mod v24_tests;
#[cfg(test)]
mod v25_tests;
#[cfg(test)]
mod v26_tests;
#[cfg(test)]
mod v27_tests;
#[cfg(test)]
mod v28_tests;
#[cfg(test)]
mod v29_tests;
#[cfg(test)]
mod v30_tests;
#[cfg(test)]
mod v31_tests;
#[cfg(test)]
mod v32_tests;
#[cfg(test)]
mod v33_tests;
#[cfg(test)]
mod v34_tests;
#[cfg(test)]
mod v35_tests;
#[cfg(test)]
mod v36_tests;
#[cfg(test)]
mod v37_tests;
#[cfg(test)]
mod v38_tests;
#[cfg(test)]
mod v41_tests;
#[cfg(test)]
mod v4_tests;
#[cfg(test)]
mod v59_tests;
#[cfg(test)]
mod v5_tests;
#[cfg(test)]
mod v60_tests;
#[cfg(test)]
mod v61_tests;
#[cfg(test)]
mod v62_tests;
#[cfg(test)]
mod v63_tests;
#[cfg(test)]
mod v64_tests;
#[cfg(test)]
mod v65_tests;
#[cfg(test)]
mod v66_tests;
#[cfg(test)]
mod v67_tests;
#[cfg(test)]
mod v117_tests;
#[cfg(test)]
mod v120_tests;
#[cfg(test)]
mod v128_tests;
#[cfg(test)]
mod v129_tests;
#[cfg(test)]
mod v133_tests;
#[cfg(test)]
mod v137_tests;
#[cfg(test)]
mod v140_tests;
#[cfg(test)]
mod v143_tests;
#[cfg(test)]
mod v150_tests;
#[cfg(test)]
mod v151_tests;
#[cfg(test)]
mod v155_tests;
#[cfg(test)]
mod v156_tests;
#[cfg(test)]
mod v157_tests;
#[cfg(test)]
mod v163_tests;
#[cfg(test)]
mod v166_tests;
#[cfg(test)]
mod v169_tests;
#[cfg(test)]
mod v172_tests;
#[cfg(test)]
mod v176_tests;
#[cfg(test)]
mod v179_tests;
#[cfg(test)]
mod v184_tests;
#[cfg(test)]
mod v191_tests;
#[cfg(test)]
mod v192_tests;
#[cfg(test)]
mod v197_tests;
#[cfg(test)]
mod v201_tests;
#[cfg(test)]
mod v203_tests;
#[cfg(test)]
mod v204_tests;
#[cfg(test)]
mod v165_tests;
#[cfg(test)]
mod v168_tests;
#[cfg(test)]
mod v171_tests;
#[cfg(test)]
mod v178_tests;
#[cfg(test)]
mod v180_tests;
#[cfg(test)]
mod v181_tests;
#[cfg(test)]
mod v185_tests;
#[cfg(test)]
mod v186_tests;
#[cfg(test)]
mod v173_tests;
#[cfg(test)]
mod v175_tests;
#[cfg(test)]
mod v177_tests;
#[cfg(test)]
mod v125_tests;
#[cfg(test)]
mod v164_tests;
#[cfg(test)]
mod v182_tests;
#[cfg(test)]
mod v183_tests;
#[cfg(test)]
mod v187_tests;
#[cfg(test)]
mod v188_tests;
#[cfg(test)]
mod v189_tests;
#[cfg(test)]
mod v190_tests;
#[cfg(test)]
mod v193_tests;
#[cfg(test)]
mod v199_tests;
#[cfg(test)]
mod v205_tests;
#[cfg(test)]
mod v194_tests;
#[cfg(test)]
mod v196_tests;
#[cfg(test)]
mod v198_tests;
#[cfg(test)]
mod v200_tests;
#[cfg(test)]
mod v202_tests;
#[cfg(test)]
mod v69_tests;
#[cfg(test)]
mod v71_tests;
#[cfg(test)]
mod v73_tests;
#[cfg(test)]
mod v74_tests;
#[cfg(test)]
mod v75_tests;
#[cfg(test)]
mod v76_tests;
#[cfg(test)]
mod v77_tests;
#[cfg(test)]
mod v79_tests;
#[cfg(test)]
mod v80_tests;
#[cfg(test)]
mod v81_tests;
#[cfg(test)]
mod v82_tests;
#[cfg(test)]
mod v83_tests;
#[cfg(test)]
mod v84_tests;
#[cfg(test)]
mod v85_tests;
#[cfg(test)]
mod v86_tests;
#[cfg(test)]
mod v87_tests;
#[cfg(test)]
mod v89_tests;
#[cfg(test)]
mod v90_tests;
#[cfg(test)]
mod v91_tests;
#[cfg(test)]
mod v94_tests;
#[cfg(test)]
mod v96_tests;
#[cfg(test)]
mod v97_tests;
#[cfg(test)]
mod v105_tests;
#[cfg(test)]
mod v106_tests;
#[cfg(test)]
mod v107_tests;
#[cfg(test)]
mod v108_tests;
#[cfg(test)]
mod v109_tests;
#[cfg(test)]
mod v110_tests;
#[cfg(test)]
mod v111_tests;
#[cfg(test)]
mod v112_tests;
#[cfg(test)]
mod v113_tests;
#[cfg(test)]
mod v114_tests;
#[cfg(test)]
mod v115_tests;
#[cfg(test)]
mod v118_tests;
#[cfg(test)]
mod v119_tests;
#[cfg(test)]
mod v130_tests;
#[cfg(test)]
mod v131_tests;
#[cfg(test)]
mod v135_tests;
#[cfg(test)]
mod v136_tests;
#[cfg(test)]
mod v139_tests;
#[cfg(test)]
mod v141_tests;
#[cfg(test)]
mod v142_tests;
#[cfg(test)]
mod v144_tests;
#[cfg(test)]
mod v145_tests;
#[cfg(test)]
mod v147_tests;
#[cfg(test)]
mod v152_tests;
#[cfg(test)]
mod v158_tests;
#[cfg(test)]
mod v160_tests;
#[cfg(test)]
mod v170_tests;
#[cfg(test)]
mod v162_tests;
#[cfg(test)]
mod v174_tests;
#[cfg(all(test, feature = "jit", not(target_arch = "wasm32")))]
mod vmjit_tests;
