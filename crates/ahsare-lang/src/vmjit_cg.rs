//! Machine code for instruction lists: the code generator (see `vmjit.rs` for the plan).
//!
//! One list becomes one function. The function is entered at a loop's first instruction or
//! at the list's start, runs as far as it has an answer, and returns where the list goes on.
//!
//! # What the generated code knows
//!
//! For every place of the frame and every script-level name the list uses, the generator
//! follows what the place holds on the way through the list ([`Ty`]):
//!
//! * `Unk`: nothing is known; the frame holds the truth.
//! * `I`, `F`, `B`: an Int, a Float or a Bool, held in a register. The frame may be behind
//!   ([`Phys`]); before the list or `vm.rs` looks at it, the registers are written back.
//! * `U`: the place is empty.
//!
//! Where two ways through the list meet, a place keeps its kind only when both ways agree.
//! A loop is first assumed to agree with itself; the list is built again until what a loop
//! body leaves is what its start assumed.
//!
//! Where the generator needs a number and knows nothing, it guesses the kind the place
//! held when the list was compiled, tests the guess in the code, and leaves to the
//! instruction list when the test fails. The failed guess is noted, and the next
//! compilation of the list starts from it.
//!
//! # What keeps the frame right
//!
//! * A fast path tests everything first and changes something only after the last test, so
//!   a failed test finds the frame as the instruction found it.
//! * A place the generated code holds in a register holds nothing that has to be freed in
//!   the frame: the code tests that before it takes a place over.

use crate::ast::BinOp;
use crate::resolve::{Compiled, UnitInfo};
use crate::value::Value;
use crate::vm::{Op, Src, VmCode, CONST, GLOBAL, TEMP};
use crate::vmjit::{
    ahs_clear, ahs_step, Ctx, Metas, CTX_MISS_SITE, CTX_MISS_TAG, CTX_SCRIPT, CTX_SCRIPT_LEN,
    KIND_SHIFT, K_REFUSED,
};
use cranelift_codegen::ir::condcodes::{FloatCC, IntCC};
use cranelift_codegen::ir::{
    types, AbiParam, Block, InstBuilder, MemFlags, SigRef, Signature, Value as CValue,
};
use cranelift_codegen::settings::{self, Configurable};
use cranelift_codegen::Context;
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext, Switch, Variable};
use cranelift_jit::{JITBuilder, JITModule};
use cranelift_module::{default_libcall_names, Module as _};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU32};
use std::sync::OnceLock;

/// The size of a place of the frame, and of a script-level name.
const SIZE: i32 = 40;
/// Where an Int or a Float stands in its `Value`; a Bool stands at byte 1.
const PAYLOAD: i32 = 8;
const TAG_INT: u8 = 0;
const TAG_FLOAT: u8 = 1;
const TAG_BOOL: u8 = 2;
const TAG_UNIT: u8 = 3;

const _: () = {
    assert!(std::mem::size_of::<Value>() == SIZE as usize);
    assert!(std::mem::size_of::<Option<Value>>() == SIZE as usize);
};

/// What the generated code relies on beyond the declared layout of [`Value`], measured once.
pub(crate) struct Layout {
    /// Everything was found where it is expected; without that nothing is compiled.
    pub(crate) ok: bool,
    /// The first byte of a script-level name that stands for nothing (`None`).
    none_tag: u8,
}

pub(crate) fn layout() -> &'static Layout {
    static LAYOUT: OnceLock<Layout> = OnceLock::new();
    LAYOUT.get_or_init(|| {
        let byte = |v: &Option<Value>, at: usize| -> u8 {
            // SAFETY: a tag byte and the bytes of a number or Bool the value was built
            // with; all of them are initialised.
            unsafe { *(v as *const Option<Value> as *const u8).add(at) }
        };
        let word = |v: &Option<Value>| -> u64 {
            // SAFETY: as above, the eight bytes of the number.
            unsafe {
                std::ptr::read_unaligned(
                    (v as *const Option<Value> as *const u8).add(PAYLOAD as usize) as *const u64,
                )
            }
        };
        let int = Some(Value::Int(0x1122_3344_5566_7788));
        let float = Some(Value::Float(2.5));
        let yes = Some(Value::Bool(true));
        let no = Some(Value::Bool(false));
        let unit = Some(Value::Unit);
        let none: Option<Value> = None;
        let none_tag = byte(&none, 0);
        let ok = byte(&int, 0) == TAG_INT
            && word(&int) == 0x1122_3344_5566_7788
            && byte(&float, 0) == TAG_FLOAT
            && word(&float) == 2.5f64.to_bits()
            && byte(&yes, 0) == TAG_BOOL
            && byte(&yes, 1) == 1
            && byte(&no, 1) == 0
            && byte(&unit, 0) == TAG_UNIT
            && none_tag > 9;
        Layout { ok, none_tag }
    })
}

/// What a place holds, as far as the generator knows.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Ty {
    Unk,
    I,
    F,
    B,
    U,
}

impl Ty {
    fn typed(self) -> bool {
        matches!(self, Ty::I | Ty::F | Ty::B)
    }

    fn tag(self) -> u8 {
        match self {
            Ty::I => TAG_INT,
            Ty::F => TAG_FLOAT,
            Ty::B => TAG_BOOL,
            _ => TAG_UNIT,
        }
    }

    fn of_tag(tag: u8) -> Ty {
        match tag {
            TAG_INT => Ty::I,
            TAG_FLOAT => Ty::F,
            TAG_BOOL => Ty::B,
            TAG_UNIT => Ty::U,
            _ => Ty::Unk,
        }
    }

    fn of(value: &Value) -> Ty {
        match value {
            Value::Int(_) => Ty::I,
            Value::Float(_) => Ty::F,
            Value::Bool(_) => Ty::B,
            Value::Unit => Ty::U,
            _ => Ty::Unk,
        }
    }

    /// The more careful of two guesses (`Unk`: no guess).
    fn hint_meet(self, other: Ty) -> Ty {
        let rank = |t: Ty| match t {
            Ty::F => 0,
            Ty::I => 1,
            Ty::B => 2,
            _ => 3,
        };
        if rank(self) <= rank(other) {
            self
        } else {
            other
        }
    }
}

/// What the frame holds for a place the generator knows the kind of.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Phys {
    /// The very value.
    Sync,
    /// `Unit`.
    UnitMem,
    /// Some number, Bool or `Unit`: nothing that has to be freed.
    Junk,
}

/// The state of all places at one point of the list.
#[derive(Clone, PartialEq, Debug)]
struct St {
    ty: Vec<Ty>,
    phys: Vec<Phys>,
    /// For `Unk` and `U`: the kind to guess when a number is needed.
    hint: Vec<Ty>,
}

impl St {
    fn unknown(n: usize) -> St {
        St {
            ty: vec![Ty::Unk; n],
            phys: vec![Phys::Sync; n],
            hint: vec![Ty::Unk; n],
        }
    }

    fn from_kinds(kinds: &[Ty]) -> St {
        St {
            ty: kinds.to_vec(),
            phys: kinds
                .iter()
                .map(|k| if *k == Ty::U { Phys::UnitMem } else { Phys::Sync })
                .collect(),
            hint: kinds
                .iter()
                .map(|k| if k.typed() { *k } else { Ty::Unk })
                .collect(),
        }
    }

    /// What holds on both of two ways.
    fn meet(&self, other: &St) -> St {
        let mut out = self.clone();
        for at in 0..out.ty.len() {
            let hint = self.hint[at].hint_meet(other.hint[at]);
            if self.ty[at] == other.ty[at] {
                if self.phys[at] != other.phys[at] {
                    out.phys[at] = Phys::Junk;
                }
            } else {
                out.ty[at] = Ty::Unk;
                out.phys[at] = Phys::Sync;
            }
            out.hint[at] = hint;
        }
        out
    }
}

/// One compiled list.
pub(crate) struct Native {
    pub(crate) func: unsafe extern "C" fn(*mut Ctx, *mut Value, *const UnitInfo, u64, u64) -> u64,
    /// The instructions the code can be entered at.
    pub(crate) entries: Box<[u32]>,
    /// How many script-level names there have to be.
    pub(crate) script_len: u64,
    /// A guess did not hold, or the frame was another one: compile again when asked next.
    pub(crate) stale: AtomicBool,
    /// How often the code was asked to start where it cannot.
    pub(crate) wanted: AtomicU32,
    pub(crate) refused: AtomicU32,
}

/// What is remembered about a list between its compilations.
#[derive(Default)]
pub(crate) struct Meta {
    pub(crate) compiles: u32,
    /// The script-level names the list reads or writes itself, in a fixed order: they are
    /// the places after the frame's.
    globals: Option<Vec<u32>>,
    /// Where the list was asked to start, with the kinds its places held then.
    roots: Vec<(u32, Vec<Ty>)>,
    /// Guesses that did not hold, by site: the kind met instead, `Unk` for no more guessing.
    guesses: HashMap<u32, Ty>,
}

impl Meta {
    pub(crate) fn missed(&mut self, site: u32, tag: u8) {
        let met = Ty::of_tag(tag);
        let next = match self.guesses.get(&site) {
            // A second kind at the same site: no fast path there.
            Some(_) => Ty::Unk,
            None if met.typed() => met,
            None => Ty::Unk,
        };
        self.guesses.insert(site, next);
    }

    /// Notes that the list should start at `pc`, with the frame and the names as they are.
    pub(crate) fn root(&mut self, vc: &VmCode, slots: &[Value], script: &[Option<Value>], pc: u32) {
        let globals = self.globals.get_or_insert_with(|| globals_of(vc));
        let mut kinds: Vec<Ty> = slots[..vc.frame].iter().map(Ty::of).collect();
        for id in globals.iter() {
            kinds.push(match script.get(*id as usize) {
                Some(Some(val)) => Ty::of(val),
                _ => Ty::Unk,
            });
        }
        match self.roots.iter_mut().find(|(at, _)| *at == pc) {
            Some((_, old)) => {
                if self.compiles > 3 {
                    // The kinds keep changing: only what was the same both times.
                    for (o, n) in old.iter_mut().zip(kinds) {
                        if *o != n {
                            *o = Ty::Unk;
                        }
                    }
                } else {
                    *old = kinds;
                }
            }
            None => self.roots.push((pc, kinds)),
        }
    }
}

/// The script-level names the fast paths of a list touch.
fn globals_of(vc: &VmCode) -> Vec<u32> {
    let mut out: Vec<u32> = Vec::new();
    let mut add = |id: u32| {
        if !out.contains(&id) {
            out.push(id);
        }
    };
    for op in vc.ops.iter() {
        let (srcs, id) = operands(op);
        for src in srcs.into_iter().flatten() {
            if src.kind() == GLOBAL {
                add(src.at() as u32);
            }
        }
        if let Some(id) = id {
            add(id);
        }
    }
    out
}

/// The operands of the instructions that have a fast path, and the name they store into.
fn operands(op: &Op) -> ([Option<Src>; 3], Option<u32>) {
    match *op {
        Op::Load { src, .. } => ([Some(src), None, None], None),
        Op::SetG { id, src } | Op::LetG { id, src } => ([Some(src), None, None], Some(id)),
        Op::Bin { a, b, .. }
        | Op::BinK { a, b, .. }
        | Op::JmpCmp { a, b, .. }
        | Op::JmpCmpNot { a, b, .. }
        | Op::JmpCmpK { a, b, .. }
        | Op::JmpCmpNotK { a, b, .. }
        | Op::LoopCmp { a, b, .. } => ([Some(a), Some(b), None], None),
        Op::JmpIf { a, .. } | Op::JmpIfNot { a, .. } => ([Some(a), None, None], None),
        Op::AddTo { src, .. } | Op::ArithTo { src, .. } | Op::AddToK { src, .. } => {
            ([Some(src), None, None], None)
        }
        Op::AddG { id, src } | Op::ArithG { id, src, .. } | Op::AddGK { id, src, .. } => {
            ([Some(src), None, None], Some(id))
        }
        _ => ([None, None, None], None),
    }
}

/// Where an instruction may go on besides the next one, and whether it may go on there.
fn flow_of(op: &Op) -> (Option<u32>, bool) {
    match *op {
        Op::Jmp { to } => (Some(to), false),
        Op::JmpIf { to, .. }
        | Op::JmpIfNot { to, .. }
        | Op::JmpCmp { to, .. }
        | Op::JmpCmpNot { to, .. }
        | Op::JmpCmpK { to, .. }
        | Op::JmpCmpNotK { to, .. }
        | Op::LoopCmp { to, .. }
        | Op::Index2 { to, .. }
        | Op::MapBump { to, .. }
        | Op::JmpHasG { to, .. } => (Some(to), true),
        Op::ForLoop { exit, .. } | Op::ForInNext { exit, .. } => (Some(exit), true),
        Op::ForNext { body, .. } | Op::ForInMore { body, .. } => (Some(body), true),
        Op::Ret { .. } | Op::RetVal { .. } | Op::Out { .. } => (None, false),
        _ => (None, true),
    }
}

/// The JIT module of one program and what belongs to it.
pub(crate) struct Module {
    jit: Option<JITModule>,
    pub(crate) natives: Vec<*mut Native>,
    pub(crate) metas: Metas,
    fctx: FunctionBuilderContext,
    cctx: Context,
}

impl Module {
    pub(crate) fn new() -> Option<Module> {
        let mut flags = settings::builder();
        for (k, v) in [
            ("opt_level", "speed"),
            ("use_colocated_libcalls", "false"),
            // The functions of `vmjit.rs` are called through constant addresses.
            ("is_pic", "false"),
            (
                "enable_verifier",
                if cfg!(debug_assertions) { "true" } else { "false" },
            ),
        ] {
            flags.set(k, v).ok()?;
        }
        let isa = cranelift_native::builder()
            .ok()?
            .finish(settings::Flags::new(flags))
            .ok()?;
        if isa.pointer_bits() != 64 {
            return None;
        }
        let jit = JITModule::new(JITBuilder::with_isa(isa, default_libcall_names()));
        let cctx = jit.make_context();
        Some(Module {
            jit: Some(jit),
            natives: Vec::new(),
            metas: HashMap::new(),
            fctx: FunctionBuilderContext::new(),
            cctx,
        })
    }
}

impl Drop for Module {
    fn drop(&mut self) {
        for nat in self.natives.drain(..) {
            // SAFETY: made by `Box::into_raw` in `vmjit.rs`; the lists that pointed to it go
            // with the program this module belongs to.
            drop(unsafe { Box::from_raw(nat) });
        }
        if let Some(jit) = self.jit.take() {
            // SAFETY: the program is gone, so no machine code of it runs or will run.
            unsafe { jit.free_memory() };
        }
    }
}

/// Compiles the list `vc` for the starts `meta` holds.
pub(crate) fn compile(
    module: &mut Module,
    _code: &Compiled,
    vc: &VmCode,
    meta: &Meta,
) -> Option<Box<Native>> {
    let jit = module.jit.as_mut()?;
    let ptr = jit.target_config().pointer_type();
    let mut sig = jit.make_signature();
    for _ in 0..5 {
        sig.params.push(AbiParam::new(ptr));
    }
    sig.returns.push(AbiParam::new(types::I64));
    let mut step_sig = jit.make_signature();
    for _ in 0..6 {
        step_sig.params.push(AbiParam::new(ptr));
    }
    step_sig.returns.push(AbiParam::new(types::I64));
    let mut clear_sig = jit.make_signature();
    for _ in 0..3 {
        clear_sig.params.push(AbiParam::new(ptr));
    }

    let t0 = std::time::Instant::now();
    let mut rounds = 0;
    let mut back_prev: HashMap<u32, Vec<St>> = HashMap::new();
    let mut done: Option<(Vec<u32>, u64)> = None;
    for round in 0..12 {
        rounds += 1;
        module.cctx.clear();
        module.cctx.func.signature = sig.clone();
        let b = FunctionBuilder::new(&mut module.cctx.func, &mut module.fctx);
        let mut cg = Cg::new(b, vc, meta, &back_prev, round >= 8, &step_sig, &clear_sig);
        let ok = cg.build();
        let entries = cg.entries.iter().map(|(pc, _)| *pc).collect::<Vec<_>>();
        let script_len = cg.script_len();
        let back_now = std::mem::take(&mut cg.back_now);
        cg.b.seal_all_blocks();
        cg.b.finalize();
        if ok {
            done = Some((entries, script_len));
            break;
        }
        back_prev = back_now;
    }
    let (entries, script_len) = done?;
    if entries.is_empty() {
        return None;
    }
    let t1 = std::time::Instant::now();
    let id = jit.declare_anonymous_function(&sig).ok()?;
    if jit.define_function(id, &mut module.cctx).is_err() {
        jit.clear_context(&mut module.cctx);
        return None;
    }
    let t2 = std::time::Instant::now();
    jit.clear_context(&mut module.cctx);
    jit.finalize_definitions().ok()?;
    if std::env::var_os("AHSARE_JIT_TRACE").is_some() {
        eprintln!("  rounds {rounds} build {:?} define {:?} finalize {:?}", t1 - t0, t2 - t1, t2.elapsed());
    }
    let code = jit.get_finalized_function(id);
    // SAFETY: the function was compiled with the signature `sig`, which is this type in
    // the host's calling convention.
    let func = unsafe {
        std::mem::transmute::<
            *const u8,
            unsafe extern "C" fn(*mut Ctx, *mut Value, *const UnitInfo, u64, u64) -> u64,
        >(code)
    };
    Some(Box::new(Native {
        func,
        entries: entries.into(),
        script_len,
        stale: AtomicBool::new(false),
        wanted: AtomicU32::new(0),
        refused: AtomicU32::new(0),
    }))
}

/// What reading an operand gave.
enum Read {
    /// A number or a Bool, in a register.
    Val(Ty, CValue),
    /// `Unit`.
    Unit,
    /// Nothing the fast paths can use.
    No,
}

/// A block that is filled when the list has been walked.
enum Later {
    /// A way from one instruction to the first one of a block, with the state it brings.
    Edge { blk: Block, st: St, target: u32 },
    /// Leaves to the instruction list before the instruction `pc`.
    Exit { blk: Block, st: St, pc: u32 },
    /// Notes a guess that did not hold, then leaves through `exit`.
    Miss {
        blk: Block,
        site: u32,
        tag: CValue,
        exit: Block,
    },
}

struct Cg<'a> {
    b: FunctionBuilder<'a>,
    vc: &'a VmCode,
    meta: &'a Meta,
    globals: &'a [u32],
    nframe: usize,
    nloc: usize,
    // The function's arguments.
    ctx: CValue,
    slots: CValue,
    info: CValue,
    /// The instruction the function is entered at.
    entry_pc: CValue,
    dn: CValue,
    /// The start of the script-level names.
    sp: Variable,
    vi: Vec<Variable>,
    vf: Vec<Variable>,
    leaders: Vec<bool>,
    candidates: Vec<bool>,
    blocks: HashMap<u32, Block>,
    ins: HashMap<u32, St>,
    later: Vec<Later>,
    back_prev: &'a HashMap<u32, Vec<St>>,
    back_now: HashMap<u32, Vec<St>>,
    careful: bool,
    entries: Vec<(u32, Block)>,
    dispatch: Block,
    refuse: Block,
    step_sig: SigRef,
    clear_sig: SigRef,
    // The instruction being compiled.
    pre: Option<St>,
    exit: Option<Block>,
    pc: u32,
    ok: bool,
}

impl<'a> Cg<'a> {
    #[allow(clippy::too_many_arguments)]
    fn new(
        mut b: FunctionBuilder<'a>,
        vc: &'a VmCode,
        meta: &'a Meta,
        back_prev: &'a HashMap<u32, Vec<St>>,
        careful: bool,
        step_sig: &Signature,
        clear_sig: &Signature,
    ) -> Cg<'a> {
        let globals: &[u32] = meta.globals.as_deref().unwrap_or(&[]);
        let nframe = vc.frame;
        let nloc = nframe + globals.len();
        let entry = b.create_block();
        b.append_block_params_for_function_params(entry);
        b.switch_to_block(entry);
        let params = b.block_params(entry).to_vec();
        let mut next_var = 0u32;
        let mut var = |b: &mut FunctionBuilder<'a>, ty| {
            let v = Variable::from_u32(next_var);
            next_var += 1;
            b.declare_var(v, ty);
            v
        };
        let sp = var(&mut b, types::I64);
        let vi = (0..nloc).map(|_| var(&mut b, types::I64)).collect();
        let vf = (0..nloc).map(|_| var(&mut b, types::F64)).collect();
        let start = b
            .ins()
            .load(types::I64, MemFlags::trusted(), params[0], CTX_SCRIPT);
        b.def_var(sp, start);
        let dispatch = b.create_block();
        b.ins().jump(dispatch, &[]);
        let refuse = b.create_block();

        let n = vc.ops.len();
        let mut leaders = vec![false; n + 1];
        let mut candidates = vec![false; n + 1];
        leaders[0] = true;
        candidates[0] = true;
        for (pc, op) in vc.ops.iter().enumerate() {
            if let (Some(to), _) = flow_of(op) {
                leaders[to as usize] = true;
            }
            match *op {
                Op::ForNext { body: at, .. }
                | Op::ForInMore { body: at, .. }
                | Op::LoopCmp { to: at, .. } => candidates[at as usize] = true,
                Op::LoopPass { .. } => {
                    leaders[pc + 1] = true;
                    candidates[pc + 1] = true;
                }
                _ => {}
            }
        }
        let blocks = (0..n as u32)
            .filter(|pc| leaders[*pc as usize])
            .map(|pc| (pc, b.create_block()))
            .collect();
        let step_sig = b.import_signature(step_sig.clone());
        let clear_sig = b.import_signature(clear_sig.clone());
        Cg {
            b,
            vc,
            meta,
            globals,
            nframe,
            nloc,
            ctx: params[0],
            slots: params[1],
            info: params[2],
            entry_pc: params[3],
            dn: params[4],
            sp,
            vi,
            vf,
            leaders,
            candidates,
            blocks,
            ins: HashMap::new(),
            later: Vec::new(),
            back_prev,
            back_now: HashMap::new(),
            careful,
            entries: Vec::new(),
            dispatch,
            refuse,
            step_sig,
            clear_sig,
            pre: None,
            exit: None,
            pc: 0,
            ok: true,
        }
    }

    fn script_len(&self) -> u64 {
        self.globals.iter().map(|id| *id as u64 + 1).max().unwrap_or(0)
    }

    // ----- places ---------------------------------------------------------------------------

    fn gloc(&self, id: u32) -> Option<usize> {
        self.globals
            .iter()
            .position(|g| *g == id)
            .map(|at| self.nframe + at)
    }

    /// The place an operand names; `None` for a literal.
    fn loc_of(&self, src: Src) -> Option<usize> {
        match src.kind() {
            CONST => None,
            GLOBAL => self.gloc(src.at() as u32),
            _ => Some(src.at()),
        }
    }

    /// The address of the place `loc`, as a base and a distance.
    fn addr(&mut self, loc: usize) -> (CValue, i32) {
        if loc < self.nframe {
            (self.slots, loc as i32 * SIZE)
        } else {
            let id = self.globals[loc - self.nframe];
            (self.b.use_var(self.sp), id as i32 * SIZE)
        }
    }

    fn tag_of(&mut self, loc: usize) -> CValue {
        let (base, off) = self.addr(loc);
        self.b.ins().load(types::I8, MemFlags::trusted(), base, off)
    }

    fn store_tag(&mut self, loc: usize, tag: u8) {
        let (base, off) = self.addr(loc);
        let tag = self.b.ins().iconst(types::I8, tag as i64);
        self.b.ins().store(MemFlags::trusted(), tag, base, off);
    }

    /// Reads the number or Bool the frame holds in `loc` into the place's register.
    fn load_payload(&mut self, loc: usize, ty: Ty) -> CValue {
        let (base, off) = self.addr(loc);
        match ty {
            Ty::F => {
                let v = self
                    .b
                    .ins()
                    .load(types::F64, MemFlags::trusted(), base, off + PAYLOAD);
                self.b.def_var(self.vf[loc], v);
                v
            }
            Ty::B => {
                let v = self
                    .b
                    .ins()
                    .uload8(types::I64, MemFlags::trusted(), base, off + 1);
                self.b.def_var(self.vi[loc], v);
                v
            }
            _ => {
                let v = self
                    .b
                    .ins()
                    .load(types::I64, MemFlags::trusted(), base, off + PAYLOAD);
                self.b.def_var(self.vi[loc], v);
                v
            }
        }
    }

    /// Writes what `st` knows about `loc` to the frame, if the frame is behind.
    fn flush_loc(&mut self, st: &St, loc: usize) {
        match (st.ty[loc], st.phys[loc]) {
            (Ty::Unk, _) | (_, Phys::Sync) | (Ty::U, Phys::UnitMem) => {}
            (Ty::U, _) => self.store_tag(loc, TAG_UNIT),
            (ty, _) => {
                self.store_tag(loc, ty.tag());
                let (base, off) = self.addr(loc);
                match ty {
                    Ty::F => {
                        let v = self.b.use_var(self.vf[loc]);
                        self.b
                            .ins()
                            .store(MemFlags::trusted(), v, base, off + PAYLOAD);
                    }
                    Ty::B => {
                        let v = self.b.use_var(self.vi[loc]);
                        self.b.ins().istore8(MemFlags::trusted(), v, base, off + 1);
                    }
                    _ => {
                        let v = self.b.use_var(self.vi[loc]);
                        self.b
                            .ins()
                            .store(MemFlags::trusted(), v, base, off + PAYLOAD);
                    }
                }
            }
        }
    }

    /// Brings the whole frame up to date.
    fn flush(&mut self, st: &mut St) {
        for loc in 0..self.nloc {
            self.flush_loc(st, loc);
            if st.ty[loc] == Ty::U {
                st.phys[loc] = Phys::UnitMem;
            } else {
                st.phys[loc] = Phys::Sync;
            }
        }
    }

    /// After `vm.rs` ran an instruction: nothing is known, the old kinds are guesses.
    fn kill(&mut self, st: &mut St) {
        for loc in 0..self.nloc {
            if st.ty[loc].typed() {
                st.hint[loc] = st.ty[loc];
            }
            st.ty[loc] = Ty::Unk;
            st.phys[loc] = Phys::Sync;
        }
    }

    // ----- leaving and guessing -------------------------------------------------------------

    /// The block that leaves to the instruction list before the instruction in hand.
    fn exit_blk(&mut self) -> Block {
        if let Some(blk) = self.exit {
            return blk;
        }
        let blk = self.b.create_block();
        self.b.set_cold_block(blk);
        self.exit = Some(blk);
        let st = self.pre.clone().unwrap_or_else(|| St::unknown(self.nloc));
        self.later.push(Later::Exit {
            blk,
            st,
            pc: self.pc,
        });
        blk
    }

    /// Leaves to the instruction list when `fail` is not zero.
    fn guard(&mut self, fail: CValue) {
        let exit = self.exit_blk();
        let cont = self.b.create_block();
        self.b.ins().brif(fail, exit, &[], cont, &[]);
        self.b.switch_to_block(cont);
    }

    /// The kind to guess for the operand `k` of the instruction in hand.
    fn guess(&self, k: u32, hint: Ty) -> Ty {
        match self.meta.guesses.get(&(self.pc << 8 | k)) {
            Some(kind) => *kind,
            None => hint,
        }
    }

    /// The number or Bool in the place `loc`, for the operand `k`.
    fn read_loc(&mut self, st: &mut St, loc: usize, k: u32) -> Read {
        match st.ty[loc] {
            Ty::I | Ty::B => Read::Val(st.ty[loc], self.b.use_var(self.vi[loc])),
            Ty::F => Read::Val(Ty::F, self.b.use_var(self.vf[loc])),
            Ty::U => Read::Unit,
            Ty::Unk => {
                let kind = self.guess(k, st.hint[loc]);
                if !kind.typed() {
                    return Read::No;
                }
                let tag = self.tag_of(loc);
                let exit = self.exit_blk();
                let miss = self.b.create_block();
                self.b.set_cold_block(miss);
                self.later.push(Later::Miss {
                    blk: miss,
                    site: self.pc << 8 | k,
                    tag,
                    exit,
                });
                let cont = self.b.create_block();
                let wrong = self.b.ins().icmp_imm(IntCC::NotEqual, tag, kind.tag() as i64);
                self.b.ins().brif(wrong, miss, &[], cont, &[]);
                self.b.switch_to_block(cont);
                let v = self.load_payload(loc, kind);
                st.ty[loc] = kind;
                st.hint[loc] = kind;
                st.phys[loc] = Phys::Sync;
                Read::Val(kind, v)
            }
        }
    }

    /// The operand `src`, the `k`th of the instruction in hand.
    fn read(&mut self, st: &mut St, src: Src, k: u32) -> Read {
        match self.loc_of(src) {
            Some(loc) => self.read_loc(st, loc, k),
            None if src.kind() == CONST => match &self.vc.consts[src.at()] {
                Value::Int(n) => Read::Val(Ty::I, self.b.ins().iconst(types::I64, *n)),
                Value::Float(f) => Read::Val(Ty::F, self.b.ins().f64const(*f)),
                Value::Bool(v) => Read::Val(Ty::B, self.b.ins().iconst(types::I64, *v as i64)),
                Value::Unit => Read::Unit,
                _ => Read::No,
            },
            None => Read::No,
        }
    }

    /// The whole-number literal an operand is.
    fn konst(&self, src: Src) -> Option<i64> {
        match (src.kind(), self.vc.consts.get(src.at())) {
            (CONST, Some(Value::Int(n))) => Some(*n),
            _ => None,
        }
    }

    /// A temporary that was read is empty.
    fn take(&mut self, st: &mut St, src: Src) {
        if src.kind() == TEMP {
            self.set_unit(st, src.at());
        }
    }

    fn set_unit(&mut self, st: &mut St, loc: usize) {
        if st.ty[loc].typed() {
            st.hint[loc] = st.ty[loc];
        }
        st.phys[loc] = match (st.ty[loc], st.phys[loc]) {
            (Ty::U, phys) => phys,
            (_, Phys::UnitMem) => Phys::UnitMem,
            _ => Phys::Junk,
        };
        st.ty[loc] = Ty::U;
    }

    /// Before a store into `loc`: what the frame holds there must be nothing to free. A
    /// script-level name that stands for nothing may be taken over when `none` says so.
    fn prep_write(&mut self, st: &mut St, loc: usize, none: bool) {
        if st.ty[loc] != Ty::Unk {
            return;
        }
        let tag = self.tag_of(loc);
        let mut owns = self
            .b
            .ins()
            .icmp_imm(IntCC::UnsignedGreaterThan, tag, TAG_UNIT as i64);
        if none {
            let some = self
                .b
                .ins()
                .icmp_imm(IntCC::NotEqual, tag, layout().none_tag as i64);
            owns = self.b.ins().band(owns, some);
        }
        self.guard(owns);
        st.ty[loc] = Ty::U;
        st.phys[loc] = Phys::Junk;
    }

    /// `loc` holds the number or Bool `v` from here on (after [`Self::prep_write`]).
    fn write(&mut self, st: &mut St, loc: usize, ty: Ty, v: CValue) {
        match ty {
            Ty::F => self.b.def_var(self.vf[loc], v),
            _ => self.b.def_var(self.vi[loc], v),
        }
        st.phys[loc] = match st.phys[loc] {
            Phys::UnitMem if st.ty[loc] != Ty::Unk => Phys::UnitMem,
            _ => Phys::Junk,
        };
        st.ty[loc] = ty;
        st.hint[loc] = ty;
    }

    // ----- arithmetic -----------------------------------------------------------------------

    /// Whether [`Self::arith`] has code for `a op b`.
    fn arith_ok(op: BinOp, a: Ty, b: Ty) -> bool {
        let cmp = matches!(
            op,
            BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge
        );
        match (a, b) {
            (Ty::I, Ty::I) => {
                cmp || matches!(
                    op,
                    BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Rem
                )
            }
            (Ty::F, Ty::F) | (Ty::I, Ty::F) | (Ty::F, Ty::I) => {
                cmp || matches!(op, BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div)
            }
            _ => false,
        }
    }

    fn as_float(&mut self, ty: Ty, v: CValue) -> CValue {
        if ty == Ty::I {
            self.b.ins().fcvt_from_sint(types::F64, v)
        } else {
            v
        }
    }

    /// `a op b` for two numbers, as `number_plain` answers it; the cases it has no answer
    /// for leave to the instruction list. `kb` is `b` when it is a whole-number literal.
    fn arith(
        &mut self,
        op: BinOp,
        (ta, a): (Ty, CValue),
        (tb, b): (Ty, CValue),
        kb: Option<i64>,
    ) -> (Ty, CValue) {
        if let Some(cc) = self.compare(op, (ta, a), (tb, b)) {
            return (Ty::B, self.b.ins().uextend(types::I64, cc));
        }
        if ta == Ty::I && tb == Ty::I {
            let v = match op {
                BinOp::Add | BinOp::Sub | BinOp::Mul => {
                    let (v, over) = match op {
                        BinOp::Add => self.b.ins().sadd_overflow(a, b),
                        BinOp::Sub => self.b.ins().ssub_overflow(a, b),
                        _ => self.b.ins().smul_overflow(a, b),
                    };
                    self.guard(over);
                    v
                }
                _ => {
                    // Division: no answer for a zero divisor, nor for the one quotient that
                    // does not fit.
                    match kb {
                        Some(0) => {
                            let yes = self.b.ins().iconst(types::I8, 1);
                            self.guard(yes);
                        }
                        Some(-1) => {
                            let min = self.b.ins().icmp_imm(IntCC::Equal, a, i64::MIN);
                            self.guard(min);
                        }
                        Some(_) => {}
                        None => {
                            let zero = self.b.ins().icmp_imm(IntCC::Equal, b, 0);
                            self.guard(zero);
                            let minus = self.b.ins().icmp_imm(IntCC::Equal, b, -1);
                            let min = self.b.ins().icmp_imm(IntCC::Equal, a, i64::MIN);
                            let both = self.b.ins().band(minus, min);
                            self.guard(both);
                        }
                    }
                    if op == BinOp::Div {
                        self.b.ins().sdiv(a, b)
                    } else {
                        self.b.ins().srem(a, b)
                    }
                }
            };
            return (Ty::I, v);
        }
        let (a, b) = (self.as_float(ta, a), self.as_float(tb, b));
        let v = match op {
            BinOp::Add => self.b.ins().fadd(a, b),
            BinOp::Sub => self.b.ins().fsub(a, b),
            BinOp::Mul => self.b.ins().fmul(a, b),
            _ => {
                let zero = self.b.ins().f64const(0.0);
                let by_zero = self.b.ins().fcmp(FloatCC::Equal, b, zero);
                self.guard(by_zero);
                self.b.ins().fdiv(a, b)
            }
        };
        (Ty::F, v)
    }

    /// Whether `a op b` holds, for a comparison of two numbers.
    fn compare(&mut self, op: BinOp, (ta, a): (Ty, CValue), (tb, b): (Ty, CValue)) -> Option<CValue> {
        if ta == Ty::I && tb == Ty::I {
            let cc = match op {
                BinOp::Eq => IntCC::Equal,
                BinOp::Ne => IntCC::NotEqual,
                BinOp::Lt => IntCC::SignedLessThan,
                BinOp::Le => IntCC::SignedLessThanOrEqual,
                BinOp::Gt => IntCC::SignedGreaterThan,
                BinOp::Ge => IntCC::SignedGreaterThanOrEqual,
                _ => return None,
            };
            return Some(self.b.ins().icmp(cc, a, b));
        }
        let cc = match op {
            BinOp::Eq => FloatCC::Equal,
            BinOp::Ne => FloatCC::NotEqual,
            BinOp::Lt => FloatCC::LessThan,
            BinOp::Le => FloatCC::LessThanOrEqual,
            BinOp::Gt => FloatCC::GreaterThan,
            BinOp::Ge => FloatCC::GreaterThanOrEqual,
            _ => return None,
        };
        let (a, b) = (self.as_float(ta, a), self.as_float(tb, b));
        Some(self.b.ins().fcmp(cc, a, b))
    }

    fn is_cmp(op: BinOp) -> bool {
        matches!(
            op,
            BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge
        )
    }

    // ----- the way through the list ---------------------------------------------------------

    /// A block for the way from the instruction in hand to `target` with the state `st`.
    fn edge(&mut self, target: u32, st: St) -> Block {
        let blk = self.b.create_block();
        if target <= self.pc {
            self.back_now.entry(target).or_default().push(st.clone());
        }
        self.later.push(Later::Edge { blk, st, target });
        blk
    }

    /// Has `vm.rs` run the instruction in hand, and goes on where it says: at the next
    /// instruction, at `alt`, or in the instruction list.
    fn step(&mut self, st: &mut St, alt: Option<u32>) -> bool {
        self.flush(st);
        let f = self.b.ins().iconst(types::I64, ahs_step as *const () as usize as i64);
        let vc = self
            .b
            .ins()
            .iconst(types::I64, self.vc as *const VmCode as usize as i64);
        let pc = self.b.ins().iconst(types::I64, self.pc as i64);
        let call = self.b.ins().call_indirect(
            self.step_sig,
            f,
            &[self.ctx, vc, self.slots, self.info, pc, self.dn],
        );
        let at = self.b.inst_results(call)[0];
        let sp = self
            .b
            .ins()
            .load(types::I64, MemFlags::trusted(), self.ctx, CTX_SCRIPT);
        self.b.def_var(self.sp, sp);
        self.kill(st);
        let next = self.b.create_block();
        let other = self.b.create_block();
        let on = self
            .b
            .ins()
            .icmp_imm(IntCC::Equal, at, self.pc as i64 + 1);
        self.b.ins().brif(on, next, &[], other, &[]);
        self.b.switch_to_block(other);
        if let Some(to) = alt {
            let there = self.edge(to, st.clone());
            let away = self.b.create_block();
            let jumped = self.b.ins().icmp_imm(IntCC::Equal, at, to as i64);
            self.b.ins().brif(jumped, there, &[], away, &[]);
            self.b.switch_to_block(away);
        }
        self.b.ins().return_(&[at]);
        self.b.switch_to_block(next);
        true
    }

    /// Leaves to the instruction list at the instruction in hand, for good.
    fn leave(&mut self, st: &mut St) -> bool {
        self.flush(st);
        let at = self.b.ins().iconst(types::I64, self.pc as i64);
        self.b.ins().return_(&[at]);
        false
    }

    /// Goes to `to` when `cond` is `sense`, else on.
    fn branch(&mut self, st: &St, cond: CValue, sense: bool, to: u32) {
        let there = self.edge(to, st.clone());
        let on = self.b.create_block();
        if sense {
            self.b.ins().brif(cond, there, &[], on, &[]);
        } else {
            self.b.ins().brif(cond, on, &[], there, &[]);
        }
        self.b.switch_to_block(on);
    }

    /// `target op= src`, as `number_to` does it.
    fn update(&mut self, st: &mut St, target: Option<usize>, op: BinOp, src: Src, release: bool) -> bool {
        let Some(target) = target else {
            return self.step(st, None);
        };
        let Read::Val(tt, tv) = self.read_loc(st, target, 0) else {
            return self.step(st, None);
        };
        let Read::Val(ts, sv) = self.read(st, src, 1) else {
            return self.step(st, None);
        };
        let ok = match (tt, ts) {
            (Ty::I, Ty::I) => matches!(
                op,
                BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Rem
            ),
            (Ty::F, Ty::F) | (Ty::F, Ty::I) => {
                matches!(op, BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div)
            }
            _ => false,
        };
        if !ok {
            return self.step(st, None);
        }
        let (ty, v) = self.arith(op, (tt, tv), (ts, sv), self.konst(src));
        if release {
            self.take(st, src);
        }
        self.write(st, target, ty, v);
        true
    }

    /// Compiles the instruction at `self.pc`; `false` when the list does not go on with
    /// the next one.
    fn op(&mut self, st: &mut St) -> bool {
        let op = self.vc.ops[self.pc as usize];
        self.pre = Some(st.clone());
        self.exit = None;
        match op {
            Op::Load { dst, src } => match self.read(st, src, 0) {
                Read::Val(ty, v) => {
                    self.prep_write(st, dst as usize, false);
                    self.take(st, src);
                    self.write(st, dst as usize, ty, v);
                    true
                }
                Read::Unit => {
                    self.prep_write(st, dst as usize, false);
                    self.take(st, src);
                    self.set_unit(st, dst as usize);
                    true
                }
                Read::No => self.step(st, None),
            },
            Op::SetG { id, src } | Op::LetG { id, src } => {
                let Some(g) = self.gloc(id) else {
                    return self.step(st, None);
                };
                match self.read(st, src, 0) {
                    Read::Val(ty, v) => {
                        self.prep_write(st, g, matches!(op, Op::LetG { .. }));
                        self.take(st, src);
                        self.write(st, g, ty, v);
                        true
                    }
                    _ => self.step(st, None),
                }
            }
            Op::Bin { op, dst, a, b } => self.bin(st, op, dst as usize, a, b),
            Op::BinK { op, dst, a, b, .. } => self.bin(st, op, dst as usize, a, b),
            Op::JmpCmp { op, a, b, to } | Op::JmpCmpK { op, a, b, to, .. } => {
                self.jump_cmp(st, op, a, b, true, to)
            }
            Op::JmpCmpNot { op, a, b, to } | Op::JmpCmpNotK { op, a, b, to, .. } => {
                self.jump_cmp(st, op, a, b, false, to)
            }
            Op::LoopCmp { op, t, a, b, to } => {
                let (Read::Val(ta, va), Read::Val(tb, vb)) =
                    (self.read(st, a, 0), self.read(st, b, 1))
                else {
                    return self.step(st, Some(to));
                };
                if !Self::is_cmp(op) || !Self::arith_ok(op, ta, tb) {
                    return self.step(st, Some(to));
                }
                let Read::Val(Ty::I, passes) = self.read_loc(st, t as usize, 2) else {
                    return self.step(st, Some(to));
                };
                let Some(cond) = self.compare(op, (ta, va), (tb, vb)) else {
                    return self.step(st, Some(to));
                };
                self.take(st, a);
                self.take(st, b);
                let again = self.b.create_block();
                let on = self.b.create_block();
                self.b.ins().brif(cond, again, &[], on, &[]);
                self.b.switch_to_block(again);
                let limit = crate::limits::MAX_LOOP_ITERATIONS as i64;
                let full = self
                    .b
                    .ins()
                    .icmp_imm(IntCC::SignedGreaterThanOrEqual, passes, limit);
                self.guard(full);
                let more = self.b.ins().iadd_imm(passes, 1);
                let mut looped = st.clone();
                self.write(&mut looped, t as usize, Ty::I, more);
                let there = self.edge(to, looped);
                self.b.ins().jump(there, &[]);
                self.b.switch_to_block(on);
                true
            }
            Op::Jmp { to } => {
                let there = self.edge(to, st.clone());
                self.b.ins().jump(there, &[]);
                false
            }
            Op::JmpIf { a, to } | Op::JmpIfNot { a, to } => match self.read(st, a, 0) {
                Read::Val(Ty::B, v) => {
                    self.take(st, a);
                    self.branch(st, v, matches!(op, Op::JmpIf { .. }), to);
                    true
                }
                _ => self.step(st, Some(to)),
            },
            Op::AddTo { dst, src } => self.update(st, Some(dst as usize), BinOp::Add, src, true),
            Op::ArithTo { op, dst, src } => self.update(st, Some(dst as usize), op, src, true),
            Op::AddToK { dst, src, .. } => {
                self.update(st, Some(dst as usize), BinOp::Add, src, false)
            }
            Op::AddG { id, src } => self.update(st, self.gloc(id), BinOp::Add, src, true),
            Op::ArithG { op, id, src } => self.update(st, self.gloc(id), op, src, true),
            Op::AddGK { id, src, .. } => self.update(st, self.gloc(id), BinOp::Add, src, false),
            Op::Clear { lo, hi } => {
                let (lo, hi) = (lo as usize, hi as usize);
                if (lo..hi).any(|loc| st.ty[loc] == Ty::Unk) {
                    let f = self.b.ins().iconst(types::I64, ahs_clear as *const () as usize as i64);
                    let from = self.b.ins().iconst(types::I64, lo as i64);
                    let to = self.b.ins().iconst(types::I64, hi as i64);
                    self.b
                        .ins()
                        .call_indirect(self.clear_sig, f, &[self.slots, from, to]);
                    for loc in lo..hi {
                        if st.ty[loc].typed() {
                            st.hint[loc] = st.ty[loc];
                        }
                        st.ty[loc] = Ty::U;
                        st.phys[loc] = Phys::UnitMem;
                    }
                } else {
                    for loc in lo..hi {
                        self.set_unit(st, loc);
                    }
                }
                true
            }
            Op::RangeChk { t } => match self.read_loc(st, t as usize, 0) {
                Read::Val(Ty::I, _) => true,
                _ => self.step(st, None),
            },
            Op::ForLoop { base, var, exit } => {
                let b = base as usize;
                let (Read::Val(Ty::I, curr), Read::Val(Ty::I, end)) =
                    (self.read_loc(st, b, 0), self.read_loc(st, b + 1, 1))
                else {
                    return self.step(st, Some(exit));
                };
                let done = self
                    .b
                    .ins()
                    .icmp(IntCC::SignedGreaterThanOrEqual, curr, end);
                self.branch(st, done, true, exit);
                self.prep_write(st, b + 2, false);
                self.prep_write(st, var as usize, false);
                let one = self.b.ins().iconst(types::I64, 1);
                self.write(st, b + 2, Ty::I, one);
                self.write(st, var as usize, Ty::I, curr);
                true
            }
            Op::ForNext { base, var, body } => {
                let b = base as usize;
                let (Read::Val(Ty::I, curr), Read::Val(Ty::I, end), Read::Val(Ty::I, passes)) = (
                    self.read_loc(st, b, 0),
                    self.read_loc(st, b + 1, 1),
                    self.read_loc(st, b + 2, 2),
                ) else {
                    return self.step(st, Some(body));
                };
                let next = self.b.ins().iadd_imm(curr, 1);
                let more = self.b.ins().icmp(IntCC::SignedLessThan, next, end);
                let again = self.b.create_block();
                let on = self.b.create_block();
                self.b.ins().brif(more, again, &[], on, &[]);
                self.b.switch_to_block(again);
                let limit = crate::limits::MAX_LOOP_ITERATIONS as i64;
                let full = self
                    .b
                    .ins()
                    .icmp_imm(IntCC::SignedGreaterThanOrEqual, passes, limit);
                self.guard(full);
                let mut looped = st.clone();
                self.prep_write(&mut looped, var as usize, false);
                let count = self.b.ins().iadd_imm(passes, 1);
                self.write(&mut looped, b, Ty::I, next);
                self.write(&mut looped, b + 2, Ty::I, count);
                self.write(&mut looped, var as usize, Ty::I, next);
                let there = self.edge(body, looped);
                self.b.ins().jump(there, &[]);
                self.b.switch_to_block(on);
                true
            }
            Op::LoopPass { t } => {
                let Read::Val(Ty::I, passes) = self.read_loc(st, t as usize, 0) else {
                    return self.step(st, None);
                };
                let limit = crate::limits::MAX_LOOP_ITERATIONS as i64;
                let full = self
                    .b
                    .ins()
                    .icmp_imm(IntCC::SignedGreaterThanOrEqual, passes, limit);
                self.guard(full);
                let more = self.b.ins().iadd_imm(passes, 1);
                self.write(st, t as usize, Ty::I, more);
                true
            }
            Op::Ret { .. } | Op::RetVal { .. } | Op::Out { .. } => self.leave(st),
            _ => {
                let (alt, falls) = flow_of(&op);
                debug_assert!(falls);
                self.step(st, alt)
            }
        }
    }

    fn bin(&mut self, st: &mut St, op: BinOp, dst: usize, a: Src, b: Src) -> bool {
        let (Read::Val(ta, va), Read::Val(tb, vb)) = (self.read(st, a, 0), self.read(st, b, 1))
        else {
            return self.step(st, None);
        };
        if !Self::arith_ok(op, ta, tb) {
            return self.step(st, None);
        }
        // The operands are read before the place of the answer is looked at: it may be one
        // of them.
        self.prep_write(st, dst, false);
        let (ty, v) = self.arith(op, (ta, va), (tb, vb), self.konst(b));
        self.take(st, a);
        self.take(st, b);
        self.write(st, dst, ty, v);
        true
    }

    fn jump_cmp(&mut self, st: &mut St, op: BinOp, a: Src, b: Src, sense: bool, to: u32) -> bool {
        let (Read::Val(ta, va), Read::Val(tb, vb)) = (self.read(st, a, 0), self.read(st, b, 1))
        else {
            return self.step(st, Some(to));
        };
        if !Self::is_cmp(op) || !Self::arith_ok(op, ta, tb) {
            return self.step(st, Some(to));
        }
        let Some(cond) = self.compare(op, (ta, va), (tb, vb)) else {
            return self.step(st, Some(to));
        };
        self.take(st, a);
        self.take(st, b);
        self.branch(st, cond, sense, to);
        true
    }

    /// The state the block at `pc` starts with: what all ways into it agree on.
    fn in_state(&self, pc: u32) -> Option<St> {
        let mut ins: Option<St> = None;
        let mut add = |st: &St| {
            ins = Some(match ins.take() {
                Some(old) => old.meet(st),
                None => st.clone(),
            });
        };
        for later in self.later.iter() {
            if let Later::Edge { st, target, .. } = later {
                if *target == pc {
                    add(st);
                }
            }
        }
        if let Some(back) = self.back_prev.get(&pc) {
            for st in back {
                add(st);
            }
        }
        for (at, kinds) in self.meta.roots.iter() {
            if *at == pc && kinds.len() == self.nloc {
                add(&St::from_kinds(kinds));
            }
        }
        match ins {
            Some(st) if self.careful && self.back_prev.contains_key(&pc) => {
                Some(st.meet(&St::unknown(self.nloc)))
            }
            ins => ins,
        }
    }

    /// The code that brings the state `from` to what the block at `target` starts with.
    fn transition(&mut self, from: &St, to: &St) {
        for loc in 0..self.nloc {
            if to.ty[loc] == Ty::Unk {
                self.flush_loc(from, loc);
            } else if to.ty[loc] != from.ty[loc]
                || (to.phys[loc] != from.phys[loc]
                    && to.phys[loc] != Phys::Junk
                    && !(to.ty[loc] == Ty::U && from.phys[loc] != Phys::Junk))
                || to.hint[loc] != from.hint[loc].hint_meet(to.hint[loc])
            {
                // The block was built for more than this way brings: build again.
                self.ok = false;
            }
        }
    }

    /// The code that enters the block at `pc` from the instruction list: the frame must
    /// hold what the block starts with.
    fn stub(&mut self, pc: u32, st: &St) {
        let blk = self.b.create_block();
        self.b.switch_to_block(blk);
        for loc in 0..self.nloc {
            match st.ty[loc] {
                Ty::Unk => {}
                Ty::U => {
                    let tag = self.tag_of(loc);
                    let wrong = self.b.ins().icmp_imm(IntCC::NotEqual, tag, TAG_UNIT as i64);
                    let cont = self.b.create_block();
                    self.b.ins().brif(wrong, self.refuse, &[], cont, &[]);
                    self.b.switch_to_block(cont);
                }
                ty => {
                    let tag = self.tag_of(loc);
                    let wrong = self.b.ins().icmp_imm(IntCC::NotEqual, tag, ty.tag() as i64);
                    let cont = self.b.create_block();
                    self.b.ins().brif(wrong, self.refuse, &[], cont, &[]);
                    self.b.switch_to_block(cont);
                    self.load_payload(loc, ty);
                    if st.phys[loc] == Phys::UnitMem {
                        self.store_tag(loc, TAG_UNIT);
                    }
                }
            }
        }
        let to = self.blocks[&pc];
        self.b.ins().jump(to, &[]);
        self.entries.push((pc, blk));
    }

    /// Walks the list once and builds the function; `false` when a loop left other kinds
    /// than its start assumed and the list has to be built again.
    fn build(&mut self) -> bool {
        let n = self.vc.ops.len();
        let mut cur: Option<St> = None;
        let mut started: Vec<(u32, St)> = Vec::new();
        for pc in 0..n as u32 {
            self.pc = pc;
            if self.leaders[pc as usize] {
                if let Some(st) = cur.take() {
                    // The way that just runs on into the block.
                    self.pc = pc.saturating_sub(1);
                    let blk = self.b.create_block();
                    self.later.push(Later::Edge {
                        blk,
                        st,
                        target: pc,
                    });
                    self.b.ins().jump(blk, &[]);
                    self.pc = pc;
                }
                match self.in_state(pc) {
                    Some(st) => {
                        let blk = self.blocks[&pc];
                        self.b.switch_to_block(blk);
                        self.ins.insert(pc, st.clone());
                        started.push((pc, st.clone()));
                        cur = Some(st);
                    }
                    None => continue,
                }
            }
            let Some(mut st) = cur.take() else {
                continue;
            };
            if self.op(&mut st) {
                cur = Some(st);
            }
        }
        if let Some(mut st) = cur.take() {
            self.pc = n as u32 - 1;
            self.leave(&mut st);
        }
        // The blocks that waited for the whole picture.
        for later in std::mem::take(&mut self.later) {
            match later {
                Later::Edge { blk, st, target } => {
                    self.b.switch_to_block(blk);
                    match (self.ins.get(&target).cloned(), self.blocks.get(&target)) {
                        (Some(to), Some(next)) => {
                            let next = *next;
                            self.transition(&st, &to);
                            self.b.ins().jump(next, &[]);
                        }
                        _ => {
                            // A block this build has not reached yet.
                            self.ok = false;
                            let zero = self.b.ins().iconst(types::I64, 0);
                            self.b.ins().return_(&[zero]);
                        }
                    }
                }
                Later::Exit { blk, mut st, pc } => {
                    self.b.switch_to_block(blk);
                    self.flush(&mut st);
                    let at = self.b.ins().iconst(types::I64, pc as i64);
                    self.b.ins().return_(&[at]);
                }
                Later::Miss {
                    blk,
                    site,
                    tag,
                    exit,
                } => {
                    self.b.switch_to_block(blk);
                    let site = self.b.ins().iconst(types::I64, site as i64 + 1);
                    self.b
                        .ins()
                        .store(MemFlags::trusted(), site, self.ctx, CTX_MISS_SITE);
                    let tag = self.b.ins().uextend(types::I64, tag);
                    self.b
                        .ins()
                        .store(MemFlags::trusted(), tag, self.ctx, CTX_MISS_TAG);
                    self.b.ins().jump(exit, &[]);
                }
            }
        }
        // The ways in from the instruction list.
        for (pc, st) in started {
            if self.candidates[pc as usize] {
                self.stub(pc, &st);
            }
        }
        self.b.switch_to_block(self.refuse);
        let refused = self
            .b
            .ins()
            .iconst(types::I64, (K_REFUSED << KIND_SHIFT) as i64);
        self.b.ins().return_(&[refused]);
        self.b.switch_to_block(self.dispatch);
        // Too few script-level names for the places the code reads: not this program's
        // state.
        let have = self
            .b
            .ins()
            .load(types::I64, MemFlags::trusted(), self.ctx, CTX_SCRIPT_LEN);
        let need = self.script_len() as i64;
        let short = self
            .b
            .ins()
            .icmp_imm(IntCC::UnsignedLessThan, have, need);
        let table = self.b.create_block();
        self.b.ins().brif(short, self.refuse, &[], table, &[]);
        self.b.switch_to_block(table);
        let entry_pc = self.entry_pc;
        let mut switch = Switch::new();
        for (pc, blk) in self.entries.iter() {
            switch.set_entry(*pc as u128, *blk);
        }
        switch.emit(&mut self.b, entry_pc, self.refuse);
        self.ok
    }
}
