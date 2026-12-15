//! The execution profile shared by every Ahsare engine: the interpreter, the Cranelift JIT,
//! the statically typed C backend and the dynamic C runtime all enforce these limits with the
//! same error messages, so one program reaches the same result (value or error) on each.
//!
//! * **Call depth:** at most [`MAX_CALL_DEPTH`] active frames, counting the root frame (the
//!   script's top-level statements, or the entry function `main` / `ana`). The next call
//!   fails with `Maximum call depth (1000) exceeded calling `f``. This is the depth Python
//!   allows by default, so recursion written from habit (a recursive-descent parser, a
//!   depth-first search of a few hundred levels) runs as written.
//! * **Loops:** one execution of a `while` or `for` loop runs its body at most
//!   [`MAX_LOOP_ITERATIONS`] times; the next iteration fails with
//!   `Loop iteration limit (10000000) exceeded`. The limit stops a loop that never ends (in
//!   about a second) and is the size of the largest list, so a loop over any list fits.
//! * **Built collections:** a range value `a..b` used as a list holds at most
//!   [`MAX_BUILT_LEN`] elements (`Range size exceeds limit (10000000)`), like every list a
//!   built-in builds. A `for` loop over a range builds nothing and is bound by the loop limit.
//! * **Expression nesting** ([`MAX_EVAL_DEPTH`]) bounds the interpreter's native stack. The
//!   JIT hands programs that could reach it back to the interpreter; the C backends have no
//!   such limit, so deeply nested expressions are one documented difference.
//! * **The browser build** runs on the stack the browser gives a page, which is smaller and
//!   not ours to size: it uses [`MAX_CALL_DEPTH`] 200 and [`MAX_EVAL_DEPTH`] 1000 and stops
//!   deeper recursion with the same error messages. Measured in Node 22 (a 984 KiB stack, as
//!   in Chrome): a block function with a loop, an `if` and a `try` around its recursive call
//!   reaches about 2000 evaluations on a page's first run, so 1000 leaves half the stack.
//!   That is the second documented difference.
//!
//! `ahsare profile` prints this profile; `ahsare check --json` reports it as `limits`.

/// Maximum number of active call frames, the root frame included.
pub const MAX_CALL_DEPTH: usize = PROFILE.0;
/// Maximum number of body executions of one loop execution.
pub const MAX_LOOP_ITERATIONS: usize = PROFILE.1;
/// Maximum number of simultaneously active expression/statement evaluations in the
/// interpreter (across nested calls): about 20 per call frame, where a call of a block
/// function from a loop inside an `if` uses about eight.
pub const MAX_EVAL_DEPTH: usize = PROFILE.2;
/// Maximum number of elements of a list that one operation builds.
pub const MAX_BUILT_LEN: usize = 10_000_000;

/// (call depth, loop iterations, evaluation nesting) of the command and of compiled programs.
pub const NATIVE_PROFILE: (usize, usize, usize) = (1000, 10_000_000, 20_000);
/// The limits of this build.
#[cfg(all(not(test), not(target_arch = "wasm32")))]
const PROFILE: (usize, usize, usize) = NATIVE_PROFILE;
/// The browser build (see the module text).
#[cfg(all(not(test), target_arch = "wasm32"))]
const PROFILE: (usize, usize, usize) = (200, 10_000_000, 1_000);
/// This crate's unit tests run programs up to each limit on every engine, in a debug build
/// and on the 2 MiB stack of a test thread. They compile with a small profile so that stays
/// quick; the code that enforces the limits is the same. The real numbers are tested from
/// outside: `scripts/native_equivalence.py`, `web/test.mjs` and the command-line tests.
#[cfg(test)]
const PROFILE: (usize, usize, usize) = (64, 1_000_000, 400);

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
