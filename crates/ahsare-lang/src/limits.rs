//! The execution profile shared by every Ahsare engine: the interpreter, the Cranelift JIT,
//! the statically typed C backend and the dynamic C runtime all enforce these limits with the
//! same error messages, so one program reaches the same result (value or error) on each.
//!
//! * **Call depth:** at most [`MAX_CALL_DEPTH`] active frames, counting the root frame (the
//!   script's top-level statements, or the entry function `main` / `ana`). The next call
//!   fails with `Maximum call depth (64) exceeded calling `f``.
//! * **Loops:** one execution of a `while` or `for` loop runs its body at most
//!   [`MAX_LOOP_ITERATIONS`] times; the next iteration fails with
//!   `Loop iteration limit (1000000) exceeded`. A list comprehension over more elements and a
//!   range value `a..b` with more elements fail the same way (`Range size exceeds limit`).
//! * **Expression nesting** ([`MAX_EVAL_DEPTH`]) bounds the interpreter's native stack. The
//!   JIT hands programs that could reach it back to the interpreter; the C backends have no
//!   such limit, so deeply nested expressions are the one documented difference.
//!
//! `ahsare profile` prints this profile; `ahsare check --json` reports it as `limits`.

/// Maximum number of active call frames, the root frame included.
pub const MAX_CALL_DEPTH: usize = 64;
/// Maximum number of body executions of one loop execution.
pub const MAX_LOOP_ITERATIONS: usize = 1_000_000;
/// Maximum number of simultaneously active expression/statement evaluations in the
/// interpreter (across nested calls).
pub const MAX_EVAL_DEPTH: usize = 400;

/// The `#define`s the C backends compile with.
pub(crate) fn c_defines() -> String {
    format!(
        "#define AHS_MAX_CALL_DEPTH {MAX_CALL_DEPTH}\n#define AHS_MAX_LOOP_ITERATIONS {MAX_LOOP_ITERATIONS}\n"
    )
}

/// One-line description of the profile (for `ahsare profile` and reports).
pub fn describe() -> String {
    format!(
        "call depth {MAX_CALL_DEPTH} frames (root included), {MAX_LOOP_ITERATIONS} iterations per \
         loop execution, expression nesting {MAX_EVAL_DEPTH} (interpreter)"
    )
}
