//! Machine code for instruction lists: the part every build has.
//!
//! `vm.rs` runs a body as a list of instructions. A list that runs often enough is turned
//! into machine code here, in memory, by the code generator the command already carries
//! (Cranelift); no C compiler, no second process and nothing kept on disk. `vm.rs` stays in
//! charge: at the end of a loop pass, or at a call, it asks [`enter`], and the machine code
//! runs the body from there for as long as it has an answer of its own. Then it says where
//! the list goes on, and `vm.rs` goes on there.
//!
//! What a program can observe is what `vm.rs` does, by construction:
//!
//! * Machine code holds only the plain cases: numbers and Bools in places of the frame, in
//!   script-level names and in the items of lists. Every other case, and every case that
//!   ends in an error, is left to the instruction list: either the machine code stops
//!   before the instruction, with the frame as the list expects it, or it has `vm.rs` run
//!   that one instruction ([`AhsareInterpreter::vm_step`]) and goes on.
//! * So every error is raised by `vm.rs`, with its message, its line and its report.
//! * The limits are the list's: passes of a loop are counted in the same places, calls and
//!   nesting are counted by `vm.rs`.
//!
//! The browser build and a build without the `jit` feature have none of this: there
//! [`tick`] never lets a loop ask.

#[cfg(all(feature = "jit", not(target_arch = "wasm32")))]
pub(crate) use on::*;

#[cfg(not(all(feature = "jit", not(target_arch = "wasm32"))))]
pub(crate) use off::*;

#[cfg(not(all(feature = "jit", not(target_arch = "wasm32"))))]
mod off {
    /// What a list knows about its machine code: nothing, in this build.
    pub(crate) struct JitCell;

    impl JitCell {
        pub(crate) const fn new() -> Self {
            JitCell
        }

        #[inline(always)]
        pub(crate) fn called(&self, _hot: usize) -> bool {
            false
        }

        #[inline(always)]
        pub(crate) fn heated(&self, _heat: usize, _hot: usize) -> bool {
            false
        }
    }

    /// The machine code of one program: none, in this build.
    #[derive(Default)]
    pub(crate) struct Arena;

    pub(crate) fn tick() -> usize {
        usize::MAX
    }

    pub(crate) fn hot() -> usize {
        usize::MAX
    }

    pub(crate) fn tick_heat() -> usize {
        0
    }
}

#[cfg(all(feature = "jit", not(target_arch = "wasm32")))]
mod on {
    use crate::eval::Flow;
    use crate::interpreter::AhsareInterpreter;
    use crate::resolve::{Compiled, UnitInfo};
    use crate::value::Value;
    use crate::vm::VmCode;
    use crate::vmjit_cg::{self, Meta, Native};
    use crate::LangError;
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicPtr, AtomicUsize, Ordering};
    use std::sync::{Mutex, OnceLock};

    /// A list is never compiled more often than this to start at one place.
    const MAX_COMPILES: u32 = 6;
    /// Nor more often than this in all (docs/DESIGN_V204.md).
    const MAX_COMPILES_IN_ALL: u32 = 24;
    /// Machine code is entered only with this much native stack left: a body it runs may
    /// call, through `vm.rs`, another body as machine code, and so on down to the limit on
    /// calls. With less left, `vm.rs` runs the lists itself and uses no native stack for
    /// their calls.
    const STACK_ROOM: usize = 8 * 1024 * 1024;
    /// The thresholds. Making machine code for a list costs one to three milliseconds, so
    /// a list asks for it once it has run for about one: 4096 calls, or 8,192 passes of
    /// its loops, counted sixteen at a time so that a short loop that runs often counts
    /// too. A program that ends sooner never pays. (A pass of a loop does more work than
    /// a call's entry, so passes count four times as much as they did before DESIGN_V46:
    /// loops of 8,000 to 32,000 passes gained more than their compilation cost.)
    const TICK: usize = 15;
    const HOT: usize = 4096;
    const TICK_HEAT: usize = 8;

    /// What the environment asks for, read once.
    struct Config {
        /// See [`tick`].
        tick: usize,
        /// See [`hot`].
        hot: usize,
        /// See [`tick_heat`].
        tick_heat: usize,
        /// `AHSARE_JIT_TRACE`: one line on stderr per compilation and per wrong guess.
        trace: bool,
        /// Lists are compiled on a thread of their own while the program runs on
        /// ([`background`]). Tests ask for it themselves (`compile_away`).
        #[cfg_attr(test, allow(dead_code))]
        away: bool,
    }

    fn config() -> &'static Config {
        static CONFIG: OnceLock<Config> = OnceLock::new();
        CONFIG.get_or_init(|| {
            let off = Config {
                tick: usize::MAX,
                hot: usize::MAX,
                tick_heat: 0,
                trace: false,
                away: false,
            };
            if std::env::var("AHSARE_JIT").is_ok_and(|v| v == "0") || !vmjit_cg::layout().ok {
                return off;
            }
            let trace = std::env::var_os("AHSARE_JIT_TRACE").is_some();
            // A second core compiles while the first runs on: by default with the usual
            // thresholds, `AHSARE_JIT_BG=1` with a test's too, `AHSARE_JIT_BG=0` never.
            let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
            let away = |usual: bool| match std::env::var("AHSARE_JIT_BG").as_deref() {
                Ok("0") => false,
                Ok("1") => true,
                _ => usual && cores > 1,
            };
            match std::env::var("AHSARE_JIT_AT")
                .ok()
                .and_then(|v| v.parse::<usize>().ok())
            {
                // A threshold for tests: every `n`th pass (rounded up to a power of two) and
                // the `n`th call.
                Some(n) => Config {
                    tick: n.max(1).next_power_of_two() - 1,
                    hot: n.max(1),
                    tick_heat: n.max(1),
                    trace,
                    away: away(false),
                },
                None => Config {
                    tick: TICK,
                    hot: HOT,
                    tick_heat: TICK_HEAT,
                    trace,
                    away: away(true),
                },
            }
        })
    }

    thread_local! {
        /// The threshold the tests of this crate ask for on their thread.
        static EAGER: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
    }

    /// For the tests of this crate: interpreters made on this thread from now on ask for
    /// machine code at every `n`th pass and the `n`th call (as `AHSARE_JIT_AT=n` does for
    /// a whole process), or `None` for the usual thresholds. `Some(0)` never asks.
    #[cfg(test)]
    pub(crate) fn eager(n: Option<usize>) {
        EAGER.with(|e| e.set(n));
    }

    #[cfg(test)]
    thread_local! {
        static MADE: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    /// For the tests of this crate: how many lists got machine code on this thread.
    #[cfg(test)]
    pub(crate) fn made() -> usize {
        MADE.with(|m| m.get())
    }

    /// For the tests of this crate: counts on this thread the lists that a thread it
    /// started (a parallel comprehension's) gave machine code.
    #[cfg(test)]
    pub(crate) fn add_made(n: usize) {
        MADE.with(|m| m.set(m.get() + n));
    }

    fn thresholds() -> (usize, usize, usize) {
        let c = config();
        match EAGER.with(|e| e.get()) {
            Some(0) => (usize::MAX, usize::MAX, 0),
            Some(n) if vmjit_cg::layout().ok => (n.next_power_of_two() - 1, n, n),
            _ => (c.tick, c.hot, c.tick_heat),
        }
    }

    /// A loop asks for machine code when its count of passes has all these bits set.
    pub(crate) fn tick() -> usize {
        thresholds().0
    }

    /// A list asks for machine code when its heat reaches this. A call of the list and
    /// the start of one of its loops add one, a [`tick`] of one of its loops adds
    /// [`tick_heat`].
    pub(crate) fn hot() -> usize {
        thresholds().1
    }

    /// What a [`tick`] adds to a list's heat.
    pub(crate) fn tick_heat() -> usize {
        thresholds().2
    }

    const READY: usize = usize::MAX - 1;
    const NEVER: usize = usize::MAX;
    /// Being compiled on the compiling thread.
    const PENDING: usize = usize::MAX - 2;

    /// What a list knows about its machine code.
    pub(crate) struct JitCell {
        /// The calls counted so far, [`READY`] or [`NEVER`].
        state: AtomicUsize,
        /// The newest machine code; null for none.
        code: AtomicPtr<Native>,
        /// The function other machine code calls for a call of the list, 0 while there is
        /// none that starts at the list's first instruction and has no known wrong guess.
        pub(crate) call0: AtomicUsize,
    }

    impl JitCell {
        pub(crate) const fn new() -> Self {
            JitCell {
                state: AtomicUsize::new(0),
                code: AtomicPtr::new(std::ptr::null_mut()),
                call0: AtomicUsize::new(0),
            }
        }

        /// Counts a call of the list. `true` when the caller should ask [`enter`]: the
        /// list has machine code, or this is the call that makes it worth having.
        #[inline(always)]
        pub(crate) fn called(&self, hot: usize) -> bool {
            self.heated(1, hot)
        }

        /// Adds `heat` to the list's heat. `true` as for [`JitCell::called`].
        #[inline(always)]
        pub(crate) fn heated(&self, heat: usize, hot: usize) -> bool {
            let state = self.state.load(Ordering::Relaxed);
            // A run that asks for no machine code (machine code off) counts nothing: a count
            // written on every call, for ever, by the threads of a parallel comprehension made
            // them wait on each other. Once a list is hot, the count is not written either.
            if hot == usize::MAX {
                return state == READY;
            }
            if state < hot {
                self.state.store(state + heat, Ordering::Relaxed);
                return state + heat >= hot;
            }
            state != NEVER
        }

        /// The newest machine code of the list.
        pub(crate) fn native(&self) -> Option<&Native> {
            // SAFETY: machine code a list points to lives as long as the program.
            unsafe { self.code.load(Ordering::Acquire).as_ref() }
        }
    }

    /// The machine code of one program. It lives as long as the program's lists, which
    /// point into it.
    #[derive(Default)]
    pub(crate) struct Arena(Mutex<Option<Box<vmjit_cg::Module>>>);

    // SAFETY: the module is only touched under the mutex; finished machine code is never
    // changed and may run on any thread.
    unsafe impl Send for Arena {}
    unsafe impl Sync for Arena {}

    /// What the machine code and the functions it calls share during one run. The first
    /// fields are read by machine code at fixed places.
    #[repr(C)]
    pub(crate) struct Ctx {
        pub(crate) interp: *mut AhsareInterpreter,
        pub(crate) code: *const Compiled,
        /// The script-level names (`AhsareInterpreter::script`) and how many there are.
        pub(crate) script: *mut Option<Value>,
        pub(crate) script_len: u64,
        /// The end of the value stack the frame is part of.
        pub(crate) slots_end: *mut Value,
        /// A guess about a kind that did not hold: the site plus one, and the tag found.
        pub(crate) miss_site: u64,
        pub(crate) miss_tag: u64,
        /// The list the guess was made in.
        pub(crate) miss_vc: *const VmCode,
        /// What a called function hands back to machine code that called it: the tag and
        /// the bits of a number, a Bool or `Unit`.
        pub(crate) ret_tag: u64,
        pub(crate) ret_val: u64,
        pub(crate) flow: Option<Flow>,
        pub(crate) err: Option<LangError>,
    }

    pub(crate) const CTX_SCRIPT: i32 = 16;
    pub(crate) const CTX_SCRIPT_LEN: i32 = 24;
    pub(crate) const CTX_INTERP: i32 = 0;
    pub(crate) const CTX_SLOTS_END: i32 = 32;
    pub(crate) const CTX_MISS_SITE: i32 = 40;
    pub(crate) const CTX_MISS_TAG: i32 = 48;
    pub(crate) const CTX_MISS_VC: i32 = 56;
    pub(crate) const CTX_RET_TAG: i32 = 64;
    pub(crate) const CTX_RET_VAL: i32 = 72;
    /// Where machine code finds whether the interpreter has met a secret.
    pub(crate) const INTERP_SECRETS: usize = std::mem::offset_of!(AhsareInterpreter, secrets_seen);

    const _: () = {
        assert!(std::mem::offset_of!(Ctx, script) == CTX_SCRIPT as usize);
        assert!(std::mem::offset_of!(Ctx, script_len) == CTX_SCRIPT_LEN as usize);
        assert!(std::mem::offset_of!(Ctx, miss_site) == CTX_MISS_SITE as usize);
        assert!(std::mem::offset_of!(Ctx, miss_tag) == CTX_MISS_TAG as usize);
        assert!(std::mem::offset_of!(Ctx, interp) == CTX_INTERP as usize);
        assert!(std::mem::offset_of!(Ctx, slots_end) == CTX_SLOTS_END as usize);
        assert!(std::mem::offset_of!(Ctx, miss_vc) == CTX_MISS_VC as usize);
        assert!(std::mem::offset_of!(Ctx, ret_tag) == CTX_RET_TAG as usize);
        assert!(std::mem::offset_of!(Ctx, ret_val) == CTX_RET_VAL as usize);
    };

    /// What machine code hands back: a kind in the high half, an instruction in the low.
    pub(crate) const KIND_SHIFT: u32 = 32;
    /// The list goes on at the instruction.
    pub(crate) const K_AT: u64 = 0;
    /// An error ended the running body; it is in [`Ctx::err`] and was noted for the body.
    pub(crate) const K_ERR: u64 = 1;
    /// A statement ended the running body with [`Ctx::flow`].
    pub(crate) const K_LEFT: u64 = 2;
    /// The frame is not what the machine code was made for; nothing has happened.
    pub(crate) const K_REFUSED: u64 = 3;
    /// For machine code that called the function: it returned, its frame is empty and
    /// [`Ctx::ret_tag`] and [`Ctx::ret_val`] hold what it returned.
    pub(crate) const K_RET: u64 = 4;
    /// In the instruction a function is entered at: the caller is machine code.
    pub(crate) const ENTRY_CALLED: u64 = 1 << 31;
    /// As [`ENTRY_CALLED`], for a lending call: when the function returns, the place of its
    /// lent parameter still holds the item, and the rest of its frame is empty.
    pub(crate) const ENTRY_LENT: u64 = ENTRY_CALLED | 1;

    /// How a run of machine code ended for `vm.rs`.
    pub(crate) enum Enter {
        /// The list goes on at this instruction.
        At(usize),
        /// A statement ended the body (its temporaries are emptied).
        Left(Flow),
        /// An error ended the body, and was noted for it.
        Err(LangError),
    }

    /// Runs the instructions `pc..stop` for machine code (`at` holds `pc` in its low half,
    /// `stop` in its high half): [`AhsareInterpreter::vm_step`].
    ///
    /// # Safety
    ///
    /// Called by machine code [`enter`] started, with the arguments it was given.
    pub(crate) unsafe extern "C" fn ahs_step(
        ctx: *mut Ctx,
        vc: *const VmCode,
        slots: *mut Value,
        info: *const UnitInfo,
        at: u64,
        dn: u64,
    ) -> u64 {
        let (pc, stop) = (at & 0xffff_ffff, at >> 32);
        // SAFETY: `enter` made `ctx` from live borrows it does not use while the machine
        // code runs; `slots..slots_end` is the frame and the free stack behind it.
        let (interp, code, vc, info) =
            unsafe { (&mut *(*ctx).interp, &*(*ctx).code, &*vc, &*info) };
        let len = unsafe { (*ctx).slots_end.offset_from(slots) } as usize;
        let slots = unsafe { std::slice::from_raw_parts_mut(slots, len) };
        let mut act = crate::eval::Act {
            slots,
            top: vc.frame,
            code,
            info,
            depth: (dn & 0xffff_ffff) as usize,
        };
        let res = interp.vm_step(
            vc,
            &mut act,
            (dn >> 32) as usize,
            pc as usize,
            stop as usize,
        );
        // SAFETY: as above.
        unsafe {
            (*ctx).script = interp.script.as_mut_ptr();
            (*ctx).script_len = interp.script.len() as u64;
            match res {
                Ok((Some(at), _)) => at as u64,
                Ok((None, flow)) => {
                    (*ctx).flow = Some(flow);
                    K_LEFT << KIND_SHIFT
                }
                Err(err) => {
                    (*ctx).err = Some(err);
                    K_ERR << KIND_SHIFT
                }
            }
        }
    }

    /// The common case of the instruction `at` of `vc` in the frame `slots`
    /// ([`AhsareInterpreter::vm_fast`]); the answer says whether it was done.
    ///
    /// # Safety
    ///
    /// Called by machine code [`enter`] started, with the arguments it was given.
    pub(crate) unsafe extern "C" fn ahs_fast<const K: u8>(
        ctx: *mut Ctx,
        vc: *const VmCode,
        slots: *mut Value,
        _info: *const UnitInfo,
        at: u64,
        dn: u64,
    ) -> u64 {
        // SAFETY: as for `ahs_step`.
        let (interp, vc) = unsafe { (&mut *(*ctx).interp, &*vc) };
        let len = unsafe { (*ctx).slots_end.offset_from(slots) } as usize;
        let slots = unsafe { std::slice::from_raw_parts_mut(slots, len) };
        interp.vm_fast::<K>(vc, slots, at as usize, (dn & 0xffff_ffff) as usize)
    }

    /// Which arm of the value call at instruction `at` of `vc` the value names
    /// ([`crate::vm::CallVal::pick`]).
    ///
    /// # Safety
    ///
    /// Called by machine code [`enter`] started, with the arguments it was given.
    pub(crate) unsafe extern "C" fn ahs_pick(
        _ctx: *mut Ctx,
        vc: *const VmCode,
        slots: *mut Value,
        _info: *const UnitInfo,
        at: u64,
        _dn: u64,
    ) -> u64 {
        // SAFETY: the list and the frame of the running machine code.
        let vc = unsafe { &*vc };
        let crate::vm::Op::CallVal { x, base, .. } = vc.ops[at as usize] else {
            return 0;
        };
        let slot = unsafe { &*slots.add(base as usize) };
        vc.vals[x as usize].pick(slot) as u64
    }

    /// The frame of the [`crate::vm::Op::CallVal`] at `at` made ready for an arm whose
    /// function holds a value ([`crate::vm::CallVal::pick_ready`]): 1 when it was, 0 when
    /// the frame has no room.
    ///
    /// # Safety
    ///
    /// Called by machine code [`enter`] started, with the arguments it was given.
    pub(crate) unsafe extern "C" fn ahs_ready(
        ctx: *mut Ctx,
        vc: *const VmCode,
        slots: *mut Value,
        _info: *const UnitInfo,
        at: u64,
        _dn: u64,
    ) -> u64 {
        // SAFETY: the list and the frame of the running machine code, which runs to the end
        // of the stack of values.
        let vc = unsafe { &*vc };
        let crate::vm::Op::CallVal { x, base, .. } = vc.ops[at as usize] else {
            return 0;
        };
        let len = unsafe { (*ctx).slots_end.offset_from(slots) } as usize;
        let slots = unsafe { std::slice::from_raw_parts_mut(slots, len) };
        let cv = &vc.vals[x as usize];
        u64::from(cv.pick_ready(slots, base as usize) > cv.names.len())
    }

    /// An operator ([`crate::vm::Op::OCall`]) whose left operand is an object, in machine
    /// code: the method of its class (or the operator's function) is called as `vm.rs`
    /// calls it, with no hand-over of the instruction. Anything else, and a call that
    /// would go deeper than `vm.rs` lets it, is [`ahs_step`]'s (docs/DESIGN_V194.md).
    ///
    /// # Safety
    ///
    /// Called by machine code [`enter`] started, with the arguments it was given.
    pub(crate) unsafe extern "C" fn ahs_ocall(
        ctx: *mut Ctx,
        vc: *const VmCode,
        slots: *mut Value,
        info: *const UnitInfo,
        at: u64,
        dn: u64,
    ) -> u64 {
        // SAFETY: as in `ahs_step`. Machine code called below uses `ctx` and the frame
        // too, so no borrow of the interpreter or of the frame is held across that call.
        let (code, list) = unsafe { (&*(*ctx).code, &*vc) };
        let len = unsafe { (*ctx).slots_end.offset_from(slots) } as usize;
        let (depth, nest) = ((dn & 0xffff_ffff) as usize, (dn >> 32) as usize);
        let crate::vm::Op::OCall {
            op,
            rel,
            f,
            base,
            dst,
        } = list.ops[at as usize]
        else {
            return unsafe { ahs_step(ctx, vc, slots, info, at, dn) };
        };
        let base = base as usize;
        let n1 = nest + rel as usize;
        let picked = {
            // SAFETY: as above; both borrows end with this block.
            let interp = unsafe { &mut *(*ctx).interp };
            let frame = unsafe { std::slice::from_raw_parts(slots, len) };
            match frame.get(base) {
                Some(left @ Value::Model(_))
                    if !interp.secrets_seen && interp.trace_events.is_none() =>
                {
                    Some(interp.ocall_target(code, f, op, left))
                }
                _ => None,
            }
        };
        let Some(g) = picked else {
            return unsafe { ahs_step(ctx, vc, slots, info, at, dn) };
        };
        let fc = &code.fns[g as usize];
        let Some(callee) = &fc.vm else {
            return unsafe { ahs_step(ctx, vc, slots, info, at, dn) };
        };
        // As `vm.rs` decides (`call_op!`): room for one more call, for the nesting of the
        // called body and for its frame; else the instruction list says what is wrong.
        if depth + 1 >= crate::limits::MAX_CALL_DEPTH
            || n1 + callee.dmax >= crate::limits::MAX_EVAL_DEPTH
            || base + callee.frame > len
        {
            return unsafe { ahs_step(ctx, vc, slots, info, at, dn) };
        }
        // The called body as machine code, called as machine code calls it
        // (`vmjit_cg::call_with`), when it has some; else as `vm.rs` enters it. Either
        // way on in its instruction list from where that stops.
        let mut from = 0;
        let mut res = None;
        let func = callee.jit.call0.load(Ordering::Relaxed);
        if func != 0 {
            // SAFETY: `call0` holds machine code compiled with this signature for a call
            // from machine code; the frame starts at `base` with its arguments in place.
            let out = unsafe {
                let run = std::mem::transmute::<
                    usize,
                    unsafe extern "C" fn(*mut Ctx, *mut Value, *const UnitInfo, u64, u64) -> u64,
                >(func);
                let dn1 = (depth as u64 + 1) | ((n1 as u64) << 32);
                run(ctx, slots.add(base), &fc.info, ENTRY_CALLED, dn1)
            };
            // SAFETY: as above.
            unsafe {
                if (*ctx).miss_site != 0 {
                    if let Some(missed_vc) = (*ctx).miss_vc.as_ref() {
                        missed(code, missed_vc, (*ctx).miss_site - 1, (*ctx).miss_tag);
                    }
                    (*ctx).miss_site = 0;
                }
            }
            match out >> KIND_SHIFT {
                // SAFETY: as above.
                K_RET => {
                    res = Some(Ok(unsafe {
                        match (*ctx).ret_tag {
                            0 => Value::Int((*ctx).ret_val as i64),
                            1 => Value::Float(f64::from_bits((*ctx).ret_val)),
                            2 => Value::Bool((*ctx).ret_val & 0xff != 0),
                            _ => Value::Unit,
                        }
                    }))
                }
                K_ERR => res = Some(unsafe { (*ctx).err.take() }.map_or(Ok(Value::Unit), Err)),
                K_LEFT => {
                    res = Some(Ok(match unsafe { (*ctx).flow.take() } {
                        Some(Flow::Ret(val) | Flow::Val(val)) => val,
                        _ => Value::Unit,
                    }))
                }
                kind => {
                    if kind == K_REFUSED {
                        if let Some(nat) = callee.jit.native() {
                            if nat.refused.fetch_add(1, Ordering::Relaxed) >= 2 {
                                nat.stale.store(true, Ordering::Relaxed);
                                callee.jit.call0.store(0, Ordering::Relaxed);
                            }
                        }
                    }
                    if kind == K_AT {
                        from = (out & 0xffff_ffff) as usize;
                    }
                }
            }
        }
        // SAFETY: as above, from here on with no machine code running meanwhile but what
        // `enter` and the instruction list start themselves.
        let interp = unsafe { &mut *(*ctx).interp };
        let frame = unsafe { std::slice::from_raw_parts_mut(slots, len) };
        if func == 0 && callee.jit.called(interp.jit_calls) {
            match enter(interp, code, callee, &mut frame[base..], &fc.info, 0, depth + 1, n1) {
                Enter::At(pc) => from = pc,
                Enter::Left(Flow::Ret(val) | Flow::Val(val)) => res = Some(Ok(val)),
                Enter::Left(_) => res = Some(Ok(Value::Unit)),
                Enter::Err(err) => res = Some(Err(err)),
            }
        }
        let res = match res {
            Some(res) => res,
            None => {
                let mut act = crate::eval::Act {
                    slots: &mut frame[base..],
                    top: fc.nslots,
                    code,
                    info: &fc.info,
                    depth: depth + 1,
                };
                match interp.vm_run_from::<false>(callee, &mut act, n1, from, 0) {
                    Ok(Flow::Ret(val) | Flow::Val(val)) => Ok(val),
                    Ok(_) => Ok(Value::Unit),
                    Err(err) => Err(err),
                }
            }
        };
        crate::eval::clear(&mut frame[base..], 0, fc.nslots as u32);
        // SAFETY: as above.
        unsafe {
            (*ctx).script = interp.script.as_mut_ptr();
            (*ctx).script_len = interp.script.len() as u64;
        }
        match res {
            Ok(val) => {
                crate::value::put(&mut frame[dst as usize], val);
                at + 1
            }
            Err(err) => {
                if let Some(target) = interp.vm_handler(list, frame, at as usize, &err) {
                    return target as u64;
                }
                crate::eval::clear(frame, list.nslots, list.frame as u32);
                interp.note_frame(list.lines[at as usize], depth as u32, list.unit, frame);
                // SAFETY: as above.
                unsafe { (*ctx).err = Some(err) };
                K_ERR << KIND_SHIFT
            }
        }
    }

    /// The return of a called function whose answer is no number or Bool (an object, a
    /// list, a text): the value at `at` of its frame is handed to the caller as the flow
    /// of [`K_LEFT`], with no instruction list run for the return (docs/DESIGN_V189.md).
    ///
    /// # Safety
    ///
    /// Called by machine code [`enter`] started, with the arguments it was given.
    pub(crate) unsafe extern "C" fn ahs_ret_whole(
        ctx: *mut Ctx,
        _vc: *const VmCode,
        slots: *mut Value,
        _info: *const UnitInfo,
        at: u64,
        _dn: u64,
    ) -> u64 {
        // SAFETY: `at` is a place of the running frame, inside the slots.
        unsafe {
            let val = std::mem::replace(&mut *slots.add(at as usize), Value::Unit);
            (*ctx).flow = Some(Flow::Ret(val));
        }
        K_LEFT << KIND_SHIFT
    }

    /// [`ahs_step`] for a [`crate::vm::Op::CallVal`] whose frame [`ahs_ready`] made ready:
    /// the arguments are put back where the instruction has them first.
    ///
    /// # Safety
    ///
    /// Called by machine code [`enter`] started, with the arguments it was given.
    pub(crate) unsafe extern "C" fn ahs_unready(
        ctx: *mut Ctx,
        vc: *const VmCode,
        slots: *mut Value,
        info: *const UnitInfo,
        at: u64,
        dn: u64,
    ) -> u64 {
        // SAFETY: as in `ahs_ready`.
        let list = unsafe { &*vc };
        if let crate::vm::Op::CallVal { x, base, .. } = list.ops[at as usize] {
            let len = unsafe { (*ctx).slots_end.offset_from(slots) } as usize;
            let frame = unsafe { std::slice::from_raw_parts_mut(slots, len) };
            list.vals[x as usize].unready(frame, base as usize);
        }
        unsafe { ahs_step(ctx, vc, slots, info, at, dn) }
    }

    /// [`ahs_fast`] for the fast-case kind `kind` ([`crate::vm::fast_kind`]).
    pub(crate) fn fast_fn(kind: u8) -> usize {
        use crate::vm::*;
        (match kind {
            FK_LOAD => ahs_fast::<FK_LOAD> as unsafe extern "C" fn(_, _, _, _, _, _) -> _,
            FK_INDEX => ahs_fast::<FK_INDEX>,
            FK_LEN => ahs_fast::<FK_LEN>,
            FK_ISET => ahs_fast::<FK_ISET>,
            FK_PUSH => ahs_fast::<FK_PUSH>,
            FK_CALLB => ahs_fast::<FK_CALLB>,
            FK_STRNEW => ahs_fast::<FK_STRNEW>,
            FK_STRADD => ahs_fast::<FK_STRADD>,
            FK_BUMP => ahs_fast::<FK_BUMP>,
            FK_METH => ahs_fast::<FK_METH>,
            FK_FORIN => ahs_fast::<FK_FORIN>,
            FK_CMP => ahs_fast::<FK_CMP>,
            FK_COMP => ahs_fast::<FK_COMP>,
            FK_CPUSH => ahs_fast::<FK_CPUSH>,
            FK_NEW => ahs_fast::<FK_NEW>,
            FK_MUT => ahs_fast::<FK_MUT>,
            FK_TRUTH => ahs_fast::<FK_TRUTH>,
            FK_PUSHAT => ahs_fast::<FK_PUSHAT>,
            FK_FIELD => ahs_fast::<FK_FIELD>,
            FK_BIN => ahs_fast::<FK_BIN>,
            _ => ahs_fast::<FK_SETG>,
        }) as usize
    }

    /// A function that machine code called as machine code did not simply return: `out`
    /// is what it handed back. Does what `vm.rs` does in that case, for the call at the
    /// instruction `pc` of the calling list `vc`, whose frame is `slots`: the called body
    /// is finished by the instruction list, or its error goes to the caller. The answer is
    /// where the caller goes on, or the error for its own caller.
    ///
    /// # Safety
    ///
    /// Called by machine code [`enter`] started, with the arguments it was given.
    pub(crate) unsafe extern "C" fn ahs_call_exit(
        ctx: *mut Ctx,
        out: u64,
        vc: *const VmCode,
        slots: *mut Value,
        pc: u64,
        dn: u64,
    ) -> u64 {
        // SAFETY: as in `ahs_step`.
        let (interp, code, vc) = unsafe { (&mut *(*ctx).interp, &*(*ctx).code, &*vc) };
        let len = unsafe { (*ctx).slots_end.offset_from(slots) } as usize;
        let slots = unsafe { std::slice::from_raw_parts_mut(slots, len) };
        let (depth, nest) = ((dn & 0xffff_ffff) as usize, (dn >> 32) as usize);
        // A call through a function value leaves the value in its place until the call is
        // over: it says which function was called.
        let (rel, f, base, dst, named) = match vc.ops[pc as usize] {
            crate::vm::Op::Call { rel, f, base, dst } => (rel, f, base, dst, None),
            crate::vm::Op::CallVal { x, base, dst } => {
                let cv = &vc.vals[x as usize];
                let (f, at) = cv.target(&slots[base as usize], base);
                (cv.rel, f, at, dst, (at != base).then_some(base))
            }
            _ => return pc,
        };
        // SAFETY: as above.
        unsafe {
            if (*ctx).miss_site != 0 {
                if let Some(list) = (*ctx).miss_vc.as_ref() {
                    missed(code, list, (*ctx).miss_site - 1, (*ctx).miss_tag);
                }
                (*ctx).miss_site = 0;
            }
        }
        let fc = &code.fns[f as usize];
        let n1 = nest + rel as usize;
        let res = match out >> KIND_SHIFT {
            K_ERR => match unsafe { (*ctx).err.take() } {
                Some(err) => Err(err),
                None => Ok(Value::Unit),
            },
            K_LEFT => match unsafe { (*ctx).flow.take() } {
                Some(Flow::Ret(val) | Flow::Val(val)) => Ok(val),
                _ => Ok(Value::Unit),
            },
            kind => {
                if kind == K_REFUSED {
                    // Other kinds of arguments than the function was compiled for.
                    if let Some(nat) = fc.vm.as_ref().and_then(|list| list.jit.native()) {
                        if nat.refused.fetch_add(1, Ordering::Relaxed) >= 2 {
                            nat.stale.store(true, Ordering::Relaxed);
                            if let Some(list) = &fc.vm {
                                list.jit.call0.store(0, Ordering::Relaxed);
                            }
                        }
                    }
                }
                // The called body goes on in its instruction list, from where it stopped
                // (from its start when it was not entered at all).
                let at = if kind == K_AT {
                    (out & 0xffff_ffff) as usize
                } else {
                    0
                };
                match &fc.vm {
                    Some(list) => {
                        let mut callee = crate::eval::Act {
                            slots: &mut slots[base as usize..],
                            top: fc.nslots,
                            code,
                            info: &fc.info,
                            depth: depth + 1,
                        };
                        match interp.vm_run_from::<false>(list, &mut callee, n1, at, 0) {
                            Ok(Flow::Ret(val) | Flow::Val(val)) => Ok(val),
                            Ok(_) => Ok(Value::Unit),
                            Err(err) => Err(err),
                        }
                    }
                    None => Ok(Value::Unit),
                }
            }
        };
        crate::eval::clear(&mut slots[base as usize..], 0, fc.nslots as u32);
        if let Some(at) = named {
            crate::value::put(&mut slots[at as usize], Value::Unit);
        }
        // SAFETY: as above.
        unsafe {
            (*ctx).script = interp.script.as_mut_ptr();
            (*ctx).script_len = interp.script.len() as u64;
        }
        match res {
            Ok(val) => {
                crate::value::put(&mut slots[dst as usize], val);
                pc + 1
            }
            Err(err) => {
                // The call failed: a `try` of the calling body goes on, or the error goes
                // on to its caller.
                if let Some(target) = interp.vm_handler(vc, slots, pc as usize, &err) {
                    return target as u64;
                }
                crate::eval::clear(slots, vc.nslots, vc.frame as u32);
                interp.note_frame(vc.lines[pc as usize], depth as u32, vc.unit, slots);
                // SAFETY: as above.
                unsafe { (*ctx).err = Some(err) };
                K_ERR << KIND_SHIFT
            }
        }
    }

    /// The end of a lending call (`Op::CallMove` at the instruction `pc` of the calling
    /// list `vc`, whose frame is `slots`) that machine code made as machine code, where
    /// its own few instructions for the plain case do not apply: `out` is what the called
    /// function handed back. With [`K_RET`] it has returned, its frame is empty but for the
    /// lent parameter, and [`Ctx::ret_tag`] and [`Ctx::ret_val`] hold what it returned;
    /// with anything else the called body is first finished as in [`ahs_call_exit`]. Then
    /// the item goes back to its place and the answer into its own, as `vm.rs` does it.
    /// The answer is where the caller goes on, or the error for its own caller.
    ///
    /// # Safety
    ///
    /// Called by machine code [`enter`] started, with the arguments it was given.
    pub(crate) unsafe extern "C" fn ahs_lend_exit(
        ctx: *mut Ctx,
        out: u64,
        vc: *const VmCode,
        slots: *mut Value,
        pc: u64,
        dn: u64,
    ) -> u64 {
        // SAFETY: as in `ahs_step`.
        let (interp, code, vc) = unsafe { (&mut *(*ctx).interp, &*(*ctx).code, &*vc) };
        let len = unsafe { (*ctx).slots_end.offset_from(slots) } as usize;
        let slots = unsafe { std::slice::from_raw_parts_mut(slots, len) };
        let (depth, nest) = ((dn & 0xffff_ffff) as usize, (dn >> 32) as usize);
        let crate::vm::Op::CallMove { x, base, dst } = vc.ops[pc as usize] else {
            return pc;
        };
        // SAFETY: as above.
        unsafe {
            if (*ctx).miss_site != 0 {
                if let Some(list) = (*ctx).miss_vc.as_ref() {
                    missed(code, list, (*ctx).miss_site - 1, (*ctx).miss_tag);
                }
                (*ctx).miss_site = 0;
            }
        }
        let lend = &vc.lends[x as usize];
        let fc = &code.fns[lend.f as usize];
        let n1 = nest + lend.rel as usize;
        let res = match out >> KIND_SHIFT {
            // SAFETY: as above.
            K_RET => Ok(unsafe {
                match (*ctx).ret_tag {
                    0 => Value::Int((*ctx).ret_val as i64),
                    1 => Value::Float(f64::from_bits((*ctx).ret_val)),
                    2 => Value::Bool((*ctx).ret_val & 0xff != 0),
                    _ => Value::Unit,
                }
            }),
            K_ERR => match unsafe { (*ctx).err.take() } {
                Some(err) => Err(err),
                None => Ok(Value::Unit),
            },
            K_LEFT => match unsafe { (*ctx).flow.take() } {
                Some(Flow::Ret(val) | Flow::Val(val)) => Ok(val),
                _ => Ok(Value::Unit),
            },
            kind => {
                if kind == K_REFUSED {
                    if let Some(nat) = fc.vm.as_ref().and_then(|list| list.jit.native()) {
                        if nat.refused.fetch_add(1, Ordering::Relaxed) >= 2 {
                            nat.stale.store(true, Ordering::Relaxed);
                            if let Some(list) = &fc.vm {
                                list.jit.call0.store(0, Ordering::Relaxed);
                            }
                        }
                    }
                }
                let at = if kind == K_AT {
                    (out & 0xffff_ffff) as usize
                } else {
                    0
                };
                match &fc.vm {
                    Some(list) => {
                        let mut callee = crate::eval::Act {
                            slots: &mut slots[base as usize..],
                            top: fc.nslots,
                            code,
                            info: &fc.info,
                            depth: depth + 1,
                        };
                        match interp.vm_run_from::<false>(list, &mut callee, n1, at, 0) {
                            Ok(Flow::Ret(val) | Flow::Val(val)) => Ok(val),
                            Ok(_) => Ok(Value::Unit),
                            Err(err) => Err(err),
                        }
                    }
                    None => Ok(Value::Unit),
                }
            }
        };
        // The item goes back to its place, whatever happened in the call.
        let back = crate::vm::lent_back(Some(fc), &mut slots[base as usize..]);
        crate::eval::clear(&mut slots[base as usize..], 0, fc.nslots as u32);
        let stored = interp.vm_give_back(lend, back, slots, &vc.consts);
        // SAFETY: as above.
        unsafe {
            (*ctx).script = interp.script.as_mut_ptr();
            (*ctx).script_len = interp.script.len() as u64;
        }
        let res = match (res, stored) {
            (Ok(_), Err(err)) => Err(err),
            (res, _) => res,
        };
        match res {
            Ok(val) => {
                crate::value::put(&mut slots[dst as usize], val);
                pc + 1
            }
            Err(err) => {
                if let Some(target) = interp.vm_handler(vc, slots, pc as usize, &err) {
                    return target as u64;
                }
                crate::eval::clear(slots, vc.nslots, vc.frame as u32);
                interp.note_frame(vc.lines[pc as usize], depth as u32, vc.unit, slots);
                // SAFETY: as above.
                unsafe { (*ctx).err = Some(err) };
                K_ERR << KIND_SHIFT
            }
        }
    }

    /// Empties the places `lo..hi` of a frame.
    ///
    /// # Safety
    ///
    /// Called by machine code with its frame.
    pub(crate) unsafe extern "C" fn ahs_clear(slots: *mut Value, lo: u64, hi: u64) {
        for at in lo..hi {
            // SAFETY: the places are inside the frame of the running list.
            crate::value::put(unsafe { &mut *slots.add(at as usize) }, Value::Unit);
        }
    }

    /// The body of the list `vc` goes on at `pc` as machine code, if it has any or should
    /// have by now, in the frame `slots`. `vm.rs` asks at the end of a loop pass and at a
    /// call; the answer says where the list goes on.
    #[allow(clippy::too_many_arguments)]
    #[inline(never)]
    pub(crate) fn enter(
        interp: &mut AhsareInterpreter,
        code: &Compiled,
        vc: &VmCode,
        slots: &mut [Value],
        info: &UnitInfo,
        pc: usize,
        depth: usize,
        nest: usize,
    ) -> Enter {
        if interp.trace_events.is_some()
            || crate::stack::here().saturating_sub(interp.stack_floor) < STACK_ROOM
        {
            return Enter::At(pc);
        }
        let cell = &vc.jit;
        let mut native = cell.code.load(Ordering::Acquire);
        // SAFETY: machine code a list points to lives as long as the program.
        if native.is_null() || unsafe { (*native).stale.load(Ordering::Relaxed) } {
            let again = !native.is_null();
            native = compile(interp, code, vc, slots, info, pc);
            if native.is_null() {
                return Enter::At(pc);
            }
            // SAFETY: as below.
            let nat = unsafe { &*native };
            if again && !nat.entries.contains(&(pc as u32)) {
                // Compiled again, for this place, and still without a start here: the
                // place stays with the instruction list, as below.
                nat.wanted.store(u32::MAX / 2, Ordering::Relaxed);
                return Enter::At(pc);
            }
        }
        // SAFETY: as above.
        let mut nat = unsafe { &*native };
        if !nat.entries.contains(&(pc as u32)) {
            // A place the machine code was not made to start at: a function that was
            // compiled for one of its loops and is now called often, or a loop the first
            // compilation did not reach.
            let wanted = nat.wanted.fetch_add(1, Ordering::Relaxed);
            // Asked for 64 times (fewer under a test's low threshold) before it is
            // compiled again for the place.
            let need = config().hot.min(64) as u32;
            if !(need..u32::MAX / 2).contains(&wanted) {
                return Enter::At(pc);
            }
            native = compile(interp, code, vc, slots, info, pc);
            if native.is_null() {
                return Enter::At(pc);
            }
            // SAFETY: as above.
            nat = unsafe { &*native };
            if !nat.entries.contains(&(pc as u32)) {
                // The place stays with the instruction list (its loop costs more as machine
                // code than it gains): asking again would only compile the list again.
                nat.wanted.store(u32::MAX / 2, Ordering::Relaxed);
                return Enter::At(pc);
            }
        }
        if (interp.script.len() as u64) < nat.script_len {
            return Enter::At(pc);
        }
        let mut ctx = Ctx {
            interp: std::ptr::null_mut(),
            code,
            script: interp.script.as_mut_ptr(),
            script_len: interp.script.len() as u64,
            // SAFETY: one past the end of the slice.
            slots_end: unsafe { slots.as_mut_ptr().add(slots.len()) },
            miss_site: 0,
            miss_tag: 0,
            miss_vc: std::ptr::null(),
            ret_tag: 0,
            ret_val: 0,
            flow: None,
            err: None,
        };
        ctx.interp = interp;
        let dn = depth as u64 | (nest as u64) << 32;
        let mut at = pc;
        loop {
            // SAFETY: the machine code was made for this list; `ctx` and the frame stay in
            // place while it runs, and nothing here touches `interp` or `slots` meanwhile.
            let out = unsafe { (nat.func)(&mut ctx, slots.as_mut_ptr(), info, at as u64, dn) };
            if ctx.miss_site != 0 {
                // SAFETY: the list a guess was made in is one of this program's.
                if let Some(list) = unsafe { ctx.miss_vc.as_ref() } {
                    missed(code, list, ctx.miss_site - 1, ctx.miss_tag);
                }
                ctx.miss_site = 0;
            }
            let low = (out & 0xffff_ffff) as usize;
            match out >> KIND_SHIFT {
                K_AT => {
                    // Somewhere else the machine code can start, and it got further: on.
                    if low != at
                        && nat.entries.contains(&(low as u32))
                        && !nat.stale.load(Ordering::Relaxed)
                    {
                        at = low;
                        continue;
                    }
                    return Enter::At(low);
                }
                K_ERR => {
                    return match ctx.err.take() {
                        Some(err) => Enter::Err(err),
                        None => Enter::At(at),
                    }
                }
                K_LEFT => {
                    return match ctx.flow.take() {
                        Some(flow) => Enter::Left(flow),
                        None => Enter::At(at),
                    }
                }
                _ => {
                    // The frame holds other kinds of values than the code was made for.
                    if nat.refused.fetch_add(1, Ordering::Relaxed) >= 2 {
                        nat.stale.store(true, Ordering::Relaxed);
                        vc.jit.call0.store(0, Ordering::Relaxed);
                    }
                    return Enter::At(at);
                }
            }
        }
    }

    /// A guess in the machine code of `vc` did not hold at `site`: the next compilation
    /// knows, and until then other machine code calls the list through `vm.rs`.
    #[cold]
    fn missed(code: &Compiled, vc: &VmCode, site: u64, tag: u64) {
        let Ok(mut arena) = code.jit.0.lock() else {
            return;
        };
        let Some(module) = arena.as_mut() else {
            return;
        };
        let meta = module
            .metas
            .entry(vc as *const VmCode as usize)
            .or_default();
        meta.missed(site as u32, tag as u8);
        if config().trace {
            eprintln!(
                "ahsare jit: unit {} guess at {} (operand {}) met tag {}",
                vc.unit,
                site >> 8,
                site & 0xff,
                tag
            );
        }
        drop(arena);
        vc.jit.call0.store(0, Ordering::Relaxed);
        if let Some(nat) = vc.jit.native() {
            nat.stale.store(true, Ordering::Relaxed);
        }
    }

    /// Compiles `vc` (again) for a start at `pc` in the frame `slots`, and gives the list
    /// the new machine code. Null when the list has, and gets, none for this start, and
    /// while its machine code is being made on the compiling thread ([`background`]): the
    /// list runs on as instructions meanwhile and takes the machine code once it is there.
    #[cold]
    fn compile(
        interp: &AhsareInterpreter,
        code: &Compiled,
        vc: &VmCode,
        slots: &[Value],
        info: &UnitInfo,
        pc: usize,
    ) -> *mut Native {
        let cell = &vc.jit;
        // The library's helpers that name an error a `try` took read texts only: machine
        // code for them guesses numbers, misses, and is made again until its tries are
        // over, which costs more than the helpers themselves.
        if vc.unit > 0
            && code.fns.get(vc.unit as usize - 1).is_some_and(|fc| {
                matches!(&*fc.name, "__py_kind" | "__py_known" | "__py_parent" | "__py_no_name")
            })
        {
            cell.state.store(NEVER, Ordering::Relaxed);
            return std::ptr::null_mut();
        }
        let away = background(interp, code);
        // Being compiled on the compiling thread: every thread runs it as instructions
        // until the machine code is there (a parallel comprehension's too).
        if cell.state.load(Ordering::Relaxed) == PENDING {
            return std::ptr::null_mut();
        }
        let mut arena = match code.jit.0.try_lock() {
            Ok(arena) => arena,
            // The compiling thread has the module: the list asks again on a later pass.
            Err(std::sync::TryLockError::WouldBlock) if away.is_some() => {
                return std::ptr::null_mut()
            }
            Err(_) => match code.jit.0.lock() {
                Ok(arena) => arena,
                Err(_) => return std::ptr::null_mut(),
            },
        };
        if arena.is_none() {
            *arena = vmjit_cg::Module::new().map(Box::new);
        }
        let Some(module) = arena.as_mut() else {
            cell.state.store(NEVER, Ordering::Relaxed);
            return std::ptr::null_mut();
        };
        let key = vc as *const VmCode as usize;
        let old = cell.code.load(Ordering::Acquire);
        // Another thread (a parallel comprehension's) compiled the list while this one
        // waited for the module: its machine code serves here too.
        // SAFETY: machine code a list points to lives as long as the program.
        if let Some(nat) = unsafe { old.as_ref() } {
            if !nat.stale.load(Ordering::Relaxed) && nat.entries.contains(&(pc as u32)) {
                return old;
            }
        }
        if old.is_null()
            && module
                .metas
                .get(&key)
                .is_some_and(|meta| meta.nothing_at.contains(&(pc as u32)))
        {
            return old;
        }
        let meta = module.metas.entry(key).or_default();
        if meta.spent(pc as u32, MAX_COMPILES, MAX_COMPILES_IN_ALL) {
            if !old.is_null() {
                // The last machine code stays; its wrong guesses leave to the list.
                // SAFETY: machine code a list points to lives as long as the program.
                unsafe { (*old).stale.store(false, Ordering::Relaxed) };
                unsafe { (*old).wanted.store(0, Ordering::Relaxed) };
                if unsafe { (*old).entries.contains(&0) } {
                    cell.call0
                        .store(unsafe { (*old).func } as usize, Ordering::Relaxed);
                }
            }
            return old;
        }
        meta.tried(pc as u32);
        let started = config().trace.then(std::time::Instant::now);
        // What the frame and the script hold is read here, on the running thread.
        meta.root(vc, slots, &interp.script, info, pc as u32);
        let python = crate::dict::python_rules_running();
        if let Some(whole) = away {
            cell.state.store(PENDING, Ordering::Relaxed);
            drop(arena);
            let job = Job {
                code: whole,
                vc: key,
                pc,
                python,
                started,
            };
            match send(job) {
                Ok(()) => return std::ptr::null_mut(),
                // No compiling thread: the list is compiled here after all.
                Err(job) => return build(code, vc, job.pc, job.started),
            }
        }
        drop(arena);
        build(code, vc, pc, started)
    }

    /// Makes the machine code [`compile`] prepared (its notes rooted in the frame), on the
    /// running thread or on the compiling one, and gives it to the list.
    fn build(
        code: &Compiled,
        vc: &VmCode,
        pc: usize,
        started: Option<std::time::Instant>,
    ) -> *mut Native {
        let cell = &vc.jit;
        let key = vc as *const VmCode as usize;
        let Ok(mut arena) = code.jit.0.lock() else {
            cell.state.store(NEVER, Ordering::Relaxed);
            return std::ptr::null_mut();
        };
        let Some(module) = arena.as_mut() else {
            cell.state.store(NEVER, Ordering::Relaxed);
            return std::ptr::null_mut();
        };
        let old = cell.code.load(Ordering::Acquire);
        let meta: Meta = module.metas.remove(&key).unwrap_or_default();
        // The code generator is given no chance to end the program: a list it fails on
        // simply stays an instruction list.
        let made = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            vmjit_cg::compile(module, code, vc, &meta)
        }))
        .unwrap_or(None);
        if let Some(started) = started {
            eprintln!(
                "ahsare jit: unit {} compiled at {} ({} instructions, try {}): {} in {} us",
                vc.unit,
                pc,
                vc.len(),
                meta.compiles,
                match &made {
                    Some(nat) => format!("entries {:?}", nat.entries),
                    None => "nothing".to_string(),
                },
                started.elapsed().as_micros()
            );
        }
        module.metas.insert(key, meta);
        match made {
            Some(nat) => {
                #[cfg(test)]
                MADE.with(|m| m.set(m.get() + 1));
                let call0 = if nat.entries.contains(&0) {
                    nat.func as usize
                } else {
                    0
                };
                let ptr = Box::into_raw(nat);
                module.natives.push(ptr);
                cell.code.store(ptr, Ordering::Release);
                cell.call0.store(call0, Ordering::Relaxed);
                cell.state.store(READY, Ordering::Relaxed);
                ptr
            }
            None => {
                if std::mem::take(&mut module.declined) {
                    // The whole function runs quicker as a list: its machine code, if it
                    // has any, is entered no more, and a call to it is handed over.
                    cell.call0.store(0, Ordering::Relaxed);
                    // SAFETY: as above.
                    if let Some(old) = unsafe { old.as_ref() } {
                        old.stale.store(true, Ordering::Relaxed);
                    }
                    cell.state.store(NEVER, Ordering::Relaxed);
                } else if old.is_null() {
                    // Once more from another start, unless the list has had its tries.
                    match module.metas.get_mut(&key) {
                        Some(meta) if !meta.spent(pc as u32, MAX_COMPILES, MAX_COMPILES_IN_ALL) => {
                            meta.nothing_at.push(pc as u32);
                            // It asks again only once it is hot again.
                            cell.state.store(0, Ordering::Relaxed);
                        }
                        _ => cell.state.store(NEVER, Ordering::Relaxed),
                    }
                } else {
                    // SAFETY: as above.
                    unsafe { (*old).stale.store(false, Ordering::Relaxed) };
                    cell.state.store(READY, Ordering::Relaxed);
                }
                old
            }
        }
    }

    /// The compiling thread's stack: Cranelift's room (`stack::with_compile_room`, 16 MiB in
    /// a debug build) and more. Address space a program that fills memory may want too, so
    /// no more than that.
    const COMPILER_STACK: usize = 32 * 1024 * 1024;

    /// A list given to the compiling thread.
    struct Job {
        /// The program the list is part of, kept alive until its machine code is made.
        code: std::sync::Arc<Compiled>,
        /// The list (`&VmCode`, inside `code`).
        vc: usize,
        pc: usize,
        /// Whether the program reads its maps by Python's rules (the code generator asks).
        python: bool,
        started: Option<std::time::Instant>,
    }

    /// The compiling thread, started on the first list it is given; `None` when no thread
    /// could be started.
    fn compiler() -> Option<&'static Mutex<std::sync::mpsc::Sender<Job>>> {
        static COMPILER: OnceLock<Option<Mutex<std::sync::mpsc::Sender<Job>>>> = OnceLock::new();
        COMPILER
            .get_or_init(|| {
                let (tx, rx) = std::sync::mpsc::channel::<Job>();
                std::thread::Builder::new()
                    .name("ahsare-jit".into())
                    .stack_size(COMPILER_STACK)
                    .spawn(move || {
                        crate::stack::declare_stack(COMPILER_STACK);
                        while let Ok(job) = rx.recv() {
                            crate::dict::set_insertion_order(job.python);
                            // SAFETY: the list lives inside `job.code`, which this job keeps.
                            let vc = unsafe { &*(job.vc as *const VmCode) };
                            let made = build(&job.code, vc, job.pc, job.started);
                            #[cfg(test)]
                            if !made.is_null() {
                                AWAY_MADE.fetch_add(1, Ordering::Relaxed);
                            }
                            #[cfg(not(test))]
                            let _ = made;
                        }
                    })
                    .ok()
                    .map(|_| Mutex::new(tx))
            })
            .as_ref()
    }

    fn send(job: Job) -> Result<(), Job> {
        let Some(tx) = compiler() else {
            return Err(job);
        };
        let Ok(tx) = tx.lock() else {
            return Err(job);
        };
        tx.send(job).map_err(|e| e.0)
    }

    #[cfg(test)]
    thread_local! {
        static AWAY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }

    #[cfg(test)]
    static AWAY_MADE: AtomicUsize = AtomicUsize::new(0);

    /// For the tests of this crate: how many lists the compiling thread gave machine code,
    /// for every test of the process.
    #[cfg(test)]
    pub(crate) fn away_made() -> usize {
        AWAY_MADE.load(Ordering::Relaxed)
    }

    /// For the tests of this crate: interpreters on this thread compile on the compiling
    /// thread (`true`) even under a test's threshold, as a run with the usual thresholds
    /// does.
    #[cfg(test)]
    pub(crate) fn compile_away(on: bool) {
        AWAY.with(|a| a.set(on));
    }

    /// The program to keep alive when a list of `code` is compiled on the compiling thread
    /// rather than by the running one; `None` for the running one: machine code off the
    /// usual thresholds (tests, `AHSARE_JIT_AT`) unless `AHSARE_JIT_BG=1`, `AHSARE_JIT_BG=0`,
    /// one core, a parallel comprehension's thread, or a list of another program.
    fn background(interp: &AhsareInterpreter, code: &Compiled) -> Option<std::sync::Arc<Compiled>> {
        #[cfg(test)]
        let wanted = AWAY.with(|a| a.get());
        #[cfg(not(test))]
        let wanted = config().away && EAGER.with(|e| e.get()).is_none();
        if !wanted || crate::interpreter::in_parallel() {
            return None;
        }
        let whole = interp.compiled();
        std::ptr::eq(&**whole, code).then(|| whole.clone())
    }

    /// For [`vmjit_cg`]: the per-list notes of a module.
    pub(crate) type Metas = HashMap<usize, Meta>;
}
