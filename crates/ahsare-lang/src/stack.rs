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

/// Stack the machine-code compiler may need below its caller. Cranelift's optimiser recurses,
/// and an unoptimised build of it keeps frames of more than 100 KiB: five nested rewrites of
/// one comparison took 560 KiB on x86-64, more on other processors.
#[cfg(all(feature = "jit", not(target_arch = "wasm32")))]
const COMPILE_ROOM: usize = if cfg!(debug_assertions) {
    16 * 1024 * 1024
} else {
    2 * 1024 * 1024
};

/// Runs `work` (a call into Cranelift) where it has [`COMPILE_ROOM`] of stack: here when the
/// current thread has that much left, otherwise on a thread of its own. A host's 2 MiB thread
/// is not enough for a debug build of the compiler, and its frames are large enough to step
/// over a guard page, so running out showed as a crash rather than a stack overflow report.
#[cfg(all(feature = "jit", not(target_arch = "wasm32")))]
fn with_compile_room<R: Send>(work: impl FnOnce() -> R + Send) -> R {
    if here().saturating_sub(floor()) >= COMPILE_ROOM {
        return work();
    }
    let mut work = Some(work);
    let done = std::thread::scope(|scope| {
        let handle = std::thread::Builder::new()
            .name("ahsare-compile".into())
            .stack_size(COMPILE_ROOM + RESERVE_BYTES)
            .spawn_scoped(scope, || (work.take().expect("work runs once"))());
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

/// `module.define_function(id, cctx)`, with Cranelift's own work done where it has
/// [`COMPILE_ROOM`] and the code placed in memory by the calling thread. The memory must come
/// from here: a thread of its own allocates from a pool of its own, which can lie more than
/// 2 GiB from the module's other code, past the reach of a call between them.
#[cfg(all(feature = "jit", not(target_arch = "wasm32")))]
pub(crate) fn define_in_room(
    module: &mut cranelift_jit::JITModule,
    id: cranelift_module::FuncId,
    cctx: &mut cranelift_codegen::Context,
) -> Result<(), String> {
    use cranelift_module::Module as _;
    let isa = module.isa();
    with_compile_room(|| {
        let mut plane = cranelift_codegen::control::ControlPlane::default();
        cctx.compile(isa, &mut plane)
            .map(|_| ())
            .map_err(|e| format!("Compilation error: {}", e.inner))
    })?;
    let code = cctx.compiled_code().ok_or("no code was made")?;
    let relocs: Vec<cranelift_module::ModuleReloc> = code
        .buffer
        .relocs()
        .iter()
        .map(|r| cranelift_module::ModuleReloc::from_mach_reloc(r, &cctx.func, id))
        .collect();
    let align = u64::from(code.buffer.min_alignment)
        .max(u64::from(isa.function_alignment().minimum))
        .max(isa.symbol_alignment());
    module
        .define_function_bytes(id, align, code.code_buffer(), &relocs)
        .map_err(|e| e.to_string())
}

#[cfg(all(test, feature = "jit", not(target_arch = "wasm32")))]
mod compile_room_tests {
    /// Uses about `depth` × 64 KiB of stack, as an unoptimised optimiser pass does.
    #[inline(never)]
    fn deep(depth: usize) -> usize {
        let block = std::hint::black_box([depth as u8; 64 * 1024]);
        if depth == 0 {
            block[0] as usize
        } else {
            deep(depth - 1) + std::hint::black_box(block[1]) as usize
        }
    }

    #[test]
    fn work_that_needs_more_than_a_small_thread_has_runs_where_it_fits() {
        // 1.5 MiB of work on a 512 KiB thread: it would overflow where it was asked.
        let got = std::thread::Builder::new()
            .stack_size(512 * 1024)
            .spawn(|| super::with_compile_room(|| deep(24)))
            .unwrap()
            .join()
            .unwrap();
        assert_eq!(got, 24 * 25 / 2);
    }

    #[test]
    fn a_thread_with_room_does_the_work_itself() {
        let caller = std::thread::current().id();
        let got = std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(move || {
                super::declare_stack(64 << 20);
                super::with_compile_room(|| std::thread::current().id()) != caller
                    && super::with_compile_room(|| std::thread::current().id())
                        == std::thread::current().id()
            })
            .unwrap()
            .join()
            .unwrap();
        assert!(got);
    }
}
