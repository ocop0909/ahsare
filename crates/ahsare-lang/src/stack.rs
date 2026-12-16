//! The native stack the interpreter may use on the current thread.
//!
//! The interpreter walks the program recursively, so the limits of the execution profile
//! ([`crate::limits`]) need native stack: about 20 MiB in an optimized build and about 110 MiB
//! in a debug build for the deepest program the profile allows. A host cannot be asked for
//! that silently, so the interpreter also watches the stack itself:
//!
//! * A host that runs programs on a thread it sized calls [`declare_stack`] at the top of that
//!   thread, or simply runs its work through [`run_with_profile_stack`]. The command-line tool
//!   does this; there the profile's limits are the only limits.
//! * On any other thread the interpreter assumes [`DEFAULT_STACK_BYTES`] and stops a program
//!   that nests deeper with an error (`Evaluation nesting too deep for this thread's stack`),
//!   instead of overflowing the stack of a host that never asked for deep recursion.
//!
//! The browser build has no such measure (WebAssembly code cannot see its call stack); it
//! uses the smaller limits of [`crate::limits`] and its loader reports a stack the browser
//! ends early as an error.

use std::cell::Cell;

/// Stack that covers the execution profile in debug and optimized builds. Only address space
/// is reserved; pages are committed as they are touched.
pub const PROFILE_STACK_BYTES: usize = 256 * 1024 * 1024;

/// Stack the interpreter assumes on a thread whose host declared nothing: a 2 MiB thread
/// (Rust's default for spawned threads) less the host's own frames.
pub const DEFAULT_STACK_BYTES: usize = 2 * 1024 * 1024 - 64 * 1024;

/// Kept free below the declared stack for the frames of one evaluation step and for building
/// the error.
const RESERVE_BYTES: usize = 128 * 1024;

thread_local! {
    /// Lowest stack address the interpreter may reach on this thread; 0 when undeclared.
    static FLOOR: Cell<usize> = const { Cell::new(0) };
}

/// Approximate address of the top of the current stack frame.
#[inline(never)]
pub(crate) fn here() -> usize {
    let marker = 0u8;
    std::hint::black_box(&marker) as *const u8 as usize
}

/// [`here`] for a caller that asks on every evaluation step: compiled into the caller, it
/// gives an address inside the caller's own frame.
#[cfg(not(target_arch = "wasm32"))]
#[inline(always)]
pub(crate) fn here_inline() -> usize {
    let marker = 0u8;
    std::hint::black_box(&marker) as *const u8 as usize
}

/// Declares that the current thread has `bytes` of stack below the caller's frame.
pub fn declare_stack(bytes: usize) {
    let floor = here().saturating_sub(bytes.saturating_sub(RESERVE_BYTES));
    FLOOR.with(|f| f.set(floor.max(1)));
}

/// The floor for an evaluation that starts at the caller's frame.
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
pub(crate) fn floor() -> usize {
    let declared = FLOOR.with(Cell::get);
    if declared != 0 {
        declared
    } else {
        here().saturating_sub(DEFAULT_STACK_BYTES - RESERVE_BYTES)
    }
}

/// Runs `work` on a thread with [`PROFILE_STACK_BYTES`] of stack, declared to the interpreter.
/// Falls back to the current thread (with its own limits) when no thread can be created.
pub fn run_with_profile_stack<R: Send>(work: impl FnOnce() -> R + Send) -> R {
    let mut work = Some(work);
    let done = std::thread::scope(|scope| {
        let handle = std::thread::Builder::new()
            .name("ahsare".into())
            .stack_size(PROFILE_STACK_BYTES)
            .spawn_scoped(scope, || {
                declare_stack(PROFILE_STACK_BYTES);
                (work.take().expect("work runs once"))()
            });
        match handle {
            Ok(h) => match h.join() {
                Ok(value) => Some(value),
                Err(panic) => std::panic::resume_unwind(panic),
            },
            Err(_) => None,
        }
    });
    match done {
        Some(value) => value,
        None => (work.take().expect("the thread never started"))(),
    }
}
