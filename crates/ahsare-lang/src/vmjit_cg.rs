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
use crate::list::Items;
use crate::resolve::{Compiled, UnitInfo, VarRef};
use crate::value::{List, ListView, Record, Shape, Value};
use crate::vm::{Op, Src, VmCode, CONST, GLOBAL, LOCAL, TEMP};
use crate::vmjit::{
    ahs_call_exit, ahs_clear, ahs_lend_exit, ahs_ocall, ahs_pick, ahs_ready, ahs_ret_whole,
    ahs_step, ahs_unready, fast_fn,
    Ctx, Metas, CTX_INTERP,
    CTX_MISS_SITE, CTX_MISS_TAG, CTX_MISS_VC, CTX_RET_TAG, CTX_RET_VAL, CTX_SCRIPT, CTX_SCRIPT_LEN,
    CTX_SLOTS_END, ENTRY_CALLED, ENTRY_LENT, INTERP_SECRETS, KIND_SHIFT, K_REFUSED, K_RET,
};
use cranelift_codegen::ir::condcodes::{FloatCC, IntCC};
use cranelift_codegen::ir::{
    types, AbiParam, Block, BlockArg, InstBuilder, MemFlagsData, SigRef, Signature, Value as CValue,
};
use cranelift_codegen::packed_option::ReservedValue as _;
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
const TAG_LIST: u8 = 6;
const TAG_MODEL: u8 = 8;
/// No tag: nothing is known.
const TAG_NONE: u8 = 255;
/// How a list keeps its items: the first byte of `Items`.
const KEEP_VALUES: u8 = 0;
const KEEP_INT: u8 = 1;
const KEEP_FLOAT: u8 = 2;
const KEEP_BOOL: u8 = 3;
/// Where the items of a shared list or record start in the block that holds them, after
/// the two counts of its holders.
const ARC_DATA: i32 = 16;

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
    /// In the shared block of a list: where the kind of its items (`Items`), the address
    /// of the items and their number stand.
    list_kind: i32,
    vec_ptr: i32,
    vec_len: i32,
    vec_cap: i32,
    /// In a record's `Value`: where the addresses of its shape and of its values stand.
    rec_shape: i32,
    rec_vals: i32,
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
        // A list: the `Value` holds the address of the shared block (two counts, then the
        // kind of the items in one byte, then, at the next word, the `Vec`), and the `Vec`
        // its three words in an order to find out. The same for every kind of items.
        let probe = |items: Items, first_item: usize, kind: u8| -> Option<[usize; 3]> {
            let list = List::from_items(items);
            let second = list.clone();
            let at = list.block() as usize;
            let value = Some(Value::List(list));
            // SAFETY: the kind byte and the three initialised words of the `Vec`, read
            // where the shared block keeps the items.
            let (found, words): (u8, [usize; 3]) = unsafe {
                (
                    *(at as *const u8),
                    std::ptr::read((at + 8) as *const [usize; 3]),
                )
            };
            let find = |want: usize| words.iter().position(|w| *w == want);
            // SAFETY: the two counts in front of the items.
            let counts: [usize; 2] =
                unsafe { std::ptr::read((at - ARC_DATA as usize) as *const [usize; 2]) };
            let ok = byte(&value, 0) == TAG_LIST
                && word(&value) as usize == at - ARC_DATA as usize
                && counts == [2, 1]
                && found == kind;
            drop(second);
            match (ok, find(first_item), find(5), find(13)) {
                (true, Some(ptr_at), Some(len_at), Some(cap_at)) => Some([ptr_at, len_at, cap_at]),
                _ => None,
            }
        };
        let mut values: Vec<Value> = Vec::with_capacity(13);
        values.extend([
            Value::Int(1),
            Value::Int(2),
            Value::Int(3),
            Value::Unit,
            Value::Unit,
        ]);
        let mut ints: Vec<i64> = Vec::with_capacity(13);
        ints.extend([1, 2, 3, 4, 5]);
        let mut floats: Vec<f64> = Vec::with_capacity(13);
        floats.extend([1.0, 2.0, 3.0, 4.0, 5.0]);
        let mut bools: Vec<bool> = Vec::with_capacity(13);
        bools.extend([true, false, true, false, true]);
        let (a, b, c, d) = (
            values.as_ptr() as usize,
            ints.as_ptr() as usize,
            floats.as_ptr() as usize,
            bools.as_ptr() as usize,
        );
        let found = probe(Items::Any(values), a, KEEP_VALUES);
        let list_ok = found.is_some()
            && probe(Items::Int(ints), b, KEEP_INT) == found
            && probe(Items::Float(floats), c, KEEP_FLOAT) == found
            && probe(Items::Bool(bools), d, KEEP_BOOL) == found;
        let (ptr_at, len_at, cap_at) = match found {
            Some([ptr_at, len_at, cap_at]) => (Some(ptr_at), Some(len_at), Some(cap_at)),
            None => (None, None, None),
        };
        // A record: the address of its shape and of its shared values, and the number of
        // values, in an order to find out.
        let mut fields = std::collections::BTreeMap::new();
        fields.insert("a".to_string(), Value::Int(7));
        fields.insert("b".to_string(), Value::Int(8));
        let mut record = Record::new("P", fields);
        let shape_at = record.shape() as *const Shape as usize;
        let vals_at = record.values_mut().as_ptr() as usize - ARC_DATA as usize;
        let model = Some(Value::Model(record));
        // SAFETY: the three initialised words of the record.
        let words: [usize; 3] = unsafe {
            std::ptr::read_unaligned(
                (&model as *const Option<Value> as *const u8).add(PAYLOAD as usize)
                    as *const [usize; 3],
            )
        };
        let find = |want: usize| words.iter().position(|w| *w == want);
        let (shape_w, vals_w) = (find(shape_at), find(vals_at));
        // SAFETY: the counts and the first value of the shared values.
        let head: [usize; 2] = unsafe { std::ptr::read(vals_at as *const [usize; 2]) };
        let first: u8 = unsafe { *((vals_at + ARC_DATA as usize) as *const u8) };
        let model_ok = byte(&model, 0) == TAG_MODEL
            && shape_w.is_some()
            && vals_w.is_some()
            && shape_w != vals_w
            && head == [1, 1]
            && first == TAG_INT;
        let at = |w: Option<usize>, base: i32| base + 8 * w.unwrap_or(0) as i32;
        Layout {
            ok: ok && list_ok && model_ok,
            none_tag,
            list_kind: ARC_DATA,
            vec_ptr: at(ptr_at, ARC_DATA + 8),
            vec_len: at(len_at, ARC_DATA + 8),
            vec_cap: at(cap_at, ARC_DATA + 8),
            rec_shape: at(shape_w, PAYLOAD),
            rec_vals: at(vals_w, PAYLOAD),
        }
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
        Ty::of_tag(tag_of_value(value))
    }

    fn code(self) -> u8 {
        match self {
            Ty::Unk => TAG_NONE,
            ty => ty.tag(),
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

fn tag_of_value(value: &Value) -> u8 {
    match value {
        Value::Int(_) => TAG_INT,
        Value::Float(_) => TAG_FLOAT,
        Value::Bool(_) => TAG_BOOL,
        Value::Unit => TAG_UNIT,
        Value::Str(_) => 4,
        Value::Qty { .. } => 5,
        Value::List(_) => TAG_LIST,
        Value::Map(_) => 7,
        Value::Model(_) => TAG_MODEL,
        Value::Secret(_) => 9,
        Value::Big(_) => 10,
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
#[derive(Clone, Debug)]
struct St {
    ty: Vec<Ty>,
    phys: Vec<Phys>,
    /// For `Unk` and `U`: the kind to guess when a number is needed.
    hint: Vec<Ty>,
    /// For `I`, `F` and `B`: the value, in the function being built. (A Bool is 0 or 1 in
    /// 64 bits.) At the start of a block these are the block's parameters.
    val: Vec<CValue>,
}

impl St {
    fn unknown(n: usize) -> St {
        St {
            ty: vec![Ty::Unk; n],
            phys: vec![Phys::Sync; n],
            hint: vec![Ty::Unk; n],
            val: vec![CValue::reserved_value(); n],
        }
    }

    fn from_kinds(kinds: &[Ty]) -> St {
        St {
            ty: kinds.to_vec(),
            phys: kinds
                .iter()
                .map(|k| {
                    if *k == Ty::U {
                        Phys::UnitMem
                    } else {
                        Phys::Sync
                    }
                })
                .collect(),
            hint: kinds
                .iter()
                .map(|k| if k.typed() { *k } else { Ty::Unk })
                .collect(),
            val: vec![CValue::reserved_value(); kinds.len()],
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
    /// The tag of what the list returns when every `return` gives the same kind of number,
    /// Bool or nothing; [`TAG_NONE`] else.
    pub(crate) ret: u8,
}

/// What is remembered about a list between its compilations.
#[derive(Default)]
pub(crate) struct Meta {
    pub(crate) compiles: u32,
    /// How often the list was compiled to start at each place: each loop of a script has
    /// tries of its own (docs/DESIGN_V204.md).
    pub(crate) tries_at: Vec<(u32, u32)>,
    /// Where compilations that made nothing were asked to start: the list is not compiled
    /// again for those, but may be for another place (a loop the run had not reached then).
    pub(crate) nothing_at: Vec<u32>,
    /// The script-level names the list reads or writes itself, in a fixed order: they are
    /// the places after the frame's.
    globals: Option<Vec<u32>>,
    /// Where the list was asked to start, with the kinds its places held then.
    roots: Vec<(u32, Vec<Ty>)>,
    /// Guesses that did not hold, by site: the kind met instead, `Unk` for no more guessing.
    guesses: HashMap<u32, Ty>,
    /// Per place, from the frames the list was compiled in: the tag of what it held (when
    /// it held anything), of the first item when that was a list, and of that item's first
    /// item.
    tags: Vec<u8>,
    elem: Vec<u8>,
    elem2: Vec<u8>,
    /// Per place that held a list: how it kept its items, and how its first item did when
    /// that was a list (`KEEP_*`).
    keep: Vec<u8>,
    keep2: Vec<u8>,
    /// Per place that held a record: its shape and the tags of its field values.
    shapes: HashMap<usize, (&'static Shape, Vec<u8>)>,
    /// Per place that held a record, per field of it that held a record: that record's
    /// shape and the tags of its field values (`self.p.x`, docs/DESIGN_V200.md).
    shapes2: HashMap<(usize, usize), (&'static Shape, Vec<u8>)>,
    /// The address of the [`UnitInfo`] the list ran with when it was last compiled.
    info: usize,
}

impl Meta {
    pub(crate) fn missed(&mut self, site: u32, tag: u8) {
        let met = Ty::of_tag(tag);
        let next = match self.guesses.get(&site) {
            // A second kind at the same site: no fast path there.
            Some(_) => Ty::Unk,
            None if met.typed() => met,
            // Nothing a register holds; for a guess about how a list keeps its items
            // (`Cg::guard_keep`) this says "whole values".
            None if met == Ty::U => Ty::U,
            None => Ty::Unk,
        };
        self.guesses.insert(site, next);
    }

    /// Whether the list has had its tries for a start at `pc`: `per_start` there, or
    /// `in_all` over all its starts.
    pub(crate) fn spent(&self, pc: u32, per_start: u32, in_all: u32) -> bool {
        self.compiles >= in_all
            || self
                .tries_at
                .iter()
                .any(|&(at, n)| at == pc && n >= per_start)
    }

    /// One more try for a start at `pc`.
    pub(crate) fn tried(&mut self, pc: u32) {
        self.compiles += 1;
        match self.tries_at.iter_mut().find(|(at, _)| *at == pc) {
            Some((_, n)) => *n += 1,
            None => self.tries_at.push((pc, 1)),
        }
    }

    /// Notes that the list should start at `pc`, with the frame and the names as they are.
    pub(crate) fn root(
        &mut self,
        vc: &VmCode,
        slots: &[Value],
        script: &[Option<Value>],
        info: &UnitInfo,
        pc: u32,
    ) {
        self.info = info as *const UnitInfo as usize;
        let globals = self.globals.get_or_insert_with(|| globals_of(vc));
        let nloc = vc.frame + globals.len();
        let held = |loc: usize| -> Option<&Value> {
            if loc < vc.frame {
                slots.get(loc)
            } else {
                match script.get(globals[loc - vc.frame] as usize) {
                    Some(Some(val)) => Some(val),
                    _ => None,
                }
            }
        };
        let kinds: Vec<Ty> = (0..nloc)
            .map(|loc| held(loc).map_or(Ty::Unk, Ty::of))
            .collect();
        self.tags.resize(nloc, TAG_NONE);
        self.elem.resize(nloc, TAG_NONE);
        self.elem2.resize(nloc, TAG_NONE);
        self.keep.resize(nloc, TAG_NONE);
        self.keep2.resize(nloc, TAG_NONE);
        // How a list keeps its items, and the tag of its items as far as one look tells.
        let seen = |list: &List| -> (u8, u8) {
            match list.view() {
                ListView::Any(items) => (KEEP_VALUES, items.first().map_or(TAG_NONE, tag_of_value)),
                ListView::Int(_) => (KEEP_INT, TAG_INT),
                ListView::Float(_) => (KEEP_FLOAT, TAG_FLOAT),
                ListView::Bool(_) => (KEEP_BOOL, TAG_BOOL),
            }
        };
        for loc in 0..nloc {
            let Some(val) = held(loc) else { continue };
            if matches!(val, Value::Unit) {
                continue;
            }
            self.tags[loc] = tag_of_value(val);
            match val {
                Value::List(items) => {
                    let (keep, first) = seen(items);
                    self.keep[loc] = keep;
                    if first != TAG_NONE {
                        self.elem[loc] = first;
                    }
                    if let ListView::Any([Value::List(inner), ..]) = items.view() {
                        let (keep, first) = seen(inner);
                        self.keep2[loc] = keep;
                        if first != TAG_NONE {
                            self.elem2[loc] = first;
                        }
                    }
                }
                Value::Model(record) => {
                    let shape = record.shape();
                    let tags = shape
                        .fields
                        .iter()
                        .map(|f| record.get(f).map_or(TAG_NONE, tag_of_value))
                        .collect();
                    self.shapes.insert(loc, (shape, tags));
                    for (at, f) in shape.fields.iter().enumerate() {
                        if let Some(Value::Model(inner)) = record.get(f) {
                            let shape = inner.shape();
                            let tags = shape
                                .fields
                                .iter()
                                .map(|f| inner.get(f).map_or(TAG_NONE, tag_of_value))
                                .collect();
                            self.shapes2.insert((loc, at), (shape, tags));
                        }
                    }
                }
                _ => {}
            }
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

/// The place of the lent parameter of `fc`, when the function has one and never gives it
/// a new value: then the item a lending call moved in is in that place when the body ends.
fn lent_place_of(fc: &crate::resolve::FnCode) -> Option<usize> {
    match fc.lent.as_deref()? {
        [param] if param.det.is_none() => Some(param.index as usize),
        _ => None,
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
        if let Op::Index2 { x, .. }
        | Op::IndexSet2 { x, .. }
        | Op::FieldSetAt { x, .. }
        | Op::FieldAt { x, .. }
        | Op::PushAt { p: x, .. }
        | Op::PushField { p: x, .. }
        | Op::IndexSetField { p: x, .. }
        | Op::MutMField { p: x, .. } = op
        {
            for src in vc.pairs[*x as usize] {
                if src.kind() == GLOBAL {
                    add(src.at() as u32);
                }
            }
        }
        if let Op::CallMove { x, .. } = op {
            if let VarRef::Global(id) = vc.lends[*x as usize].root {
                add(id);
            }
        }
        if let Op::Meth { x, .. } = op {
            for src in vc.meths[*x as usize].args.iter() {
                if src.kind() == GLOBAL {
                    add(src.at() as u32);
                }
            }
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
        Op::ModK { a, .. } | Op::DivK { a, .. } => ([Some(a), None, None], None),
        Op::ModFix { a, b, .. } => ([Some(a), Some(b), None], None),
        Op::AddTo { src, .. } | Op::ArithTo { src, .. } | Op::AddToK { src, .. } => {
            ([Some(src), None, None], None)
        }
        Op::AddG { id, src } | Op::ArithG { id, src, .. } | Op::AddGK { id, src, .. } => {
            ([Some(src), None, None], Some(id))
        }
        Op::Index { a, i, .. } => ([Some(a), Some(i), None], None),
        Op::IndexSet { root, val, idx, .. } => ([Some(root), Some(val), Some(idx)], None),
        Op::Push { root, val, .. } => ([Some(root), Some(val), None], None),
        Op::IndexSet2 { val, .. } | Op::FieldSetAt { val, .. } => ([Some(val), None, None], None),
        Op::RowChk { a, i, .. } => ([Some(a), Some(i), None], None),
        Op::Len { a, .. } | Op::Neg { a, .. } | Op::Not { a, .. } | Op::Truth { a, .. } => {
            ([Some(a), None, None], None)
        }
        Op::ChkG { id } => ([None, None, None], Some(id)),
        Op::Ret { src, .. } | Op::RetVal { src, .. } => ([Some(src), None, None], None),
        Op::Meth { a, .. } => ([Some(a), None, None], None),
        Op::MutM { root, .. } => ([Some(root), None, None], None),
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
        | Op::RowChk { to, .. }
        | Op::MapBump { to, .. }
        | Op::SdPush { to, .. }
        | Op::JmpHasG { to, .. } => (Some(to), true),
        Op::ForLoop { exit, .. } | Op::ForInNext { exit, .. } | Op::CompNext { exit, .. } => {
            (Some(exit), true)
        }
        Op::ForNext { body, .. } | Op::ForInMore { body, .. } | Op::CompMore { body, .. } => {
            (Some(body), true)
        }
        Op::Ret { .. } | Op::RetVal { .. } | Op::Out { .. } => (None, false),
        _ => (None, true),
    }
}

/// What an instruction gains as machine code, and what a hand-over to `vm.rs` costs, in
/// rough units of time.
const GAIN: i64 = 10;
const GAIN_CALL: i64 = 40;
const HAND_OVER: i64 = 70;
/// A hand-over of instructions whose places are known (`kill_after`): what is known of
/// the other places survives it.
const HAND_OVER_KNOWN: i64 = 45;
/// How often a loop is taken to run for one run of what is around it.
const PASSES: i64 = 8;

/// Decides which loops of a list that was just built should stay with `vm.rs`: those whose
/// instructions gain less as machine code than the hand-overs inside them cost. `stepped`
/// holds the runs handed over, `reached` the blocks the build reached and `banned` what
/// was decided before. `None` when nothing new is to be left out.
fn bans(
    vc: &VmCode,
    stepped: &[(u32, u32)],
    reached: &HashMap<u32, St>,
    banned: &[bool],
) -> Option<Vec<bool>> {
    let n = vc.ops.len();
    // Per instruction: what it gains or costs where it stands.
    let mut worth = vec![0i64; n];
    let mut live = false;
    for pc in 0..n {
        if reached.contains_key(&(pc as u32)) {
            live = true;
        }
        if live && !banned[pc] {
            worth[pc] = match vc.ops[pc] {
                Op::Call { .. } | Op::CallMove { .. } | Op::CallVal { .. } => GAIN_CALL,
                Op::Clear { .. } | Op::RangeChk { .. } | Op::ChkG { .. } | Op::Jmp { .. } => 2,
                // Building a text costs the same work in machine code (`fast`).
                Op::StrNew { .. } | Op::StrAdd { .. } | Op::Meth { .. } => 0,
                // So does a comprehension's own step (`fast`).
                Op::CompNext { .. }
                | Op::CompMore { .. }
                | Op::CompSplit { .. }
                | Op::CompPush { .. }
                | Op::CompPut { .. }
                | Op::CompKey { .. } => 0,
                Op::Ret { .. } | Op::RetVal { .. } | Op::Out { .. } => 0,
                _ => GAIN,
            };
        }
        if !flow_of(&vc.ops[pc]).1 {
            live = false;
        }
    }
    for (from, to) in stepped {
        for w in &mut worth[*from as usize..*to as usize] {
            *w = 0;
        }
        let known = vc.ops[*from as usize..*to as usize].iter().all(|op| {
            !matches!(
                op,
                Op::Tree { .. }
                    | Op::TreeSt { .. }
                    | Op::Ret { .. }
                    | Op::RetVal { .. }
                    | Op::Out { .. }
            )
        });
        // A `raise` costs far more than handing it over, and a pass that raises leaves for
        // its handler: the hand-over is no reason to leave the loop to the interpreter.
        let raise = to - from == 1
            && matches!(vc.ops[*from as usize], Op::TreeSt { x } if vc.st_raises(x));
        worth[*from as usize] = if raise {
            0
        } else if known {
            -HAND_OVER_KNOWN
        } else {
            -HAND_OVER
        };
    }
    // The loops, inner ones first.
    let mut loops: Vec<(usize, usize)> = Vec::new();
    for (pc, op) in vc.ops.iter().enumerate() {
        if let (Some(to), _) = flow_of(op) {
            if to as usize <= pc {
                loops.push((to as usize, pc));
            }
        }
    }
    loops.sort_by_key(|(from, to)| to - from);
    loops.dedup();
    let mut out = banned.to_vec();
    let mut changed = false;
    // Per instruction: its worth with the loops inside counted as often as they run.
    let mut total = worth.clone();
    for (from, to) in loops {
        if out[from] {
            continue;
        }
        // A loop inside that is left out ends the machine code of a pass there.
        let cut = (from..=to).find(|pc| out[*pc]).unwrap_or(to + 1);
        let score: i64 =
            total[from..cut].iter().sum::<i64>() - if cut <= to { HAND_OVER } else { 0 };
        if score < 0 {
            out[from..=to].fill(true);
            changed = true;
        } else {
            for w in &mut total[from..=to] {
                *w *= PASSES;
            }
        }
    }
    // A function whose machine code would mostly hand its work over, as a method whose
    // operators all meet objects, runs quicker as a list from the call on, though a call
    // to it from machine code is then handed over too (docs/DESIGN_V188.md).
    if vc.unit != 0 && !out[0] {
        let whole: i64 = (0..n).filter(|pc| !out[*pc]).map(|pc| total[pc]).sum();
        if whole < -HAND_OVER {
            out.fill(true);
            changed = true;
        }
    }
    changed.then_some(out)
}

/// The JIT module of one program and what belongs to it.
pub(crate) struct Module {
    jit: Option<JITModule>,
    pub(crate) natives: Vec<*mut Native>,
    pub(crate) metas: Metas,
    /// The last compile found the whole function quicker as a list (`bans`): it is not
    /// asked again.
    pub(crate) declined: bool,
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
                if cfg!(debug_assertions) {
                    "true"
                } else {
                    "false"
                },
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
            declined: false,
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
    code: &Compiled,
    vc: &VmCode,
    meta: &Meta,
) -> Option<Box<Native>> {
    let jit = module.jit.as_mut()?;
    let frontend = jit.target_config();
    let ptr = frontend.pointer_type();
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
    let sigs = [sig.clone(), step_sig, clear_sig];

    let mut back_prev: HashMap<u32, Vec<St>> = HashMap::new();
    let mut ret_prev = Ty::Unk;
    let mut banned = vec![false; vc.ops.len() + 1];
    let mut done: Option<(Vec<u32>, u64, Ty)> = None;
    for round in 0..16 {
        module.cctx.clear();
        module.cctx.func.signature = sig.clone();
        let b = FunctionBuilder::new(&mut module.cctx.func, &mut module.fctx);
        let mut cg = Cg::new(
            b,
            code,
            vc,
            meta,
            &back_prev,
            round >= 12,
            ret_prev,
            &banned,
            &sigs,
        );
        let mut ok = cg.build();
        let more = if ok {
            bans(vc, &cg.stepped, &cg.ins, &banned)
        } else {
            None
        };
        let entries = cg
            .entries
            .iter()
            .filter(|(key, _)| *key < ENTRY_CALLED)
            .map(|(key, _)| *key as u32)
            .collect::<Vec<_>>();
        let script_len = cg.script_len();
        let ret_now = cg.ret_now.unwrap_or(Ty::Unk);
        if ok && std::env::var_os("AHSARE_JIT_TRACE").is_some() {
            eprintln!(
                "ahsare jit: unit {} round {round}, left to the list: {:?}",
                vc.unit, cg.stepped
            );
        }
        let back_now = std::mem::take(&mut cg.back_now);
        cg.b.seal_all_blocks();
        cg.b.finalize(frontend);
        if let Some(more) = more {
            // Stretches that cost more as machine code than they gain: build without.
            banned = more;
            back_prev = HashMap::new();
            ok = false;
        } else {
            back_prev = back_now;
        }
        if ok && (ret_now == ret_prev || round >= 12) {
            done = Some((entries, script_len, ret_now));
            break;
        }
        ret_prev = ret_now;
    }
    module.declined = vc.unit != 0 && banned[0];
    let (entries, script_len, ret) = done?;
    if entries.is_empty() {
        return None;
    }
    let id = jit.declare_anonymous_function(&sig).ok()?;
    if let Err(err) = crate::stack::define_in_room(jit, id, &mut module.cctx) {
        if std::env::var_os("AHSARE_JIT_TRACE").is_some() {
            eprintln!("ahsare jit: {err}");
        }
        jit.clear_context(&mut module.cctx);
        return None;
    }
    let len = module
        .cctx
        .compiled_code()
        .map_or(0, |c| c.code_buffer().len());
    jit.clear_context(&mut module.cctx);
    jit.finalize_definitions().ok()?;
    let code = jit.get_finalized_function(id);
    crate::jit::code_written(code, len);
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
        ret: ret.code(),
    }))
}

/// The multiplier and the shift that divide by `d` (not 0, 1, -1 or a power of two): the
/// high half of `n * m`, corrected by `n` when `m` and `d` differ in sign, shifted right by
/// `s`, plus its own sign bit, is `n / d` rounded toward zero (Warren, "Hacker's Delight",
/// signed division by constants).
fn magic(d: i64) -> (i64, u32) {
    const TWO63: u64 = 1 << 63;
    let ad = d.unsigned_abs();
    let t = TWO63 + ((d as u64) >> 63);
    let anc = t - 1 - t % ad;
    let mut p = 63;
    let mut q1 = TWO63 / anc;
    let mut r1 = TWO63 - q1 * anc;
    let mut q2 = TWO63 / ad;
    let mut r2 = TWO63 - q2 * ad;
    loop {
        p += 1;
        q1 = q1.wrapping_mul(2);
        r1 = r1.wrapping_mul(2);
        if r1 >= anc {
            q1 = q1.wrapping_add(1);
            r1 -= anc;
        }
        q2 = q2.wrapping_mul(2);
        r2 = r2.wrapping_mul(2);
        if r2 >= ad {
            q2 = q2.wrapping_add(1);
            r2 -= ad;
        }
        let delta = ad - r2;
        if !(q1 < delta || (q1 == delta && r1 == 0)) {
            break;
        }
    }
    let m = q2.wrapping_add(1) as i64;
    (if d < 0 { m.wrapping_neg() } else { m }, p - 64)
}

/// How a compiled list was entered: by `vm.rs`, by a call from machine code, or by a
/// lending call from machine code (the lent parameter outlives the return).
const MODE_ENTERED: i64 = 0;
const MODE_CALLED: i64 = 1;
const MODE_LENT: i64 = 2;

/// How a list keeps its items, as far as the generated code relies on it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Keep {
    /// Whole values, 40 bytes each; the kind of an item is tested where it is read.
    Values,
    /// Only Ints, Floats (8 bytes each) or Bools (1 byte each).
    Plain(Ty),
}

impl Keep {
    fn code(self) -> u8 {
        match self {
            Keep::Values => KEEP_VALUES,
            Keep::Plain(Ty::I) => KEEP_INT,
            Keep::Plain(Ty::F) => KEEP_FLOAT,
            Keep::Plain(_) => KEEP_BOOL,
        }
    }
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
    code: &'a Compiled,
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
    leaders: Vec<bool>,
    candidates: Vec<bool>,
    blocks: HashMap<u32, Block>,
    ins: HashMap<u32, St>,
    later: Vec<Later>,
    back_prev: &'a HashMap<u32, Vec<St>>,
    back_now: HashMap<u32, Vec<St>>,
    careful: bool,
    /// The ways in: the instruction, or [`ENTRY_CALLED`] for a call from machine code.
    entries: Vec<(u64, Block)>,
    dispatch: Block,
    refuse: Block,
    self_sig: SigRef,
    step_sig: SigRef,
    clear_sig: SigRef,
    /// How the function was entered: [`MODE_ENTERED`], [`MODE_CALLED`] or [`MODE_LENT`].
    mode: Variable,
    /// The runs of instructions left to `vm.rs`: the first and the one after the last.
    stepped: Vec<(u32, u32)>,
    /// The instructions before this one are part of a run already compiled.
    skip: u32,
    /// The instructions machine code leaves at, for good (see [`bans`]).
    banned: &'a [bool],
    /// What the list's `return`s gave in the last build, and give in this one.
    ret_prev: Ty,
    ret_now: Option<Ty>,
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
        code: &'a Compiled,
        vc: &'a VmCode,
        meta: &'a Meta,
        back_prev: &'a HashMap<u32, Vec<St>>,
        careful: bool,
        ret_prev: Ty,
        banned: &'a [bool],
        sigs: &[Signature; 3],
    ) -> Cg<'a> {
        let globals: &[u32] = meta.globals.as_deref().unwrap_or(&[]);
        let nframe = vc.frame;
        let nloc = nframe + globals.len();
        let entry = b.create_block();
        b.append_block_params_for_function_params(entry);
        b.switch_to_block(entry);
        let params = b.block_params(entry).to_vec();
        let var = |b: &mut FunctionBuilder<'a>, ty| b.declare_var(ty);
        let sp = var(&mut b, types::I64);
        let mode = var(&mut b, types::I64);
        let start = b
            .ins()
            .load(types::I64, trusted(), params[0], CTX_SCRIPT);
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
                | Op::CompMore { body: at, .. }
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
        let self_sig = b.import_signature(sigs[0].clone());
        let step_sig = b.import_signature(sigs[1].clone());
        let clear_sig = b.import_signature(sigs[2].clone());
        Cg {
            b,
            code,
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
            self_sig,
            step_sig,
            clear_sig,
            mode,
            stepped: Vec::new(),
            skip: 0,
            banned,
            ret_prev,
            ret_now: None,
            pre: None,
            exit: None,
            pc: 0,
            ok: true,
        }
    }

    fn script_len(&self) -> u64 {
        self.globals
            .iter()
            .map(|id| *id as u64 + 1)
            .max()
            .unwrap_or(0)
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
        self.b.ins().load(types::I8, trusted(), base, off)
    }

    fn store_tag(&mut self, loc: usize, tag: u8) {
        let (base, off) = self.addr(loc);
        let tag = self.b.ins().iconst(types::I8, tag as i64);
        self.b.ins().store(trusted(), tag, base, off);
    }

    /// The number or Bool the frame holds in `loc`.
    fn load_payload(&mut self, loc: usize, ty: Ty) -> CValue {
        let (base, off) = self.addr(loc);
        match ty {
            Ty::F => self
                .b
                .ins()
                .load(types::F64, trusted(), base, off + PAYLOAD),
            Ty::B => self
                .b
                .ins()
                .uload8(types::I64, trusted(), base, off + 1),
            _ => self
                .b
                .ins()
                .load(types::I64, trusted(), base, off + PAYLOAD),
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
                let v = st.val[loc];
                match ty {
                    Ty::B => {
                        self.b.ins().istore8(trusted(), v, base, off + 1);
                    }
                    _ => {
                        self.b
                            .ins()
                            .store(trusted(), v, base, off + PAYLOAD);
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

    /// After `vm.rs` ran the instructions `from..to`: the places they may have written are
    /// not known any more, the others keep what is known of them. A place holds the same
    /// value in the frame as before (the frame was brought up to date), so a kind known
    /// stays true unless an instruction wrote the place. Instructions whose places are not
    /// listed here make everything unknown.
    fn kill_after(&mut self, st: &mut St, from: u32, to: u32) {
        let mut hit = vec![false; self.nloc];
        let mut calls = false;
        for at in from..to {
            if !self.effect(&self.vc.ops[at as usize], &mut hit, &mut calls) {
                return self.kill(st);
            }
        }
        for (loc, &written) in hit.iter().enumerate() {
            // Code that runs a function may set any script name and any place that holds
            // `()` (a name given its first value by a lending call).
            let global = loc >= self.nframe;
            if written || (calls && (global || st.ty[loc] == Ty::U)) {
                if st.ty[loc].typed() {
                    st.hint[loc] = st.ty[loc];
                }
                st.ty[loc] = Ty::Unk;
                st.phys[loc] = Phys::Sync;
            }
        }
    }

    /// Marks in `hit` the places the instruction may write (a temporary it reads is left
    /// `()`), and sets `calls` when it may run a function. `false` when the instruction is
    /// not one whose places are known.
    fn effect(&self, op: &Op, hit: &mut [bool], calls: &mut bool) -> bool {
        let nframe = self.nframe;
        let put = |hit: &mut [bool], loc: usize| {
            if let Some(h) = hit.get_mut(loc) {
                *h = true;
            }
        };
        let read = |hit: &mut [bool], src: Src| {
            if src.kind() == TEMP {
                if let Some(h) = hit.get_mut(src.at()) {
                    *h = true;
                }
            }
        };
        let place = |hit: &mut [bool], src: Src| match src.kind() {
            CONST => {}
            GLOBAL => {
                if let Some(loc) = self.gloc(src.at() as u32) {
                    hit[loc] = true;
                }
            }
            _ => {
                if let Some(h) = hit.get_mut(src.at()) {
                    *h = true;
                }
            }
        };
        let global = |hit: &mut [bool], id: u32| {
            if let Some(loc) = self.gloc(id) {
                hit[loc] = true;
            }
        };
        let from_base = |hit: &mut [bool], base: u32| {
            for h in hit.iter_mut().take(nframe).skip(base as usize) {
                *h = true;
            }
        };
        match *op {
            Op::Load { dst, src } => {
                put(hit, dst as usize);
                read(hit, src);
            }
            Op::SetG { id, src }
            | Op::LetG { id, src }
            | Op::AddG { id, src }
            | Op::AddGK { id, src, .. }
            | Op::ArithG { id, src, .. } => {
                global(hit, id);
                read(hit, src);
            }
            Op::ChkG { .. } | Op::JmpHasG { .. } | Op::Jmp { .. } | Op::DepthChk { .. } => {}
            Op::RangeChk { .. } => {}
            Op::Bin { dst, a, b, .. } => {
                put(hit, dst as usize);
                read(hit, a);
                read(hit, b);
            }
            Op::BinK { dst, a, b, .. } => {
                put(hit, dst as usize);
                read(hit, a);
                read(hit, b);
            }
            Op::ModK { dst, a, .. } | Op::DivK { dst, a, .. } => {
                put(hit, dst as usize);
                read(hit, a);
            }
            Op::ModFix { dst, a, b } => {
                put(hit, dst as usize);
                read(hit, a);
                read(hit, b);
            }
            Op::Neg { dst, a } | Op::Not { dst, a } | Op::Truth { dst, a } => {
                put(hit, dst as usize);
                read(hit, a);
            }
            Op::JmpIf { a, .. } | Op::JmpIfNot { a, .. } => read(hit, a),
            Op::JmpCmp { a, b, .. }
            | Op::JmpCmpNot { a, b, .. }
            | Op::JmpCmpK { a, b, .. }
            | Op::JmpCmpNotK { a, b, .. }
            | Op::RowChk { a, i: b, .. } => {
                read(hit, a);
                read(hit, b);
            }
            Op::Call { base, dst, .. }
            | Op::OCall { base, dst, .. }
            | Op::CallVal { base, dst, .. }
            | Op::CallB { base, dst, .. } => {
                *calls = true;
                from_base(hit, base);
                put(hit, dst as usize);
            }
            Op::CallMove { x, base, dst } => {
                *calls = true;
                from_base(hit, base);
                put(hit, dst as usize);
                match self.vc.lends[x as usize].root {
                    VarRef::Local(slot) => put(hit, slot as usize),
                    VarRef::Global(id) | VarRef::Ovr(id) => global(hit, id),
                }
            }
            Op::Index2 { dst, x, .. } => {
                put(hit, dst as usize);
                for src in self.vc.pairs[x as usize] {
                    read(hit, src);
                }
            }
            Op::FieldAt { dst, x, .. } => {
                put(hit, dst as usize);
                for src in self.vc.pairs[x as usize] {
                    read(hit, src);
                }
            }
            Op::MapBump { x, .. } => {
                let bump = &self.vc.bumps[x as usize];
                place(hit, bump.root);
                read(hit, bump.key);
            }
            Op::SdPush { x, .. } => {
                let g = &self.vc.groups[x as usize];
                if g.test == crate::vm::TEST_NONE {
                    place(hit, g.root);
                    for at in g.base..g.base + 4 {
                        put(hit, at as usize);
                    }
                } else {
                    read(hit, g.root);
                    put(hit, g.base as usize);
                }
                put(hit, g.dst as usize);
            }
            Op::StrNew { dst, .. } => put(hit, dst as usize),
            Op::Meth { dst, a, x } => {
                put(hit, dst as usize);
                read(hit, a);
                for src in self.vc.meths[x as usize].args.iter() {
                    read(hit, *src);
                }
            }
            Op::StrAdd { t, src, .. } => {
                // A value made into text may run the program's own `__str__`.
                *calls = true;
                put(hit, t as usize);
                read(hit, src);
            }
            Op::Index { dst, a, i } => {
                put(hit, dst as usize);
                read(hit, a);
                read(hit, i);
            }
            Op::Field { dst, a, .. } | Op::Len { dst, a, .. } => {
                put(hit, dst as usize);
                read(hit, a);
            }
            Op::IndexSet2 { val, x, .. } => {
                let [root, i, k] = self.vc.pairs[x as usize];
                place(hit, root);
                read(hit, val);
                read(hit, i);
                read(hit, k);
            }
            Op::FieldSetAt { val, x, .. } => {
                let [root, i, _] = self.vc.pairs[x as usize];
                place(hit, root);
                read(hit, val);
                read(hit, i);
            }
            Op::Push { root, val, .. } => {
                place(hit, root);
                read(hit, val);
            }
            Op::PushAt { p, .. } => {
                let [root, key, val] = self.vc.pairs[p as usize];
                place(hit, root);
                read(hit, key);
                read(hit, val);
            }
            Op::PushField { p, .. } => {
                let [root, val, _] = self.vc.pairs[p as usize];
                place(hit, root);
                read(hit, val);
            }
            Op::IndexSetField { p, .. } => {
                let [root, idx, val] = self.vc.pairs[p as usize];
                place(hit, root);
                read(hit, idx);
                read(hit, val);
            }
            Op::MutMField { dst, x, p } => {
                let [root, _, _] = self.vc.pairs[p as usize];
                place(hit, root);
                for t in self.vc.muts[x as usize].1.iter() {
                    put(hit, *t as usize);
                }
                put(hit, dst as usize);
            }
            Op::AddTo { dst, src } | Op::ArithTo { dst, src, .. } | Op::AddToK { dst, src, .. } => {
                put(hit, dst as usize);
                read(hit, src);
            }
            Op::IndexSet { root, val, idx, .. } => {
                place(hit, root);
                read(hit, val);
                read(hit, idx);
            }
            Op::FieldSet { root, val, .. } => {
                place(hit, root);
                read(hit, val);
            }
            Op::ForLoop { base, var, .. }
            | Op::ForNext { base, var, .. }
            | Op::ForInNext { base, var, .. }
            | Op::ForInMore { base, var, .. } => {
                for loc in base as usize..base as usize + 3 {
                    put(hit, loc);
                }
                put(hit, var as usize);
            }
            Op::ForInPrep { base } => {
                for loc in base as usize..base as usize + 3 {
                    put(hit, loc);
                }
            }
            Op::CompPrep {
                base, pairs, by, ..
            } => {
                for loc in base as usize..base as usize + if pairs { 6 } else { 4 } {
                    put(hit, loc);
                }
                if by != 0 {
                    put(hit, base as usize + if pairs { 6 } else { 4 });
                }
            }
            Op::Show { t } => put(hit, t as usize),
            Op::Rec { dst, base, x } => {
                let given = self.vc.recs_given(x as usize);
                for loc in base as usize..base as usize + given {
                    put(hit, loc);
                }
                put(hit, dst as usize);
            }
            Op::PrintLine { base, n, dst } => {
                for loc in base as usize..(base + n) as usize {
                    put(hit, loc);
                }
                put(hit, dst as usize);
            }
            Op::CompKey { base, t, x } => {
                put(hit, base as usize + 2);
                put(hit, t as usize);
                put(hit, t as usize + 1);
                put(hit, x as usize);
            }
            Op::CompByEnd { base, dst, x, .. } => {
                for loc in base as usize..base as usize + 4 {
                    put(hit, loc);
                }
                put(hit, x as usize);
                put(hit, dst as usize);
            }
            Op::CompNext { base, var, .. } | Op::CompMore { base, var, .. } => {
                for loc in base as usize..base as usize + 2 {
                    put(hit, loc);
                }
                put(hit, var as usize);
            }
            Op::CompPush { base, t } => {
                put(hit, base as usize + 2);
                put(hit, t as usize);
            }
            Op::CompSplit { t, a, b } => {
                put(hit, t as usize);
                put(hit, t as usize + 1);
                put(hit, a as usize);
                put(hit, b as usize);
            }
            Op::CompPut { base, t } => {
                put(hit, base as usize + 2);
                put(hit, t as usize);
                put(hit, t as usize + 1);
            }
            Op::CompEnd { base, dst } => {
                for loc in base as usize..base as usize + 4 {
                    put(hit, loc);
                }
                put(hit, dst as usize);
            }
            Op::ListNew { dst, base, n, .. } => {
                for loc in base as usize..(base + n) as usize {
                    put(hit, loc);
                }
                put(hit, dst as usize);
            }
            Op::InTuple { dst, a, base, n } => {
                *calls = true;
                read(hit, a);
                for loc in base as usize..base as usize + n as usize {
                    put(hit, loc);
                }
                put(hit, dst as usize);
            }
            Op::MapNew { dst, base, x } => {
                let n = self.vc.keys[x as usize].len();
                for loc in base as usize..base as usize + n {
                    put(hit, loc);
                }
                put(hit, dst as usize);
            }
            Op::MutM { dst, root, x } => {
                for t in self.vc.muts[x as usize].1.iter() {
                    put(hit, *t as usize);
                }
                place(hit, root);
                put(hit, dst as usize);
            }
            Op::LoopPass { t } => put(hit, t as usize),
            Op::LoopCmp { t, a, b, .. } => {
                put(hit, t as usize);
                read(hit, a);
                read(hit, b);
            }
            Op::Clear { lo, hi } => {
                for loc in lo..hi {
                    put(hit, loc as usize);
                }
            }
            _ => return false,
        }
        true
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

    /// Leaves to the instruction list, and notes the guess `k` of the instruction in hand
    /// as wrong, unless the tag `tag` is `want`.
    fn miss_unless(&mut self, tag: CValue, want: u8, k: u32) {
        let wrong = self.b.ins().icmp_imm_s(IntCC::NotEqual, tag, want as i64);
        self.miss_if(wrong, tag, k);
    }

    /// Leaves to the instruction list, and notes the guess `k` as wrong with the tag
    /// `tag` met instead, when `wrong` is not zero.
    fn miss_if(&mut self, wrong: CValue, tag: CValue, k: u32) {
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
        self.b.ins().brif(wrong, miss, &[], cont, &[]);
        self.b.switch_to_block(cont);
    }

    /// Whether to guess, for the operand `k`, that the place `loc` holds a value with the
    /// tag `tag`: it did when the list was compiled, and the guess has not failed here.
    fn heap_guess(&self, st: &St, loc: usize, k: u32, tag: u8) -> bool {
        st.ty[loc] == Ty::Unk
            && self.meta.tags.get(loc) == Some(&tag)
            && !self.meta.guesses.contains_key(&(self.pc << 8 | k))
    }

    /// The kind to guess, for the operand `k`, for an item whose tag was `seen` when the
    /// list was compiled.
    fn item_guess(&self, k: u32, seen: u8) -> Option<Ty> {
        let kind = match self.meta.guesses.get(&(self.pc << 8 | k)) {
            Some(kind) => *kind,
            None => Ty::of_tag(seen),
        };
        kind.typed().then_some(kind)
    }

    /// The items of the list the place `loc` holds, guess `k`: where they start, how many
    /// there are, and the shared block that holds them.
    fn list_of(&mut self, loc: usize, k: u32) -> (CValue, CValue, CValue) {
        let tag = self.tag_of(loc);
        self.miss_unless(tag, TAG_LIST, k);
        let (base, off) = self.addr(loc);
        let shared = self
            .b
            .ins()
            .load(types::I64, trusted(), base, off + PAYLOAD);
        self.list_at(shared)
    }

    fn list_at(&mut self, shared: CValue) -> (CValue, CValue, CValue) {
        let lay = layout();
        let ptr = self
            .b
            .ins()
            .load(types::I64, trusted(), shared, lay.vec_ptr);
        let len = self
            .b
            .ins()
            .load(types::I64, trusted(), shared, lay.vec_len);
        (ptr, len, shared)
    }

    /// The address of the item `n` of the items at `ptr`.
    fn item_addr(&mut self, ptr: CValue, n: CValue) -> CValue {
        let off = self.b.ins().imul_imm_s(n, SIZE as i64);
        self.b.ins().iadd(ptr, off)
    }

    /// How to expect the list at the guess `k` to keep its items, when `seen` is how the
    /// list in that place kept them when the list was compiled: whole values
    /// ([`Keep::Values`]) or plain numbers of one kind. `None`: no fast path here.
    fn keep_guess(&self, k: u32, seen: u8) -> Option<Keep> {
        match self.meta.guesses.get(&(self.pc << 8 | k)) {
            Some(ty) if ty.typed() => Some(Keep::Plain(*ty)),
            Some(Ty::U) => Some(Keep::Values),
            Some(_) => None,
            None => match seen {
                KEEP_VALUES => Some(Keep::Values),
                KEEP_INT => Some(Keep::Plain(Ty::I)),
                KEEP_FLOAT => Some(Keep::Plain(Ty::F)),
                KEEP_BOOL => Some(Keep::Plain(Ty::B)),
                _ => None,
            },
        }
    }

    /// Leaves, and notes the guess `k` as wrong with the kind met instead, unless the
    /// shared block at `shared` keeps its items as `keep`.
    fn guard_keep(&mut self, shared: CValue, keep: Keep, k: u32) {
        let kind = self
            .b
            .ins()
            .load(types::I8, trusted(), shared, layout().list_kind);
        let wrong = self
            .b
            .ins()
            .icmp_imm_s(IntCC::NotEqual, kind, keep.code() as i64);
        // One less than the kind is the tag of its plain items; whole values are noted
        // with the tag of nothing.
        let met = self.b.ins().iadd_imm_s(kind, -1);
        let met = self.b.ins().band_imm_s(met, TAG_UNIT as i64);
        self.miss_if(wrong, met, k);
    }

    /// The address of the item `n` of items kept as `keep` at `ptr`.
    fn kept_addr(&mut self, ptr: CValue, n: CValue, keep: Keep) -> CValue {
        match keep {
            Keep::Values => self.item_addr(ptr, n),
            Keep::Plain(Ty::B) => self.b.ins().iadd(ptr, n),
            Keep::Plain(_) => {
                let off = self.b.ins().ishl_imm_s(n, 3);
                self.b.ins().iadd(ptr, off)
            }
        }
    }

    /// The number or Bool of the kind `ty` at `addr` in items kept as `keep`.
    fn load_kept(&mut self, addr: CValue, keep: Keep, ty: Ty) -> CValue {
        match keep {
            Keep::Values => self.load_item(addr, ty),
            Keep::Plain(Ty::F) => self.b.ins().load(types::F64, trusted(), addr, 0),
            Keep::Plain(Ty::B) => self
                .b
                .ins()
                .uload8(types::I64, trusted(), addr, 0),
            Keep::Plain(_) => self.b.ins().load(types::I64, trusted(), addr, 0),
        }
    }

    /// The kind of number an item of the list has, for the guess `k` about one item of a
    /// list of whole values whose first item had the tag `seen`.
    fn kept_kind(&self, keep: Keep, k: u32, seen: u8) -> Option<Ty> {
        match keep {
            Keep::Plain(ty) => Some(ty),
            Keep::Values => self.item_guess(k, seen),
        }
    }

    /// The number or Bool of the kind `ty` in the `Value` at `addr`.
    fn load_item(&mut self, addr: CValue, ty: Ty) -> CValue {
        match ty {
            Ty::F => self
                .b
                .ins()
                .load(types::F64, trusted(), addr, PAYLOAD),
            Ty::B => self
                .b
                .ins()
                .uload8(types::I64, trusted(), addr, 1),
            _ => self
                .b
                .ins()
                .load(types::I64, trusted(), addr, PAYLOAD),
        }
    }

    fn store_item(&mut self, addr: CValue, ty: Ty, v: CValue, with_tag: bool) {
        if with_tag {
            let tag = self.b.ins().iconst(types::I8, ty.tag() as i64);
            self.b.ins().store(trusted(), tag, addr, 0);
        }
        match ty {
            Ty::B => {
                self.b.ins().istore8(trusted(), v, addr, 1);
            }
            _ => {
                self.b.ins().store(trusted(), v, addr, PAYLOAD);
            }
        }
    }

    /// Leaves unless the shared block at `shared` has one holder (and no weak one): only
    /// then is it changed in place.
    fn guard_unshared(&mut self, shared: CValue) {
        // By Python's rules a change is every holder's (docs/DESIGN_V69.md).
        if crate::dict::python_rules_running() {
            return;
        }
        let strong = self
            .b
            .ins()
            .load(types::I64, trusted(), shared, 0);
        let weak = self
            .b
            .ins()
            .load(types::I64, trusted(), shared, 8);
        let both = self.b.ins().band(strong, weak);
        let any = self.b.ins().bor(strong, weak);
        // Both counts are 1 exactly when their `and` and their `or` are.
        let a = self.b.ins().icmp_imm_s(IntCC::NotEqual, both, 1);
        let b = self.b.ins().icmp_imm_s(IntCC::NotEqual, any, 1);
        let shared = self.b.ins().bor(a, b);
        self.guard(shared);
    }

    /// `self.p.x`: a field of a place's record that holds a record (`Field` into a
    /// temporary), then a field of that record (`Field` of the temporary), read in one step
    /// with no record taken out: the inner record's shape is checked where it lies. Every
    /// guess is the first instruction's, so a wrong one leaves before either has run
    /// (docs/DESIGN_V200.md).
    fn nested_field(&mut self, st: &mut St, t: u32, a: Src, name: u32) -> bool {
        let pc = self.pc as usize;
        let Some(&Op::Field {
            dst: d2,
            a: inner,
            name: name2,
        }) = self.vc.ops.get(pc + 1)
        else {
            return false;
        };
        if inner.kind() != TEMP
            || inner.at() != t as usize
            || d2 == t
            || self.leaders.get(pc + 1).copied().unwrap_or(true)
            || self.banned.get(pc + 1).copied().unwrap_or(true)
        {
            return false;
        }
        let loc = a.at();
        let Some((shape, tags)) = self.meta.shapes.get(&loc) else {
            return false;
        };
        let Some(at) = shape.find(&self.vc.fields[name as usize]) else {
            return false;
        };
        if tags.get(at) != Some(&TAG_MODEL) {
            return false;
        }
        let Some((shape2, tags2)) = self.meta.shapes2.get(&(loc, at)) else {
            return false;
        };
        let shape2 = *shape2;
        let Some(at2) = shape2.find(&self.vc.fields[name2 as usize]) else {
            return false;
        };
        let Some(seen2) = tags2.get(at2).copied() else {
            return false;
        };
        // Guesses 3 to 5 are the inner record's: none may have failed before.
        if (3..=5).any(|k| self.meta.guesses.contains_key(&(self.pc << 8 | k))) {
            return false;
        }
        let Some(kind) = Ty::of_tag(seen2).typed().then_some(Ty::of_tag(seen2)) else {
            return false;
        };
        let Some((at, _, vals)) = self.record_of(st, loc, name) else {
            return false;
        };
        let lay = layout();
        let addr = self
            .b
            .ins()
            .iadd_imm_s(vals, ARC_DATA as i64 + at as i64 * SIZE as i64);
        let tag = self.b.ins().load(types::I8, trusted(), addr, 0);
        self.miss_unless(tag, TAG_MODEL, 3);
        let has = self.b.ins().load(types::I64, trusted(), addr, lay.rec_shape);
        let other = self
            .b
            .ins()
            .icmp_imm_s(IntCC::NotEqual, has, shape2 as *const Shape as usize as i64);
        let none = self.b.ins().iconst(types::I8, TAG_NONE as i64);
        self.miss_if(other, none, 4);
        let vals2 = self.b.ins().load(types::I64, trusted(), addr, lay.rec_vals);
        let addr2 = self
            .b
            .ins()
            .iadd_imm_s(vals2, ARC_DATA as i64 + at2 as i64 * SIZE as i64);
        let tag2 = self.b.ins().load(types::I8, trusted(), addr2, 0);
        self.miss_unless(tag2, kind.tag(), 5);
        let v = self.load_item(addr2, kind);
        self.prep_write(st, d2 as usize, false);
        self.write(st, d2 as usize, kind, v);
        self.skip = self.pc + 2;
        true
    }

    /// The record the place `loc` holds, when it has the shape it had when the list was
    /// compiled: the field `name`'s position, the tag its value had then, and the address
    /// of the record's shared values. Guesses 0 and 1.
    fn record_of(&mut self, st: &St, loc: usize, name: u32) -> Option<(usize, u8, CValue)> {
        if !self.heap_guess(st, loc, 0, TAG_MODEL) || !self.heap_guess(st, loc, 1, TAG_MODEL) {
            return None;
        }
        let (shape, tags) = self.meta.shapes.get(&loc)?;
        let at = shape.find(&self.vc.fields[name as usize])?;
        let seen = *tags.get(at)?;
        let want = *shape as *const Shape as usize as i64;
        let lay = layout();
        let tag = self.tag_of(loc);
        self.miss_unless(tag, TAG_MODEL, 0);
        let (base, off) = self.addr(loc);
        let has = self
            .b
            .ins()
            .load(types::I64, trusted(), base, off + lay.rec_shape);
        let other = self.b.ins().icmp_imm_s(IntCC::NotEqual, has, want);
        let none = self.b.ins().iconst(types::I8, TAG_NONE as i64);
        self.miss_if(other, none, 1);
        let vals = self
            .b
            .ins()
            .load(types::I64, trusted(), base, off + lay.rec_vals);
        Some((at, seen, vals))
    }

    /// The number or Bool in the place `loc`, for the operand `k`.
    fn read_loc(&mut self, st: &mut St, loc: usize, k: u32) -> Read {
        match st.ty[loc] {
            Ty::I | Ty::B | Ty::F => Read::Val(st.ty[loc], st.val[loc]),
            Ty::U => Read::Unit,
            Ty::Unk => {
                let kind = self.guess(k, st.hint[loc]);
                if !kind.typed() {
                    return Read::No;
                }
                let tag = self.tag_of(loc);
                self.miss_unless(tag, kind.tag(), k);
                let v = self.load_payload(loc, kind);
                st.ty[loc] = kind;
                st.hint[loc] = kind;
                st.phys[loc] = Phys::Sync;
                st.val[loc] = v;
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
            .icmp_imm_s(IntCC::UnsignedGreaterThan, tag, TAG_UNIT as i64);
        if none {
            let some = self
                .b
                .ins()
                .icmp_imm_s(IntCC::NotEqual, tag, layout().none_tag as i64);
            owns = self.b.ins().band(owns, some);
        }
        if !none && loc >= self.vc.nslots as usize && loc < self.nframe {
            // A temporary that an instruction handed to `vm.rs` read and left as it was
            // (a method's receiver and arguments are read in place): nothing reads it
            // again, so it is emptied here, as `vm.rs` would do by the store
            // (docs/DESIGN_V198.md).
            let (free, join) = (self.b.create_block(), self.b.create_block());
            self.b.set_cold_block(free);
            self.b.ins().brif(owns, free, &[], join, &[]);
            self.b.switch_to_block(free);
            let f = self
                .b
                .ins()
                .iconst(types::I64, ahs_clear as *const () as usize as i64);
            let from = self.b.ins().iconst(types::I64, loc as i64);
            let to = self.b.ins().iconst(types::I64, loc as i64 + 1);
            self.b
                .ins()
                .call_indirect(self.clear_sig, f, &[self.slots, from, to]);
            self.b.ins().jump(join, &[]);
            self.b.switch_to_block(join);
        } else {
            self.guard(owns);
        }
        st.ty[loc] = Ty::U;
        st.phys[loc] = Phys::Junk;
    }

    /// `loc` holds the number or Bool `v` from here on (after [`Self::prep_write`]).
    fn write(&mut self, st: &mut St, loc: usize, ty: Ty, v: CValue) {
        st.val[loc] = v;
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
                            let min = self.b.ins().icmp_imm_s(IntCC::Equal, a, i64::MIN);
                            self.guard(min);
                        }
                        Some(d) => {
                            // A literal divisor: multiplications and shifts in place of
                            // the processor's slow division.
                            let q = self.div_const(a, d);
                            if op == BinOp::Div {
                                return (Ty::I, q);
                            }
                            let back = self.b.ins().imul_imm_s(q, d);
                            return (Ty::I, self.b.ins().isub(a, back));
                        }
                        None => {
                            let zero = self.b.ins().icmp_imm_s(IntCC::Equal, b, 0);
                            self.guard(zero);
                            let minus = self.b.ins().icmp_imm_s(IntCC::Equal, b, -1);
                            let min = self.b.ins().icmp_imm_s(IntCC::Equal, a, i64::MIN);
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

    /// `n / d` for a literal `d` that is neither 0 nor -1, rounded toward zero.
    fn div_const(&mut self, n: CValue, d: i64) -> CValue {
        if d == 1 {
            return n;
        }
        let abs = d.unsigned_abs();
        if abs.is_power_of_two() {
            // A negative `n` is rounded up: add `2^s - 1` first.
            let s = abs.trailing_zeros() as i64;
            let sign = self.b.ins().sshr_imm_s(n, 63);
            let bias = self.b.ins().ushr_imm_s(sign, 64 - s);
            let sum = self.b.ins().iadd(n, bias);
            let q = self.b.ins().sshr_imm_s(sum, s);
            return if d < 0 { self.b.ins().ineg(q) } else { q };
        }
        let (m, s) = magic(d);
        let mul = self.b.ins().iconst(types::I64, m);
        let mut q = self.b.ins().smulhi(n, mul);
        if d > 0 && m < 0 {
            q = self.b.ins().iadd(q, n);
        } else if d < 0 && m > 0 {
            q = self.b.ins().isub(q, n);
        }
        if s > 0 {
            q = self.b.ins().sshr_imm_s(q, s as i64);
        }
        let sign = self.b.ins().ushr_imm_s(q, 63);
        self.b.ins().iadd(q, sign)
    }

    /// Whether `a op b` holds, for a comparison of two numbers.
    fn compare(
        &mut self,
        op: BinOp,
        (ta, a): (Ty, CValue),
        (tb, b): (Ty, CValue),
    ) -> Option<CValue> {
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
        // An Int past 2^53 is compared exactly by the instruction list, not as a Float.
        for (t, v) in [(ta, a), (tb, b)] {
            if t == Ty::I {
                let shifted = self.b.ins().iadd_imm_s(v, 1 << 53);
                let far = self
                    .b
                    .ins()
                    .icmp_imm_s(IntCC::UnsignedGreaterThan, shifted, 1 << 54);
                self.guard(far);
            }
        }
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
        let (stop, alts, falls) = self.run_from(alt);
        self.stepped.push((self.pc, stop));
        self.skip = stop;
        self.flush(st);
        let f = self
            .b
            .ins()
            .iconst(types::I64, ahs_step as *const () as usize as i64);
        let vc = self
            .b
            .ins()
            .iconst(types::I64, self.vc as *const VmCode as usize as i64);
        let range = self
            .b
            .ins()
            .iconst(types::I64, self.pc as i64 | (stop as i64) << 32);
        let call = self.b.ins().call_indirect(
            self.step_sig,
            f,
            &[self.ctx, vc, self.slots, self.info, range, self.dn],
        );
        let at = self.b.inst_results(call)[0];
        let sp = self
            .b
            .ins()
            .load(types::I64, trusted(), self.ctx, CTX_SCRIPT);
        self.b.def_var(self.sp, sp);
        self.kill_after(st, self.pc, stop);
        let next = self.b.create_block();
        if falls {
            let other = self.b.create_block();
            let on = self.b.ins().icmp_imm_s(IntCC::Equal, at, stop as i64);
            self.b.ins().brif(on, next, &[], other, &[]);
            self.b.switch_to_block(other);
        }
        for to in alts {
            let there = self.edge(to, st.clone());
            let away = self.b.create_block();
            let jumped = self.b.ins().icmp_imm_s(IntCC::Equal, at, to as i64);
            self.b.ins().brif(jumped, there, &[], away, &[]);
            self.b.switch_to_block(away);
        }
        self.b.ins().return_(&[at]);
        self.b.switch_to_block(next);
        falls
    }

    /// The instruction in hand through `vm.rs`'s fast case ([`ahs_fast`]), and through
    /// [`ahs_step`] when that says no. Either way only the places the instruction writes
    /// stop being known (`kill_after`), so what follows stays machine code. `to` is where
    /// the instruction goes when the fast case finds it done and the instruction jumps
    /// (`MapBump`).
    fn fast(&mut self, st: &mut St, to: Option<u32>) -> bool {
        let pc = self.pc;
        // A script name that had no value yet when the list was compiled (code the run has
        // not reached): leave it to `vm.rs`, so that a later compilation knows what it holds.
        let (srcs, _) = operands(&self.vc.ops[pc as usize]);
        let extra: &[Src] = match self.vc.ops[pc as usize] {
            Op::Meth { x, .. } => &self.vc.meths[x as usize].args,
            _ => &[],
        };
        let unseen = srcs
            .into_iter()
            .flatten()
            .chain(extra.iter().copied())
            .any(|src| {
                src.kind() == GLOBAL
                    && self
                        .loc_of(src)
                        .and_then(|loc| self.meta.tags.get(loc).copied())
                        .is_none_or(|tag| tag == TAG_NONE)
                    // A name the list itself gives its values (a loop's `for b in bs:` in
                    // the script) is read by the fast case too (docs/DESIGN_V189.md).
                    && !self.vc.ops.iter().any(|op| {
                        matches!(*op, Op::SetG { id, .. } | Op::LetG { id, .. }
                            if id as usize == src.at())
                    })
            });
        let Some(kind) = crate::vm::fast_kind(&self.vc.ops[pc as usize]) else {
            return self.step(st, to);
        };
        if unseen {
            return self.step(st, to);
        }
        self.flush(st);
        let f = self.b.ins().iconst(types::I64, fast_fn(kind) as i64);
        let vc = self
            .b
            .ins()
            .iconst(types::I64, self.vc as *const VmCode as usize as i64);
        let at = self.b.ins().iconst(types::I64, pc as i64);
        let call = self.b.ins().call_indirect(
            self.step_sig,
            f,
            &[self.ctx, vc, self.slots, self.info, at, self.dn],
        );
        let res = self.b.inst_results(call)[0];
        let (slow, join) = (self.b.create_block(), self.b.create_block());
        self.b.set_cold_block(slow);
        let done = match to {
            Some(_) => {
                let next = self.b.create_block();
                let on = self.b.create_block();
                let is_next = self
                    .b
                    .ins()
                    .icmp_imm_s(IntCC::Equal, res, crate::vm::FAST_NEXT as i64);
                self.b.ins().brif(is_next, join, &[], on, &[]);
                self.b.switch_to_block(on);
                let is_slow = self
                    .b
                    .ins()
                    .icmp_imm_s(IntCC::Equal, res, crate::vm::FAST_SLOW as i64);
                self.b.ins().brif(is_slow, slow, &[], next, &[]);
                Some(next)
            }
            None => {
                let is_slow = self.b.ins().icmp_imm_s(IntCC::NotEqual, res, 0);
                self.b.ins().brif(is_slow, slow, &[], join, &[]);
                None
            }
        };
        // The slow way: `vm.rs` runs the instruction, errors and all.
        self.b.switch_to_block(slow);
        let step = self
            .b
            .ins()
            .iconst(types::I64, ahs_step as *const () as usize as i64);
        let range = self
            .b
            .ins()
            .iconst(types::I64, pc as i64 | (pc as i64 + 1) << 32);
        let call = self.b.ins().call_indirect(
            self.step_sig,
            step,
            &[self.ctx, vc, self.slots, self.info, range, self.dn],
        );
        let went = self.b.inst_results(call)[0];
        let away = self.b.create_block();
        self.b.set_cold_block(away);
        let on = self.b.ins().icmp_imm_s(IntCC::Equal, went, pc as i64 + 1);
        if let (Some(to), Some(_)) = (to, done) {
            let other = self.b.create_block();
            self.b.ins().brif(on, join, &[], other, &[]);
            self.b.switch_to_block(other);
            let jumped = self.b.ins().icmp_imm_s(IntCC::Equal, went, to as i64);
            let mut st_to = st.clone();
            self.reload_sp();
            self.kill_after(&mut st_to, pc, pc + 1);
            let there = self.edge(to, st_to);
            self.b.ins().brif(jumped, there, &[], away, &[]);
        } else {
            self.b.ins().brif(on, join, &[], away, &[]);
        }
        self.b.switch_to_block(away);
        self.b.ins().return_(&[went]);
        if let (Some(to), Some(next)) = (to, done) {
            self.b.switch_to_block(next);
            let mut st_to = st.clone();
            self.reload_sp();
            self.kill_after(&mut st_to, pc, pc + 1);
            let there = self.edge(to, st_to);
            self.b.ins().jump(there, &[]);
        }
        self.b.switch_to_block(join);
        self.reload_sp();
        self.kill_after(st, pc, pc + 1);
        if let Some((loc, ty)) = self.result_hint(&self.vc.ops[pc as usize]) {
            // What the fast case leaves there, as a guess a later read tests.
            if st.ty[loc] == Ty::Unk {
                st.hint[loc] = ty;
            }
        }
        true
    }

    /// The kind an instruction with a fast case most likely leaves in its place: what a
    /// later read of that place guesses (and tests) instead of leaving it to `vm.rs`.
    fn result_hint(&self, op: &Op) -> Option<(usize, Ty)> {
        let of_tag = |tag: u8| match tag {
            TAG_INT => Some(Ty::I),
            TAG_FLOAT => Some(Ty::F),
            TAG_BOOL => Some(Ty::B),
            _ => None,
        };
        match *op {
            Op::Len { dst, .. } => Some((dst as usize, Ty::I)),
            Op::CallB { x, dst, .. } => match &*self.vc.bcalls[x as usize].0 {
                "int" | "len" => Some((dst as usize, Ty::I)),
                "float" => Some((dst as usize, Ty::F)),
                _ => None,
            },
            Op::Meth { x, dst, .. } => match &*self.vc.meths[x as usize].name {
                "len" | "find" | "rfind" | "count" | "index" => Some((dst as usize, Ty::I)),
                "startswith" | "endswith" | "starts_with" | "ends_with" | "contains"
                | "isdigit" | "isalpha" | "isspace" | "isalnum" | "isupper" | "islower" => {
                    Some((dst as usize, Ty::B))
                }
                _ => None,
            },
            Op::Index { dst, a, .. } => {
                let loc = self.loc_of(a)?;
                let tag = self.meta.elem.get(loc).copied()?;
                of_tag(tag).map(|ty| (dst as usize, ty))
            }
            _ => None,
        }
    }

    /// `f(..)` through a function value (`CallVal`): the value is matched against the
    /// functions the dispatcher names ([`ahs_pick`]), and the one it names is called as
    /// machine code calls (`call`), with the dispatcher as the last arm. The value stays in
    /// its place until the call is over, then is cleared.
    fn call_val(&mut self, st: &mut St, x: u32, base: usize, dst: usize) -> bool {
        let cv = &self.vc.vals[x as usize];
        let (rel, disp) = (cv.rel, cv.f);
        let plain = cv.names.len();
        let held = cv.n as usize + 2;
        let arms: Vec<u32> = cv
            .names
            .iter()
            .chain(cv.carry.iter())
            .map(|(_, f)| *f)
            .collect();
        if arms
            .iter()
            .chain(std::iter::once(&disp))
            .any(|f| self.code.fns[*f as usize].vm.is_none())
        {
            return self.step(st, None);
        }
        self.flush(st);
        let f = self
            .b
            .ins()
            .iconst(types::I64, ahs_pick as *const () as usize as i64);
        let vc = self
            .b
            .ins()
            .iconst(types::I64, self.vc as *const VmCode as usize as i64);
        let at = self.b.ins().iconst(types::I64, self.pc as i64);
        let call = self.b.ins().call_indirect(
            self.step_sig,
            f,
            &[self.ctx, vc, self.slots, self.info, at, self.dn],
        );
        let arm = self.b.inst_results(call)[0];
        let join = self.b.create_block();
        let mut switch = Switch::new();
        let blocks: Vec<Block> = (0..=arms.len()).map(|_| self.b.create_block()).collect();
        for (at, blk) in blocks.iter().enumerate().skip(1) {
            switch.set_entry(at as u128, *blk);
        }
        switch.emit(&mut self.b, arm, blocks[0]);
        let mut after: Option<St> = None;
        for (at, blk) in blocks.iter().enumerate() {
            self.b.switch_to_block(*blk);
            let mut sub = st.clone();
            let (f, frame) = match at {
                0 => (disp, base),
                _ => (arms[at - 1], base + 1),
            };
            if at > plain {
                // A function that holds a value: `ahs_ready` moves the arguments up one
                // place and puts the value before them, and the function is called at
                // `base + 1`. A frame with no room for that hands the instruction to
                // `vm.rs`.
                let ready = self
                    .b
                    .ins()
                    .iconst(types::I64, ahs_ready as *const () as usize as i64);
                let vc = self
                    .b
                    .ins()
                    .iconst(types::I64, self.vc as *const VmCode as usize as i64);
                let pc = self.b.ins().iconst(types::I64, self.pc as i64);
                let call = self.b.ins().call_indirect(
                    self.step_sig,
                    ready,
                    &[self.ctx, vc, self.slots, self.info, pc, self.dn],
                );
                let made = self.b.inst_results(call)[0];
                let (fast, slow) = (self.b.create_block(), self.b.create_block());
                self.b.ins().brif(made, fast, &[], slow, &[]);
                self.b.switch_to_block(slow);
                let mut low = sub.clone();
                self.held_call(&mut low, base, held, dst);
                self.b.ins().jump(join, &[]);
                self.b.switch_to_block(fast);
                for loc in base + 1..(base + held).min(self.nloc) {
                    sub.ty[loc] = Ty::Unk;
                    sub.phys[loc] = Phys::Sync;
                }
                self.call_with(
                    &mut sub,
                    (rel, f, frame, dst),
                    ahs_unready as *const () as usize,
                );
                sub.hint[dst] = Ty::Unk;
                self.b.ins().jump(join, &[]);
                if after.is_none() {
                    after = Some(sub);
                }
                continue;
            }
            self.call(&mut sub, rel, f, frame, dst);
            // The arms differ only in their guess for the answer.
            sub.hint[dst] = Ty::Unk;
            self.b.ins().jump(join, &[]);
            if after.is_none() {
                after = Some(sub);
            }
        }
        self.b.switch_to_block(join);
        if let Some(after) = after {
            *st = after;
        }
        // The value the call went through.
        let f = self
            .b
            .ins()
            .iconst(types::I64, ahs_clear as *const () as usize as i64);
        let from = self.b.ins().iconst(types::I64, base as i64);
        let to = self.b.ins().iconst(types::I64, base as i64 + 1);
        self.b
            .ins()
            .call_indirect(self.clear_sig, f, &[self.slots, from, to]);
        st.ty[base] = Ty::U;
        st.phys[base] = Phys::UnitMem;
        true
    }

    /// [`Self::call_val`]'s arm for a function that holds a value: the instruction handed
    /// to `vm.rs`. Afterwards the frame from `base` to the end of the moved arguments holds
    /// what the call left, the answer is in `dst`, and any name may have changed.
    fn held_call(&mut self, st: &mut St, base: usize, held: usize, dst: usize) {
        let step = self
            .b
            .ins()
            .iconst(types::I64, ahs_step as *const () as usize as i64);
        let vc = self
            .b
            .ins()
            .iconst(types::I64, self.vc as *const VmCode as usize as i64);
        let pc = self.b.ins().iconst(types::I64, self.pc as i64);
        let call = self.b.ins().call_indirect(
            self.step_sig,
            step,
            &[self.ctx, vc, self.slots, self.info, pc, self.dn],
        );
        let at = self.b.inst_results(call)[0];
        let (on, away) = (self.b.create_block(), self.b.create_block());
        let next = self.b.ins().icmp_imm_s(IntCC::Equal, at, self.pc as i64 + 1);
        self.b.ins().brif(next, on, &[], away, &[]);
        self.b.switch_to_block(away);
        self.b.ins().return_(&[at]);
        self.b.switch_to_block(on);
        self.reload_sp();
        for loc in 0..self.nloc {
            if loc == dst || loc >= self.nframe || (loc >= base && loc < base + held) {
                if st.ty[loc].typed() {
                    st.hint[loc] = st.ty[loc];
                }
                st.ty[loc] = Ty::Unk;
                st.phys[loc] = Phys::Sync;
            }
        }
    }

    fn reload_sp(&mut self) {
        let sp = self
            .b
            .ins()
            .load(types::I64, trusted(), self.ctx, CTX_SCRIPT);
        self.b.def_var(self.sp, sp);
    }

    /// The run of instructions `vm.rs` is given in one go, from the instruction in hand
    /// (which may also go on at `alt`): the instruction after the run, where else the run
    /// may go on, and whether it may go on after its last instruction. Instructions that
    /// follow are part of the run when they would be handed over one by one anyway, or
    /// stand right before such an instruction: every hand-over costs more than a few
    /// instructions run by the list.
    fn run_from(&self, alt: Option<u32>) -> (u32, Vec<u32>, bool) {
        let ops = &self.vc.ops;
        let n = ops.len() as u32;
        let mut alts: Vec<u32> = alt.into_iter().collect();
        let mut end = self.pc + 1;
        if !flow_of(&ops[self.pc as usize]).1 {
            return (end, alts, false);
        }
        let plain = |at: u32| {
            at < n
                && !self.leaders[at as usize]
                && !self.banned[at as usize]
                && flow_of(&ops[at as usize]) == (None, true)
        };
        loop {
            if end >= n || self.leaders[end as usize] || self.banned[end as usize] {
                break;
            }
            let op = &ops[end as usize];
            if matches!(op, Op::Ret { .. } | Op::RetVal { .. } | Op::Out { .. }) {
                break;
            }
            let sure = |at: u32| {
                at < n
                    && !self.leaders[at as usize]
                    && !self.banned[at as usize]
                    && self.sure_step(&ops[at as usize])
            };
            let take =
                sure(end) || (plain(end) && (sure(end + 1) || (plain(end + 1) && sure(end + 2))));
            if !take {
                break;
            }
            let (to, falls) = flow_of(op);
            if let Some(to) = to {
                if !alts.contains(&to) {
                    alts.push(to);
                }
            }
            end += 1;
            if !falls {
                return (end, alts, false);
            }
        }
        (end, alts, true)
    }

    /// Whether the instruction is handed to `vm.rs` whatever the frame holds: there is no
    /// fast path for it, or what it works on was no number, Bool or list of them when the
    /// list was compiled.
    fn sure_step(&self, op: &Op) -> bool {
        let tag = |src: Src| {
            self.loc_of(src)
                .and_then(|loc| self.meta.tags.get(loc).copied())
                .unwrap_or(TAG_NONE)
        };
        let items = |src: Src| {
            self.loc_of(src)
                .and_then(|loc| self.meta.elem.get(loc).copied())
                .unwrap_or(TAG_NONE)
        };
        match *op {
            Op::Tree { .. } | Op::TreeSt { .. } | Op::ForInPrep { .. } | Op::JmpHasG { .. } => true,
            // These have a fast case of their own (`fast`).
            Op::Load { .. } | Op::Index { .. } | Op::Len { .. } => false,
            Op::CallB { x, .. } => self.vc.bcalls[x as usize].2 == crate::vm::QUICK_NONE_PUB,
            Op::IndexSet {
                root, op: Some(_), ..
            } => {
                tag(root) != TAG_LIST
                    || !matches!(
                        self.loc_of(root)
                            .and_then(|loc| self.meta.keep.get(loc).copied()),
                        Some(KEEP_INT | KEEP_FLOAT)
                    )
            }
            Op::IndexSet { op: None, .. } => false,
            Op::IndexSet2 { x, .. } => {
                let root = self.vc.pairs[x as usize][0];
                tag(root) != TAG_LIST || items(root) != TAG_LIST
            }
            Op::Push { .. } => false,
            Op::FieldSetAt { .. } | Op::FieldAt { .. } => true,
            // A field of a place or a temporary has a fast case (`fast`).
            Op::Field { a, .. } => a.kind() != LOCAL && a.kind() != TEMP,
            Op::FieldSet { root, op, .. } => {
                root.kind() != LOCAL
                    || (op.is_some() && !self.meta.shapes.contains_key(&root.at()))
            }
            Op::Call { f, .. } => self.code.fns[f as usize].vm.is_none(),
            Op::CallMove { x, .. } => self.lend_direct(x).is_none(),
            _ => false,
        }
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
    fn update(
        &mut self,
        st: &mut St,
        target: Option<usize>,
        op: BinOp,
        src: Src,
        release: bool,
    ) -> bool {
        let Some(target) = target else {
            return self.step(st, None);
        };
        let Read::Val(tt, tv) = self.read_loc(st, target, 0) else {
            return self.step(st, None);
        };
        self.hint_like(st, src, tt);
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
                Read::No => self.fast(st, None),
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
                    _ => self.fast(st, None),
                }
            }
            Op::Bin { op, dst, a, b } => self.bin(st, op, dst as usize, a, b),
            // Two numbers as `Bin` does; anything else is the call, in the instruction list.
            Op::OCall { op, base, dst, .. } => self.ocall(st, op, base as usize, dst as usize),
            Op::BinK { op, dst, a, b, .. } => self.bin(st, op, dst as usize, a, b),
            Op::ModK { dst, a, k } => {
                let Read::Val(Ty::I, va) = self.read(st, a, 0) else {
                    return self.step(st, None);
                };
                // The operand is read before the place of the answer is looked at.
                self.prep_write(st, dst as usize, false);
                let r = self.b.ins().srem_imm_s(va, k as i64);
                let neg = self.b.ins().icmp_imm_s(IntCC::SignedLessThan, r, 0);
                let up = self.b.ins().iadd_imm_s(r, k as i64);
                let v = self.b.ins().select(neg, up, r);
                self.take(st, a);
                self.write(st, dst as usize, Ty::I, v);
                true
            }
            Op::ModFix { dst, a, b } => {
                let (Read::Val(Ty::I, vr), Read::Val(Ty::I, vb)) =
                    (self.read(st, a, 0), self.read(st, b, 1))
                else {
                    return self.step(st, None);
                };
                self.prep_write(st, dst as usize, false);
                // `b` added back where the remainder is not 0 and its sign is not `b`'s.
                let x = self.b.ins().bxor(vr, vb);
                let differ = self.b.ins().icmp_imm_s(IntCC::SignedLessThan, x, 0);
                let nonzero = self.b.ins().icmp_imm_s(IntCC::NotEqual, vr, 0);
                let fix = self.b.ins().band(differ, nonzero);
                let up = self.b.ins().iadd(vr, vb);
                let v = self.b.ins().select(fix, up, vr);
                self.take(st, a);
                self.take(st, b);
                self.write(st, dst as usize, Ty::I, v);
                true
            }
            Op::DivK { dst, a, k } => {
                let Read::Val(Ty::I, va) = self.read(st, a, 0) else {
                    return self.step(st, None);
                };
                self.prep_write(st, dst as usize, false);
                // The quotient rounded toward zero, less one where the remainder is below 0.
                let q = self.b.ins().sdiv_imm_s(va, k as i64);
                let r = self.b.ins().srem_imm_s(va, k as i64);
                let neg = self.b.ins().icmp_imm_s(IntCC::SignedLessThan, r, 0);
                let down = self.b.ins().iadd_imm_s(q, -1);
                let v = self.b.ins().select(neg, down, q);
                self.take(st, a);
                self.write(st, dst as usize, Ty::I, v);
                true
            }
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
                    .icmp_imm_s(IntCC::SignedGreaterThanOrEqual, passes, limit);
                self.guard(full);
                let more = self.b.ins().iadd_imm_s(passes, 1);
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
                _ => self.fast(st, Some(to)),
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
                    let f = self
                        .b
                        .ins()
                        .iconst(types::I64, ahs_clear as *const () as usize as i64);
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
                let next = self.b.ins().iadd_imm_s(curr, 1);
                let more = self.b.ins().icmp(IntCC::SignedLessThan, next, end);
                let again = self.b.create_block();
                let on = self.b.create_block();
                self.b.ins().brif(more, again, &[], on, &[]);
                self.b.switch_to_block(again);
                let limit = crate::limits::MAX_LOOP_ITERATIONS as i64;
                let full = self
                    .b
                    .ins()
                    .icmp_imm_s(IntCC::SignedGreaterThanOrEqual, passes, limit);
                self.guard(full);
                let mut looped = st.clone();
                self.prep_write(&mut looped, var as usize, false);
                let count = self.b.ins().iadd_imm_s(passes, 1);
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
                    .icmp_imm_s(IntCC::SignedGreaterThanOrEqual, passes, limit);
                self.guard(full);
                let more = self.b.ins().iadd_imm_s(passes, 1);
                self.write(st, t as usize, Ty::I, more);
                true
            }
            Op::Ret { src, .. } | Op::RetVal { src, .. } => self.ret(st, Some(src)),
            Op::Out { .. } => self.ret(st, None),
            Op::Call { rel, f, base, dst } => self.call(st, rel, f, base as usize, dst as usize),
            Op::CallMove { x, base, dst } => self.call_move(st, x, base as usize, dst as usize),
            Op::Index { dst, a, i } => {
                let Some(loc) = self.loc_of(a).filter(|_| a.kind() != TEMP) else {
                    return self.fast(st, None);
                };
                let seen = self.meta.elem.get(loc).copied().unwrap_or(TAG_NONE);
                let kept = self.meta.keep.get(loc).copied().unwrap_or(TAG_NONE);
                let (true, Some(keep)) = (
                    self.heap_guess(st, loc, 0, TAG_LIST),
                    self.keep_guess(3, kept),
                ) else {
                    return self.fast(st, None);
                };
                let Some(kind) = self.kept_kind(keep, 2, seen) else {
                    return self.fast(st, None);
                };
                let Read::Val(Ty::I, n) = self.read(st, i, 1) else {
                    return self.fast(st, None);
                };
                let (ptr, len, shared) = self.list_of(loc, 0);
                self.guard_keep(shared, keep, 3);
                let out = self.b.ins().icmp(IntCC::UnsignedGreaterThanOrEqual, n, len);
                self.guard(out);
                let addr = self.kept_addr(ptr, n, keep);
                if keep == Keep::Values {
                    let tag = self.b.ins().load(types::I8, trusted(), addr, 0);
                    self.miss_unless(tag, kind.tag(), 2);
                }
                let v = self.load_kept(addr, keep, kind);
                self.prep_write(st, dst as usize, false);
                self.take(st, i);
                self.write(st, dst as usize, kind, v);
                true
            }
            Op::Index2 { dst, x, to } => {
                let [a, si, sk] = self.vc.pairs[x as usize];
                let Some(loc) = self.loc_of(a).filter(|_| a.kind() != TEMP) else {
                    return self.step(st, Some(to));
                };
                let seen = self.meta.elem2.get(loc).copied().unwrap_or(TAG_NONE);
                let kept = self.meta.keep2.get(loc).copied().unwrap_or(TAG_NONE);
                let (true, true, Some(Keep::Values), Some(keep)) = (
                    self.heap_guess(st, loc, 0, TAG_LIST),
                    self.meta.elem.get(loc) == Some(&TAG_LIST)
                        && !self.meta.guesses.contains_key(&(self.pc << 8 | 3)),
                    self.keep_guess(5, self.meta.keep.get(loc).copied().unwrap_or(TAG_NONE)),
                    self.keep_guess(6, kept),
                ) else {
                    return self.step(st, Some(to));
                };
                let Some(kind) = self.kept_kind(keep, 4, seen) else {
                    return self.step(st, Some(to));
                };
                let (Read::Val(Ty::I, i), Read::Val(Ty::I, k)) =
                    (self.read(st, si, 1), self.read(st, sk, 2))
                else {
                    return self.step(st, Some(to));
                };
                let (rows, nrows, outer) = self.list_of(loc, 0);
                self.guard_keep(outer, Keep::Values, 5);
                let out = self
                    .b
                    .ins()
                    .icmp(IntCC::UnsignedGreaterThanOrEqual, i, nrows);
                self.guard(out);
                let row = self.item_addr(rows, i);
                let tag = self.b.ins().load(types::I8, trusted(), row, 0);
                self.miss_unless(tag, TAG_LIST, 3);
                let shared = self
                    .b
                    .ins()
                    .load(types::I64, trusted(), row, PAYLOAD);
                let (items, len, _) = self.list_at(shared);
                self.guard_keep(shared, keep, 6);
                let out = self.b.ins().icmp(IntCC::UnsignedGreaterThanOrEqual, k, len);
                self.guard(out);
                let addr = self.kept_addr(items, k, keep);
                if keep == Keep::Values {
                    let tag = self.b.ins().load(types::I8, trusted(), addr, 0);
                    self.miss_unless(tag, kind.tag(), 4);
                }
                let v = self.load_kept(addr, keep, kind);
                self.take(st, si);
                self.take(st, sk);
                self.prep_write(st, dst as usize, false);
                self.write(st, dst as usize, kind, v);
                let there = self.edge(to, st.clone());
                self.b.ins().jump(there, &[]);
                false
            }
            Op::IndexSet {
                root,
                val,
                idx,
                op: None,
            } => {
                let Some(loc) = self.loc_of(root).filter(|_| root.kind() != TEMP) else {
                    return self.fast(st, None);
                };
                if !self.heap_guess(st, loc, 2, TAG_LIST) {
                    return self.fast(st, None);
                }
                let (Read::Val(tv, v), Read::Val(Ty::I, n)) =
                    (self.read(st, val, 0), self.read(st, idx, 1))
                else {
                    return self.fast(st, None);
                };
                // A list of plain numbers takes a number of its kind in place. One of
                // another kind makes it a list of whole values, which `vm.rs` does; from
                // then on the store is into whole values.
                let kept = self.meta.keep.get(loc).copied().unwrap_or(TAG_NONE);
                let (keep, sure) = match self.keep_guess(3, kept) {
                    // Not a wrong guess: the first such store leaves to `vm.rs`, and the
                    // list keeps whole values afterwards.
                    Some(Keep::Plain(ty)) if ty != tv => (Keep::Values, false),
                    Some(keep) => (keep, true),
                    None => return self.fast(st, None),
                };
                let (ptr, len, shared) = self.list_of(loc, 2);
                if sure {
                    self.guard_keep(shared, keep, 3);
                } else {
                    let kind = self.b.ins().load(
                        types::I8,
                        trusted(),
                        shared,
                        layout().list_kind,
                    );
                    let plain = self
                        .b
                        .ins()
                        .icmp_imm_s(IntCC::NotEqual, kind, KEEP_VALUES as i64);
                    self.guard(plain);
                }
                self.guard_unshared(shared);
                let out = self.b.ins().icmp(IntCC::UnsignedGreaterThanOrEqual, n, len);
                self.guard(out);
                let addr = self.kept_addr(ptr, n, keep);
                match keep {
                    Keep::Values => {
                        let old = self.b.ins().load(types::I8, trusted(), addr, 0);
                        let owns =
                            self.b
                                .ins()
                                .icmp_imm_s(IntCC::UnsignedGreaterThan, old, TAG_UNIT as i64);
                        self.guard(owns);
                        self.store_item(addr, tv, v, true);
                    }
                    Keep::Plain(Ty::B) => {
                        self.b.ins().istore8(trusted(), v, addr, 0);
                    }
                    Keep::Plain(_) => {
                        self.b.ins().store(trusted(), v, addr, 0);
                    }
                }
                self.take(st, val);
                self.take(st, idx);
                true
            }
            Op::IndexSet {
                root,
                val,
                idx,
                op: Some(cop),
            } => {
                // `xs[i] op= n` on a list of plain Ints or Floats, as `number_to` does it.
                let Some(loc) = self.loc_of(root).filter(|_| root.kind() != TEMP) else {
                    return self.step(st, None);
                };
                let kept = self.meta.keep.get(loc).copied().unwrap_or(TAG_NONE);
                let (true, Some(keep @ Keep::Plain(kind @ (Ty::I | Ty::F)))) = (
                    self.heap_guess(st, loc, 2, TAG_LIST),
                    self.keep_guess(3, kept),
                ) else {
                    return self.step(st, None);
                };
                let (Read::Val(tv, v), Read::Val(Ty::I, n)) =
                    (self.read(st, val, 0), self.read(st, idx, 1))
                else {
                    return self.step(st, None);
                };
                let bop = cop.bin_op();
                let ok = match (kind, tv) {
                    (Ty::I, Ty::I) => true,
                    (Ty::F, Ty::F) | (Ty::F, Ty::I) => bop != BinOp::Rem,
                    _ => false,
                };
                if !ok {
                    return self.step(st, None);
                }
                let (ptr, len, shared) = self.list_of(loc, 2);
                self.guard_keep(shared, keep, 3);
                self.guard_unshared(shared);
                let out = self.b.ins().icmp(IntCC::UnsignedGreaterThanOrEqual, n, len);
                self.guard(out);
                let addr = self.kept_addr(ptr, n, keep);
                let old = self.load_kept(addr, keep, kind);
                let rhs = self.konst(val);
                let (_, res) = self.arith(bop, (kind, old), (tv, v), rhs);
                self.b.ins().store(trusted(), res, addr, 0);
                self.take(st, val);
                self.take(st, idx);
                true
            }
            Op::RowChk { a, i, to } => {
                // The row is there when the guesses hold; a list without it is `vm.rs`'s.
                let Some(loc) = self.loc_of(a).filter(|_| a.kind() != TEMP) else {
                    return self.step(st, Some(to));
                };
                let (true, true, Some(Keep::Values)) = (
                    self.heap_guess(st, loc, 0, TAG_LIST),
                    self.meta.elem.get(loc) == Some(&TAG_LIST)
                        && !self.meta.guesses.contains_key(&(self.pc << 8 | 3)),
                    self.keep_guess(5, self.meta.keep.get(loc).copied().unwrap_or(TAG_NONE)),
                ) else {
                    return self.step(st, Some(to));
                };
                let Read::Val(Ty::I, i) = self.read(st, i, 1) else {
                    return self.step(st, Some(to));
                };
                let (rows, nrows, outer) = self.list_of(loc, 0);
                self.guard_keep(outer, Keep::Values, 5);
                let out = self
                    .b
                    .ins()
                    .icmp(IntCC::UnsignedGreaterThanOrEqual, i, nrows);
                self.guard(out);
                let row = self.item_addr(rows, i);
                let tag = self.b.ins().load(types::I8, trusted(), row, 0);
                self.miss_unless(tag, TAG_LIST, 3);
                true
            }
            Op::IndexSet2 { val, x, op } => {
                // `grid[i][k] = v` and `grid[i][k] op= v` for a number or Bool: a list of
                // lists nobody shares, a row nobody shares, both positions in them.
                let [a, si, sk] = self.vc.pairs[x as usize];
                let Some(loc) = self.loc_of(a).filter(|_| a.kind() != TEMP) else {
                    return self.step(st, None);
                };
                let kept = self.meta.keep2.get(loc).copied().unwrap_or(TAG_NONE);
                let (true, true, Some(Keep::Values), Some(keep)) = (
                    self.heap_guess(st, loc, 0, TAG_LIST),
                    self.meta.elem.get(loc) == Some(&TAG_LIST)
                        && !self.meta.guesses.contains_key(&(self.pc << 8 | 3)),
                    self.keep_guess(5, self.meta.keep.get(loc).copied().unwrap_or(TAG_NONE)),
                    self.keep_guess(6, kept),
                ) else {
                    return self.step(st, None);
                };
                let (Read::Val(tv, v), Read::Val(Ty::I, i), Read::Val(Ty::I, k)) = (
                    self.read(st, val, 7),
                    self.read(st, si, 1),
                    self.read(st, sk, 2),
                ) else {
                    return self.step(st, None);
                };
                let bop = op.map(|cop| cop.bin_op());
                let ok = match (keep, bop) {
                    (Keep::Plain(kind), None) => kind == tv,
                    (Keep::Values, None) => tv.typed(),
                    (Keep::Plain(Ty::I), Some(_)) => tv == Ty::I,
                    (Keep::Plain(Ty::F), Some(bop)) => {
                        matches!(tv, Ty::F | Ty::I) && bop != BinOp::Rem
                    }
                    _ => false,
                };
                if !ok {
                    return self.step(st, None);
                }
                let (rows, nrows, outer) = self.list_of(loc, 0);
                self.guard_keep(outer, Keep::Values, 5);
                self.guard_unshared(outer);
                let out = self
                    .b
                    .ins()
                    .icmp(IntCC::UnsignedGreaterThanOrEqual, i, nrows);
                self.guard(out);
                let row = self.item_addr(rows, i);
                let tag = self.b.ins().load(types::I8, trusted(), row, 0);
                self.miss_unless(tag, TAG_LIST, 3);
                let shared = self
                    .b
                    .ins()
                    .load(types::I64, trusted(), row, PAYLOAD);
                let (items, len, _) = self.list_at(shared);
                self.guard_keep(shared, keep, 6);
                self.guard_unshared(shared);
                let out = self.b.ins().icmp(IntCC::UnsignedGreaterThanOrEqual, k, len);
                self.guard(out);
                let addr = self.kept_addr(items, k, keep);
                match (keep, bop) {
                    (Keep::Values, _) => {
                        let old = self.b.ins().load(types::I8, trusted(), addr, 0);
                        let owns =
                            self.b
                                .ins()
                                .icmp_imm_s(IntCC::UnsignedGreaterThan, old, TAG_UNIT as i64);
                        self.guard(owns);
                        self.store_item(addr, tv, v, true);
                    }
                    (Keep::Plain(kind), Some(bop)) => {
                        let old = self.load_kept(addr, keep, kind);
                        let rhs = self.konst(val);
                        let (_, res) = self.arith(bop, (kind, old), (tv, v), rhs);
                        self.b.ins().store(trusted(), res, addr, 0);
                    }
                    (Keep::Plain(Ty::B), None) => {
                        self.b.ins().istore8(trusted(), v, addr, 0);
                    }
                    (Keep::Plain(_), None) => {
                        self.b.ins().store(trusted(), v, addr, 0);
                    }
                }
                self.take(st, val);
                self.take(st, si);
                self.take(st, sk);
                true
            }
            Op::Push { root, val, .. } => {
                let Some(loc) = self.loc_of(root).filter(|_| root.kind() != TEMP) else {
                    return self.fast(st, None);
                };
                self.push_to(st, loc, val)
            }
            // A comprehension's item goes into the list it builds as `push` puts it there.
            Op::CompPush { base, t } => self.push_to(st, base as usize + 2, Src::temp(t)),
            Op::Len { dst, a, .. } => {
                let Some(loc) = self.loc_of(a).filter(|_| a.kind() != TEMP) else {
                    return self.fast(st, None);
                };
                if !self.heap_guess(st, loc, 0, TAG_LIST) {
                    return self.fast(st, None);
                }
                // With a secret about, the long way decides what a length may show.
                let interp =
                    self.b
                        .ins()
                        .load(types::I64, trusted(), self.ctx, CTX_INTERP);
                let seen = self.b.ins().load(
                    types::I8,
                    trusted(),
                    interp,
                    INTERP_SECRETS as i32,
                );
                self.guard(seen);
                let (_, len, _) = self.list_of(loc, 0);
                self.prep_write(st, dst as usize, false);
                self.write(st, dst as usize, Ty::I, len);
                true
            }
            Op::ForInNext { base, var, exit } => self.for_in(st, base as usize, var, exit, false),
            Op::ForInMore { base, var, body } => self.for_in(st, base as usize, var, body, true),
            Op::ChkG { id } => {
                let Some(g) = self.gloc(id) else {
                    return self.step(st, None);
                };
                if st.ty[g] == Ty::Unk {
                    let tag = self.tag_of(g);
                    let none = self
                        .b
                        .ins()
                        .icmp_imm_s(IntCC::Equal, tag, layout().none_tag as i64);
                    self.guard(none);
                }
                true
            }
            Op::Neg { dst, a } => {
                let v = match self.read(st, a, 0) {
                    Read::Val(Ty::I, v) => {
                        let min = self.b.ins().icmp_imm_s(IntCC::Equal, v, i64::MIN);
                        self.guard(min);
                        (Ty::I, self.b.ins().ineg(v))
                    }
                    Read::Val(Ty::F, v) => (Ty::F, self.b.ins().fneg(v)),
                    _ => return self.step(st, None),
                };
                self.prep_write(st, dst as usize, false);
                self.take(st, a);
                self.write(st, dst as usize, v.0, v.1);
                true
            }
            Op::Not { dst, a } => {
                let Read::Val(Ty::B, v) = self.read(st, a, 0) else {
                    return self.step(st, None);
                };
                let v = self.b.ins().bxor_imm_s(v, 1);
                self.prep_write(st, dst as usize, false);
                self.take(st, a);
                self.write(st, dst as usize, Ty::B, v);
                true
            }
            Op::Truth { dst, a } => {
                let v = match self.read(st, a, 0) {
                    Read::Val(Ty::B, v) => v,
                    Read::Val(Ty::I, v) => {
                        let set = self.b.ins().icmp_imm_s(IntCC::NotEqual, v, 0);
                        self.b.ins().uextend(types::I64, set)
                    }
                    _ => return self.step(st, None),
                };
                self.prep_write(st, dst as usize, false);
                self.take(st, a);
                self.write(st, dst as usize, Ty::B, v);
                true
            }
            Op::Field { dst, a, name } if a.kind() == LOCAL && self.nested_field(st, dst, a, name) => {
                true
            }
            Op::Field { dst, a, name } if a.kind() == LOCAL => {
                let loc = a.at();
                // A field that holds no number, or of an object whose shape was not seen:
                // read by `vm.rs`'s fast case, with no hand-over (docs/DESIGN_V189.md).
                let Some((at, seen, vals)) = self.record_of(st, loc, name) else {
                    return self.fast(st, None);
                };
                let Some(kind) = self.item_guess(2, seen) else {
                    return self.fast(st, None);
                };
                let addr = self
                    .b
                    .ins()
                    .iadd_imm_s(vals, ARC_DATA as i64 + at as i64 * SIZE as i64);
                let tag = self.b.ins().load(types::I8, trusted(), addr, 0);
                self.miss_unless(tag, kind.tag(), 2);
                let v = self.load_item(addr, kind);
                self.prep_write(st, dst as usize, false);
                self.write(st, dst as usize, kind, v);
                true
            }
            Op::Field { a, .. } if a.kind() == TEMP => self.fast(st, None),
            Op::Rec { .. } => self.fast(st, None),
            Op::FieldSet {
                root,
                val,
                name,
                op,
            } if root.kind() == LOCAL => {
                let loc = root.at();
                // A value that is no number, or an object whose shape was not seen: stored
                // by `vm.rs`'s fast case, with no hand-over (docs/DESIGN_V189.md).
                let Read::Val(tv, v) = self.read(st, val, 3) else {
                    return if op.is_none() { self.fast(st, None) } else { self.step(st, None) };
                };
                let Some((at, seen, vals)) = self.record_of(st, loc, name) else {
                    return if op.is_none() { self.fast(st, None) } else { self.step(st, None) };
                };
                let addr = self
                    .b
                    .ins()
                    .iadd_imm_s(vals, ARC_DATA as i64 + at as i64 * SIZE as i64);
                match op {
                    None => {
                        self.guard_unshared(vals);
                        let old = self.b.ins().load(types::I8, trusted(), addr, 0);
                        let owns =
                            self.b
                                .ins()
                                .icmp_imm_s(IntCC::UnsignedGreaterThan, old, TAG_UNIT as i64);
                        self.guard(owns);
                        self.store_item(addr, tv, v, true);
                    }
                    Some(cop) => {
                        let bop = cop.bin_op();
                        let kind = self.item_guess(2, seen);
                        let ok = match (kind, tv) {
                            (Some(Ty::I), Ty::I) => true,
                            (Some(Ty::F), Ty::F | Ty::I) => bop != BinOp::Rem,
                            _ => false,
                        };
                        let (true, Some(kind)) = (ok, kind) else {
                            return self.step(st, None);
                        };
                        self.guard_unshared(vals);
                        let tag = self.b.ins().load(types::I8, trusted(), addr, 0);
                        self.miss_unless(tag, kind.tag(), 2);
                        let cur = self.load_item(addr, kind);
                        let (ty, r) = self.arith(bop, (kind, cur), (tv, v), self.konst(val));
                        self.store_item(addr, ty, r, false);
                    }
                }
                self.take(st, val);
                true
            }
            Op::StrNew { .. } | Op::StrAdd { .. } => self.fast(st, None),
            Op::DepthChk { .. } => {
                // As `vm.rs` decides; the error itself is the instruction list's.
                let depth = self.b.ins().band_imm_s(self.dn, 0xffff_ffff);
                let deep = self.b.ins().icmp_imm_s(
                    IntCC::UnsignedGreaterThanOrEqual,
                    depth,
                    crate::limits::MAX_CALL_DEPTH as i64 - 1,
                );
                self.guard(deep);
                true
            }
            Op::CallB { x, .. } if self.vc.bcalls[x as usize].2 != crate::vm::QUICK_NONE_PUB => {
                self.fast(st, None)
            }
            Op::CallVal { x, base, dst } => self.call_val(st, x, base as usize, dst as usize),
            Op::MapBump { to, .. } | Op::SdPush { to, .. } => self.fast(st, Some(to)),
            Op::CompSplit { t, a, b } => self.comp_split(st, t as usize, a as usize, b as usize),
            Op::CompKey { base, t, x } => self.comp_key(st, base as usize, t as usize, x as usize),
            Op::Meth { .. }
            | Op::CompPut { .. }
            | Op::ListNew { .. }
            | Op::MapNew { .. }
            | Op::MutM { .. }
            | Op::PushAt { .. }
            | Op::PushField { .. }
            | Op::IndexSetField { op: None, .. } => self.fast(st, None),
            Op::CompNext { base, var, exit } => self.comp_next(st, base, var, exit, false),
            Op::CompMore { base, var, body } => self.comp_next(st, base, var, body, true),
            Op::CompPrep { base, range, .. } => {
                let on = self.step(st, None);
                if range {
                    // Over a range the next number and the end are whole numbers.
                    st.hint[base as usize] = Ty::I;
                    st.hint[base as usize + 1] = Ty::I;
                }
                on
            }
            _ => {
                let (alt, falls) = flow_of(&op);
                debug_assert!(falls);
                self.step(st, alt)
            }
        }
    }

    /// `for var in items`: the next item, when it is a number or a Bool. `more` is the end
    /// of a pass (on to `to`, the body, when there is an item), else the start of the loop
    /// (on to `to`, the exit, when there is none).
    fn for_in(&mut self, st: &mut St, b: usize, var: u32, to: u32, more: bool) -> bool {
        // A loop the run had not reached when the list was compiled (its place held no list
        // then, or something else): its fast case, which takes the items of any list. (A
        // compilation again for it costs more than most such loops gain.)
        if self.meta.tags.get(b).is_none_or(|tag| *tag != TAG_LIST) {
            return self.fast(st, Some(to));
        }
        let seen = self.meta.elem.get(b).copied().unwrap_or(TAG_NONE);
        let kept = self.meta.keep.get(b).copied().unwrap_or(TAG_NONE);
        let (true, Some(keep)) = (
            self.heap_guess(st, b, 0, TAG_LIST),
            self.keep_guess(3, kept),
        ) else {
            return self.fast(st, Some(to));
        };
        let Some(kind) = self.kept_kind(keep, 2, seen) else {
            return self.fast(st, Some(to));
        };
        let Read::Val(Ty::I, at) = self.read_loc(st, b + 1, 1) else {
            return self.fast(st, Some(to));
        };
        let (ptr, len, shared) = self.list_of(b, 0);
        self.guard_keep(shared, keep, 3);
        let has = self.b.ins().icmp(IntCC::UnsignedLessThan, at, len);
        let on = if more {
            let found = self.b.create_block();
            let on = self.b.create_block();
            self.b.ins().brif(has, found, &[], on, &[]);
            self.b.switch_to_block(found);
            Some(on)
        } else {
            self.branch(st, has, false, to);
            None
        };
        let limit = crate::limits::MAX_LOOP_ITERATIONS as i64;
        let full = self
            .b
            .ins()
            .icmp_imm_s(IntCC::SignedGreaterThanOrEqual, at, limit);
        self.guard(full);
        let addr = self.kept_addr(ptr, at, keep);
        if keep == Keep::Values {
            let tag = self.b.ins().load(types::I8, trusted(), addr, 0);
            self.miss_unless(tag, kind.tag(), 2);
        }
        let v = self.load_kept(addr, keep, kind);
        let mut found = st.clone();
        self.prep_write(&mut found, var as usize, false);
        self.write(&mut found, var as usize, kind, v);
        let next = self.b.ins().iadd_imm_s(at, 1);
        self.write(&mut found, b + 1, Ty::I, next);
        match on {
            Some(on) => {
                let there = self.edge(to, found);
                self.b.ins().jump(there, &[]);
                self.b.switch_to_block(on);
            }
            None => *st = found,
        }
        true
    }

    /// The end of the body with a value (`None`: with nothing). For `vm.rs` the list goes
    /// on at this very instruction. For machine code that called the function, the value
    /// is handed over when it is a number, a Bool or nothing, and the frame is emptied.
    /// A return of a value that is no number or Bool: a call from machine code is handed
    /// the value itself ([`ahs_ret_whole`]); entered from the list, the list returns.
    fn ret_whole(&mut self, st: &mut St, src: Src) -> bool {
        let called = self.b.create_block();
        let entered = self.b.create_block();
        let mode = self.b.use_var(self.mode);
        self.b.ins().brif(mode, called, &[], entered, &[]);
        self.b.switch_to_block(entered);
        self.leave(&mut st.clone());
        self.b.switch_to_block(called);
        self.flush(st);
        let f = self
            .b
            .ins()
            .iconst(types::I64, ahs_ret_whole as *const () as usize as i64);
        let vc = self
            .b
            .ins()
            .iconst(types::I64, self.vc as *const VmCode as usize as i64);
        let at = self.b.ins().iconst(types::I64, src.at() as i64);
        let call = self.b.ins().call_indirect(
            self.step_sig,
            f,
            &[self.ctx, vc, self.slots, self.info, at, self.dn],
        );
        let out = self.b.inst_results(call)[0];
        self.b.ins().return_(&[out]);
        false
    }

    fn ret(&mut self, st: &mut St, src: Option<Src>) -> bool {
        let val = match src {
            Some(src) => self.read(st, src, 0),
            None => Read::Unit,
        };
        let (ty, v) = match val {
            Read::Val(ty, v) => (ty, Some(v)),
            Read::Unit => (Ty::U, None),
            Read::No => {
                self.ret_now = Some(Ty::Unk);
                return match src {
                    Some(src)
                        if matches!(src.kind(), LOCAL | TEMP) && self.lent_place().is_none() =>
                    {
                        self.ret_whole(st, src)
                    }
                    _ => self.leave(st),
                };
            }
        };
        self.ret_now = Some(match self.ret_now {
            Some(old) if old != ty => Ty::Unk,
            _ => ty,
        });
        let called = self.b.create_block();
        let entered = self.b.create_block();
        let mode = self.b.use_var(self.mode);
        self.b.ins().brif(mode, called, &[], entered, &[]);
        self.b.switch_to_block(entered);
        self.leave(&mut st.clone());
        self.b.switch_to_block(called);
        let tag = self.b.ins().iconst(types::I64, ty.tag() as i64);
        self.b
            .ins()
            .store(trusted(), tag, self.ctx, CTX_RET_TAG);
        if let Some(v) = v {
            self.b
                .ins()
                .store(trusted(), v, self.ctx, CTX_RET_VAL);
        }
        match self.lent_place() {
            Some(lent) => {
                // A lending caller takes the item back from the parameter's place.
                let (kept, plain, tail) = (
                    self.b.create_block(),
                    self.b.create_block(),
                    self.b.create_block(),
                );
                let mode = self.b.use_var(self.mode);
                let lending = self.b.ins().icmp_imm_s(IntCC::Equal, mode, MODE_LENT);
                self.b.ins().brif(lending, kept, &[], plain, &[]);
                self.b.switch_to_block(kept);
                self.empty_frame(st, Some(lent));
                self.b.ins().jump(tail, &[]);
                self.b.switch_to_block(plain);
                self.empty_frame(st, None);
                self.b.ins().jump(tail, &[]);
                self.b.switch_to_block(tail);
            }
            None => self.empty_frame(st, None),
        }
        for loc in self.nframe..self.nloc {
            self.flush_loc(st, loc);
        }
        let done = self
            .b
            .ins()
            .iconst(types::I64, (K_RET << KIND_SHIFT) as i64);
        self.b.ins().return_(&[done]);
        false
    }

    /// Empties the frame at the end of a called body; the place `keep` keeps what it holds.
    fn empty_frame(&mut self, st: &St, keep: Option<usize>) {
        let unknown = (0..self.nframe).any(|loc| Some(loc) != keep && st.ty[loc] == Ty::Unk);
        if unknown {
            let f = self
                .b
                .ins()
                .iconst(types::I64, ahs_clear as *const () as usize as i64);
            let ranges = match keep {
                Some(keep) => [(0, keep), (keep + 1, self.nframe)],
                None => [(0, self.nframe), (0, 0)],
            };
            for (lo, hi) in ranges {
                if lo < hi {
                    let from = self.b.ins().iconst(types::I64, lo as i64);
                    let to = self.b.ins().iconst(types::I64, hi as i64);
                    self.b
                        .ins()
                        .call_indirect(self.clear_sig, f, &[self.slots, from, to]);
                }
            }
        } else {
            for loc in 0..self.nframe {
                if Some(loc) != keep && !(st.ty[loc] == Ty::U && st.phys[loc] == Phys::UnitMem) {
                    self.store_tag(loc, TAG_UNIT);
                }
            }
        }
        if let Some(keep) = keep {
            self.flush_loc(st, keep);
        }
    }

    /// The place of this function's lent parameter, when a lending call can be made
    /// straight into its machine code: it has one lent parameter and never gives it a new
    /// value (see `lent_back` in `vm.rs`).
    fn lent_place(&self) -> Option<usize> {
        let fc = self.code.fns.get((self.vc.unit as usize).checked_sub(1)?)?;
        lent_place_of(fc)
    }

    /// For the lending call `lends[x]`: the place its item has in the called frame, when
    /// machine code may make the call itself, as [`Self::call_move`] does.
    fn lend_direct(&self, x: u32) -> Option<usize> {
        let lend = self.vc.lends.get(x as usize)?;
        if lend.whole {
            return None;
        }
        let fc = self.code.fns.get(lend.f as usize)?;
        fc.vm.as_ref()?;
        let place = lent_place_of(fc)?;
        if place + 1 != lend.argc as usize || fc.nparams != lend.argc as usize {
            return None;
        }
        // `vm.rs` makes the call in its own loop only for a caller that may use what the
        // function uses.
        let caller = match (self.vc.unit as usize).checked_sub(1) {
            Some(f) => &self.code.fns.get(f)?.info,
            // SAFETY: the body's own `UnitInfo`, noted by `Meta::root` for the compilation
            // that is running; the generated code tests that it runs with the same one.
            None => unsafe { (self.meta.info as *const UnitInfo).as_ref()? },
        };
        if caller.fn_name.is_some() && !fc.info.caps.missing_from(caller.caps).is_pure() {
            return None;
        }
        // The index is read again after the call: nothing the call can change.
        if lend.idx.kind() == GLOBAL {
            return None;
        }
        match lend.root {
            VarRef::Local(_) => {}
            VarRef::Global(id) => {
                self.gloc(id)?;
            }
            VarRef::Ovr(_) => return None,
        }
        Some(place)
    }

    /// A lending call (`Op::CallMove`): the item `root[idx]` of a list moves into the last
    /// argument, the function runs as machine code, and the item moves back. The plain
    /// case only: an unshared list, a position it has, and a function with machine code
    /// that returns; `vm.rs` or [`ahs_lend_exit`] does every other case.
    fn call_move(&mut self, st: &mut St, x: u32, base: usize, dst: usize) -> bool {
        if self.vc.lends.get(x as usize).is_some_and(|lend| lend.whole) {
            return self.call_move_whole(st, x, base, dst);
        }
        let Some(place) = self.lend_direct(x) else {
            return self.step(st, None);
        };
        let lend = &self.vc.lends[x as usize];
        let (f, rel, idx_src) = (lend.f, lend.rel, lend.idx);
        let root = match lend.root {
            VarRef::Local(slot) => Some(slot as usize),
            VarRef::Global(id) => self.gloc(id),
            VarRef::Ovr(_) => None,
        };
        let fc = &self.code.fns[f as usize];
        let (Some(root), Some(list)) = (root, &fc.vm) else {
            return self.step(st, None);
        };
        // An item moves out of whole values only; `vm.rs` turns a list of plain numbers
        // into one first.
        let kept = self.meta.keep.get(root).copied().unwrap_or(TAG_NONE);
        if !self.heap_guess(st, root, 0, TAG_LIST) || self.keep_guess(3, kept) != Some(Keep::Values)
        {
            return self.step(st, None);
        }
        let Read::Val(Ty::I, idx) = self.read(st, idx_src, 1) else {
            return self.step(st, None);
        };
        let last = base + place;
        if self.vc.unit == 0 {
            // The caller `Self::lend_direct` asked about.
            let other = self
                .b
                .ins()
                .icmp_imm_s(IntCC::NotEqual, self.info, self.meta.info as i64);
            self.guard(other);
        }
        // The answer and the item are stored over what their places hold, which must be
        // nothing to free.
        for loc in [dst, last] {
            if st.ty[loc] == Ty::Unk {
                let tag = self.tag_of(loc);
                let owns = self
                    .b
                    .ins()
                    .icmp_imm_s(IntCC::UnsignedGreaterThan, tag, TAG_UNIT as i64);
                self.guard(owns);
            }
        }
        let (ptr, len, shared) = self.list_of(root, 0);
        self.guard_keep(shared, Keep::Values, 3);
        self.guard_unshared(shared);
        let outside = self
            .b
            .ins()
            .icmp(IntCC::UnsignedGreaterThanOrEqual, idx, len);
        self.guard(outside);
        self.flush(st);
        // As `vm.rs` decides: room for one more call, for the nesting of the called body
        // and for its frame.
        let depth = self.b.ins().band_imm_s(self.dn, 0xffff_ffff);
        let deep = self.b.ins().icmp_imm_s(
            IntCC::UnsignedGreaterThanOrEqual,
            depth,
            crate::limits::MAX_CALL_DEPTH as i64 - 1,
        );
        let nest = self.b.ins().ushr_imm_s(self.dn, 32);
        let nested = self.b.ins().icmp_imm_s(
            IntCC::UnsignedGreaterThanOrEqual,
            nest,
            crate::limits::MAX_EVAL_DEPTH as i64 - rel as i64 - list.dmax as i64,
        );
        let end = self
            .b
            .ins()
            .load(types::I64, trusted(), self.ctx, CTX_SLOTS_END);
        let frame = self.b.ins().iadd_imm_s(self.slots, base as i64 * SIZE as i64);
        let room = self.b.ins().isub(end, frame);
        let tight =
            self.b
                .ins()
                .icmp_imm_s(IntCC::SignedLessThan, room, list.frame as i64 * SIZE as i64);
        let cell = self.b.ins().iconst(
            types::I64,
            &list.jit.call0 as *const std::sync::atomic::AtomicUsize as usize as i64,
        );
        let func = self.b.ins().load(types::I64, trusted(), cell, 0);
        let none = self.b.ins().icmp_imm_s(IntCC::Equal, func, 0);
        let slow = self.b.ins().bor(deep, nested);
        let slow = self.b.ins().bor(slow, tight);
        let slow = self.b.ins().bor(slow, none);
        let (direct, through, after, fix) = (
            self.b.create_block(),
            self.b.create_block(),
            self.b.create_block(),
            self.b.create_block(),
        );
        self.b.set_cold_block(fix);
        self.b.set_cold_block(through);
        let fix_out = self.b.append_block_param(fix, types::I64);
        let vc = self
            .b
            .ins()
            .iconst(types::I64, self.vc as *const VmCode as usize as i64);
        let pc = self.b.ins().iconst(types::I64, self.pc as i64);
        self.b.ins().brif(slow, through, &[], direct, &[]);

        self.b.switch_to_block(direct);
        // The item moves into the last argument and leaves nothing behind.
        let item = self.item_addr(ptr, idx);
        let arg = self.b.ins().iadd_imm_s(self.slots, last as i64 * SIZE as i64);
        self.move_value(item, arg);
        let info = self
            .b
            .ins()
            .iconst(types::I64, &fc.info as *const UnitInfo as usize as i64);
        let entry = self.b.ins().iconst(types::I64, ENTRY_LENT as i64);
        let dn = self.b.ins().iadd_imm_s(self.dn, 1 + ((rel as i64) << 32));
        let call =
            self.b
                .ins()
                .call_indirect(self.self_sig, func, &[self.ctx, frame, info, entry, dn]);
        let out = self.b.inst_results(call)[0];
        let returned = self.b.create_block();
        let plain = self
            .b
            .ins()
            .icmp_imm_s(IntCC::Equal, out, (K_RET << KIND_SHIFT) as i64);
        self.b.ins().brif(plain, returned, &[], fix, &[out.into()]);

        self.b.switch_to_block(returned);
        // The item goes back in place when the list is still one that is changed in
        // place and has the position; the call may have changed what the name holds.
        let sp = self
            .b
            .ins()
            .load(types::I64, trusted(), self.ctx, CTX_SCRIPT);
        self.b.def_var(self.sp, sp);
        let done = self
            .b
            .ins()
            .iconst(types::I64, (K_RET << KIND_SHIFT) as i64);
        let tag = self.tag_of(root);
        let is_list = self.b.ins().icmp_imm_s(IntCC::Equal, tag, TAG_LIST as i64);
        let next = self.b.create_block();
        self.b.ins().brif(is_list, next, &[], fix, &[done.into()]);
        self.b.switch_to_block(next);
        let (rbase, roff) = self.addr(root);
        let shared = self
            .b
            .ins()
            .load(types::I64, trusted(), rbase, roff + PAYLOAD);
        let strong = self
            .b
            .ins()
            .load(types::I64, trusted(), shared, 0);
        let weak = self
            .b
            .ins()
            .load(types::I64, trusted(), shared, 8);
        let both = self.b.ins().band(strong, weak);
        let any = self.b.ins().bor(strong, weak);
        let one = self.b.ins().icmp_imm_s(IntCC::Equal, both, 1);
        let only = self.b.ins().icmp_imm_s(IntCC::Equal, any, 1);
        let unshared = self.b.ins().band(one, only);
        let kind = self
            .b
            .ins()
            .load(types::I8, trusted(), shared, layout().list_kind);
        let values = self
            .b
            .ins()
            .icmp_imm_s(IntCC::Equal, kind, KEEP_VALUES as i64);
        let unshared = self.b.ins().band(unshared, values);
        let next = self.b.create_block();
        self.b.ins().brif(unshared, next, &[], fix, &[done.into()]);
        self.b.switch_to_block(next);
        let (ptr, len, _) = self.list_at(shared);
        let inside = self.b.ins().icmp(IntCC::UnsignedLessThan, idx, len);
        let next = self.b.create_block();
        self.b.ins().brif(inside, next, &[], fix, &[done.into()]);
        self.b.switch_to_block(next);
        let item = self.item_addr(ptr, idx);
        let held = self.b.ins().load(types::I8, trusted(), item, 0);
        let free = self
            .b
            .ins()
            .icmp_imm_s(IntCC::UnsignedLessThanOrEqual, held, TAG_UNIT as i64);
        let next = self.b.create_block();
        self.b.ins().brif(free, next, &[], fix, &[done.into()]);
        self.b.switch_to_block(next);
        self.move_value(arg, item);
        // The answer goes into its place as a whole `Value`, as in `Self::call`.
        let tag = self
            .b
            .ins()
            .load(types::I64, trusted(), self.ctx, CTX_RET_TAG);
        let val = self
            .b
            .ins()
            .load(types::I64, trusted(), self.ctx, CTX_RET_VAL);
        let (dbase, doff) = self.addr(dst);
        self.b.ins().istore8(trusted(), tag, dbase, doff);
        self.b
            .ins()
            .istore8(trusted(), val, dbase, doff + 1);
        self.b
            .ins()
            .store(trusted(), val, dbase, doff + PAYLOAD);
        self.b.ins().jump(after, &[]);

        self.b.switch_to_block(fix);
        let f = self
            .b
            .ins()
            .iconst(types::I64, ahs_lend_exit as *const () as usize as i64);
        let call = self.b.ins().call_indirect(
            self.step_sig,
            f,
            &[self.ctx, fix_out, vc, self.slots, pc, self.dn],
        );
        let at = self.b.inst_results(call)[0];
        let away = self.b.create_block();
        let on = self.b.ins().icmp_imm_s(IntCC::Equal, at, self.pc as i64 + 1);
        self.b.ins().brif(on, after, &[], away, &[]);
        self.b.switch_to_block(away);
        self.b.ins().return_(&[at]);

        self.b.switch_to_block(through);
        let step = self
            .b
            .ins()
            .iconst(types::I64, ahs_step as *const () as usize as i64);
        let range = self
            .b
            .ins()
            .iconst(types::I64, self.pc as i64 | (self.pc as i64 + 1) << 32);
        let call = self.b.ins().call_indirect(
            self.step_sig,
            step,
            &[self.ctx, vc, self.slots, self.info, range, self.dn],
        );
        let at = self.b.inst_results(call)[0];
        let away = self.b.create_block();
        let on = self.b.ins().icmp_imm_s(IntCC::Equal, at, self.pc as i64 + 1);
        self.b.ins().brif(on, after, &[], away, &[]);
        self.b.switch_to_block(away);
        self.b.ins().return_(&[at]);

        self.b.switch_to_block(after);
        let sp = self
            .b
            .ins()
            .load(types::I64, trusted(), self.ctx, CTX_SCRIPT);
        self.b.def_var(self.sp, sp);
        // As after `Self::call`; the index, when it was a temporary, is read and empty.
        self.take(st, idx_src);
        for loc in 0..self.nloc {
            if loc == dst {
                st.ty[loc] = Ty::Unk;
                st.phys[loc] = Phys::Sync;
                st.hint[loc] = Ty::Unk;
            } else if loc >= self.nframe {
                if st.ty[loc].typed() {
                    st.hint[loc] = st.ty[loc];
                }
                st.ty[loc] = Ty::Unk;
                st.phys[loc] = Phys::Sync;
            } else if loc >= base {
                if st.ty[loc].typed() {
                    st.hint[loc] = st.ty[loc];
                }
                st.ty[loc] = Ty::U;
                st.phys[loc] = Phys::UnitMem;
            }
        }
        true
    }

    /// Moves the `Value` at `from` to `to` (which holds nothing to free); `from` is empty
    /// afterwards.
    /// A method call that lends a whole record, list or map held by a name
    /// (`acc.deposit(5)`, a lend with `whole`): the value moves into the parameter, the
    /// function runs as machine code entered for a lending call (it leaves the parameter
    /// in place), and the value moves back. Any other end goes to [`ahs_lend_exit`].
    fn call_move_whole(&mut self, st: &mut St, x: u32, base: usize, dst: usize) -> bool {
        let lend = &self.vc.lends[x as usize];
        let (f, rel, pos) = (lend.f, lend.rel, lend.pos as usize);
        let root = match lend.root {
            VarRef::Local(slot) => Some(slot as usize),
            VarRef::Global(id) => self.gloc(id),
            VarRef::Ovr(_) => None,
        };
        let fc = &self.code.fns[f as usize];
        let (Some(root), Some(list)) = (root, &fc.vm) else {
            return self.step(st, None);
        };
        if lent_place_of(fc) != Some(pos) || st.ty[root] != Ty::Unk {
            return self.step(st, None);
        }
        let caller = match (self.vc.unit as usize).checked_sub(1) {
            Some(at) => match self.code.fns.get(at) {
                Some(fc) => Some(&fc.info),
                None => return self.step(st, None),
            },
            None => None,
        };
        if let Some(caller) = caller {
            if caller.fn_name.is_some() && !fc.info.caps.missing_from(caller.caps).is_pure() {
                return self.step(st, None);
            }
        } else {
            // The script body: as `call_move` does, the generated code tests that it runs
            // with the `UnitInfo` it was made for.
            // SAFETY: the body's own `UnitInfo`, noted by `Meta::root` for the compilation
            // that is running.
            let Some(caller) = (unsafe { (self.meta.info as *const UnitInfo).as_ref() }) else {
                return self.step(st, None);
            };
            if caller.fn_name.is_some() && !fc.info.caps.missing_from(caller.caps).is_pure() {
                return self.step(st, None);
            }
            let other = self
                .b
                .ins()
                .icmp_imm_s(IntCC::NotEqual, self.info, self.meta.info as i64);
            self.guard(other);
        }
        let last = base + pos;
        for loc in [dst, last] {
            if st.ty[loc] == Ty::Unk {
                let tag = self.tag_of(loc);
                let owns = self
                    .b
                    .ins()
                    .icmp_imm_s(IntCC::UnsignedGreaterThan, tag, TAG_UNIT as i64);
                self.guard(owns);
            }
        }
        // A record, list or map; anything else is `vm.rs`'s to decide.
        let tag = self.tag_of(root);
        let low = self
            .b
            .ins()
            .icmp_imm_s(IntCC::UnsignedLessThan, tag, TAG_LIST as i64);
        let high = self
            .b
            .ins()
            .icmp_imm_s(IntCC::UnsignedGreaterThan, tag, TAG_MODEL as i64);
        let other = self.b.ins().bor(low, high);
        self.guard(other);
        self.flush(st);
        let depth = self.b.ins().band_imm_s(self.dn, 0xffff_ffff);
        let deep = self.b.ins().icmp_imm_s(
            IntCC::UnsignedGreaterThanOrEqual,
            depth,
            crate::limits::MAX_CALL_DEPTH as i64 - 1,
        );
        let nest = self.b.ins().ushr_imm_s(self.dn, 32);
        let nested = self.b.ins().icmp_imm_s(
            IntCC::UnsignedGreaterThanOrEqual,
            nest,
            crate::limits::MAX_EVAL_DEPTH as i64 - rel as i64 - list.dmax as i64,
        );
        let end = self
            .b
            .ins()
            .load(types::I64, trusted(), self.ctx, CTX_SLOTS_END);
        let frame = self.b.ins().iadd_imm_s(self.slots, base as i64 * SIZE as i64);
        let room = self.b.ins().isub(end, frame);
        let tight =
            self.b
                .ins()
                .icmp_imm_s(IntCC::SignedLessThan, room, list.frame as i64 * SIZE as i64);
        let cell = self.b.ins().iconst(
            types::I64,
            &list.jit.call0 as *const std::sync::atomic::AtomicUsize as usize as i64,
        );
        let func = self.b.ins().load(types::I64, trusted(), cell, 0);
        let none = self.b.ins().icmp_imm_s(IntCC::Equal, func, 0);
        let slow = self.b.ins().bor(deep, nested);
        let slow = self.b.ins().bor(slow, tight);
        let slow = self.b.ins().bor(slow, none);
        let (direct, through, after, fix) = (
            self.b.create_block(),
            self.b.create_block(),
            self.b.create_block(),
            self.b.create_block(),
        );
        self.b.set_cold_block(fix);
        self.b.set_cold_block(through);
        let fix_out = self.b.append_block_param(fix, types::I64);
        let vc = self
            .b
            .ins()
            .iconst(types::I64, self.vc as *const VmCode as usize as i64);
        let pc = self.b.ins().iconst(types::I64, self.pc as i64);
        self.b.ins().brif(slow, through, &[], direct, &[]);

        self.b.switch_to_block(direct);
        let (rbase, roff) = self.addr(root);
        let from = self.b.ins().iadd_imm_s(rbase, roff as i64);
        let arg = self.b.ins().iadd_imm_s(self.slots, last as i64 * SIZE as i64);
        self.move_value(from, arg);
        let info = self
            .b
            .ins()
            .iconst(types::I64, &fc.info as *const UnitInfo as usize as i64);
        let entry = self.b.ins().iconst(types::I64, ENTRY_LENT as i64);
        let dn = self.b.ins().iadd_imm_s(self.dn, 1 + ((rel as i64) << 32));
        let call =
            self.b
                .ins()
                .call_indirect(self.self_sig, func, &[self.ctx, frame, info, entry, dn]);
        let out = self.b.inst_results(call)[0];
        let returned = self.b.create_block();
        let plain = self
            .b
            .ins()
            .icmp_imm_s(IntCC::Equal, out, (K_RET << KIND_SHIFT) as i64);
        self.b.ins().brif(plain, returned, &[], fix, &[out.into()]);

        self.b.switch_to_block(returned);
        // The value goes back when its place still holds nothing to free: the call may have
        // given the name a new value, which `vm.rs` then replaces as it would.
        self.reload_sp();
        let done = self
            .b
            .ins()
            .iconst(types::I64, (K_RET << KIND_SHIFT) as i64);
        let tag = self.tag_of(root);
        let free = self
            .b
            .ins()
            .icmp_imm_s(IntCC::UnsignedLessThanOrEqual, tag, TAG_UNIT as i64);
        let next = self.b.create_block();
        self.b.ins().brif(free, next, &[], fix, &[done.into()]);
        self.b.switch_to_block(next);
        let (rbase, roff) = self.addr(root);
        let to = self.b.ins().iadd_imm_s(rbase, roff as i64);
        self.move_value(arg, to);
        let tag = self
            .b
            .ins()
            .load(types::I64, trusted(), self.ctx, CTX_RET_TAG);
        let val = self
            .b
            .ins()
            .load(types::I64, trusted(), self.ctx, CTX_RET_VAL);
        let (dbase, doff) = self.addr(dst);
        self.b.ins().istore8(trusted(), tag, dbase, doff);
        self.b
            .ins()
            .istore8(trusted(), val, dbase, doff + 1);
        self.b
            .ins()
            .store(trusted(), val, dbase, doff + PAYLOAD);
        self.b.ins().jump(after, &[]);

        self.b.switch_to_block(fix);
        let f = self
            .b
            .ins()
            .iconst(types::I64, ahs_lend_exit as *const () as usize as i64);
        let call = self.b.ins().call_indirect(
            self.step_sig,
            f,
            &[self.ctx, fix_out, vc, self.slots, pc, self.dn],
        );
        let at = self.b.inst_results(call)[0];
        let away = self.b.create_block();
        let on = self.b.ins().icmp_imm_s(IntCC::Equal, at, self.pc as i64 + 1);
        self.b.ins().brif(on, after, &[], away, &[]);
        self.b.switch_to_block(away);
        self.b.ins().return_(&[at]);

        self.b.switch_to_block(through);
        let step = self
            .b
            .ins()
            .iconst(types::I64, ahs_step as *const () as usize as i64);
        let range = self
            .b
            .ins()
            .iconst(types::I64, self.pc as i64 | (self.pc as i64 + 1) << 32);
        let call = self.b.ins().call_indirect(
            self.step_sig,
            step,
            &[self.ctx, vc, self.slots, self.info, range, self.dn],
        );
        let at = self.b.inst_results(call)[0];
        let away = self.b.create_block();
        let on = self.b.ins().icmp_imm_s(IntCC::Equal, at, self.pc as i64 + 1);
        self.b.ins().brif(on, after, &[], away, &[]);
        self.b.switch_to_block(away);
        self.b.ins().return_(&[at]);

        self.b.switch_to_block(after);
        self.reload_sp();
        for loc in 0..self.nloc {
            if loc == dst {
                st.ty[loc] = Ty::Unk;
                st.phys[loc] = Phys::Sync;
                st.hint[loc] = Ty::Unk;
            } else if loc >= self.nframe || loc == root {
                if st.ty[loc].typed() {
                    st.hint[loc] = st.ty[loc];
                }
                st.ty[loc] = Ty::Unk;
                st.phys[loc] = Phys::Sync;
            } else if loc >= base {
                if st.ty[loc].typed() {
                    st.hint[loc] = st.ty[loc];
                }
                st.ty[loc] = Ty::U;
                st.phys[loc] = Phys::UnitMem;
            }
        }
        true
    }

    /// Leaves to the instruction list unless the list whose shared block is `shared` and
    /// whose length is `len` has room for one more item, within the limit on built lists.
    fn guard_room(&mut self, shared: CValue, len: CValue) {
        let cap = self
            .b
            .ins()
            .load(types::I64, trusted(), shared, layout().vec_cap);
        let full = self
            .b
            .ins()
            .icmp(IntCC::UnsignedGreaterThanOrEqual, len, cap);
        self.guard(full);
        let most = self.b.ins().icmp_imm_s(
            IntCC::UnsignedGreaterThanOrEqual,
            len,
            crate::limits::MAX_BUILT_LEN as i64,
        );
        self.guard(most);
    }

    fn move_value(&mut self, from: CValue, to: CValue) {
        for word in 0..SIZE / 8 {
            let w = self
                .b
                .ins()
                .load(types::I64, trusted(), from, word * 8);
            self.b.ins().store(trusted(), w, to, word * 8);
        }
        let unit = self.b.ins().iconst(types::I8, TAG_UNIT as i64);
        self.b.ins().store(trusted(), unit, from, 0);
    }

    /// A call of the function `f` with the arguments at `base..`: straight into its
    /// machine code when it has some and `vm.rs` would run its list in the same loop, else
    /// through `vm.rs`.
    fn call(&mut self, st: &mut St, rel: u16, f: u32, base: usize, dst: usize) -> bool {
        self.call_with(st, (rel, f, base, dst), ahs_step as *const () as usize)
    }

    /// [`Self::call`], with `through` handed the instruction when the call cannot go
    /// straight to machine code (`ahs_step`, or a function that first undoes what the
    /// machine code made ready for the call).
    fn call_with(
        &mut self,
        st: &mut St,
        (rel, f, base, dst): (u16, u32, usize, usize),
        through: usize,
    ) -> bool {
        let fc = &self.code.fns[f as usize];
        let Some(list) = &fc.vm else {
            return self.step(st, None);
        };
        let hint = if f + 1 == self.vc.unit {
            self.ret_prev
        } else {
            match list.jit.native() {
                Some(nat) => Ty::of_tag(nat.ret),
                None => Ty::Unk,
            }
        };
        // Without anything known, an Int is the first guess; a wrong one is noted where
        // the value is read.
        let hint = if hint.typed() {
            hint
        } else if hint == Ty::U {
            Ty::Unk
        } else {
            Ty::I
        };
        // The answer will be stored over what its place holds, which must be nothing to
        // free; until the call is over the place keeps its value, as the list has it.
        if st.ty[dst] == Ty::Unk {
            let tag = self.tag_of(dst);
            let owns = self
                .b
                .ins()
                .icmp_imm_s(IntCC::UnsignedGreaterThan, tag, TAG_UNIT as i64);
            self.guard(owns);
        }
        self.flush(st);
        // As `vm.rs` decides: room for one more call, for the nesting of the called body
        // and for its frame.
        let depth = self.b.ins().band_imm_s(self.dn, 0xffff_ffff);
        let deep = self.b.ins().icmp_imm_s(
            IntCC::UnsignedGreaterThanOrEqual,
            depth,
            crate::limits::MAX_CALL_DEPTH as i64 - 1,
        );
        let nest = self.b.ins().ushr_imm_s(self.dn, 32);
        let nested = self.b.ins().icmp_imm_s(
            IntCC::UnsignedGreaterThanOrEqual,
            nest,
            crate::limits::MAX_EVAL_DEPTH as i64 - rel as i64 - list.dmax as i64,
        );
        let end = self
            .b
            .ins()
            .load(types::I64, trusted(), self.ctx, CTX_SLOTS_END);
        let frame = self.b.ins().iadd_imm_s(self.slots, base as i64 * SIZE as i64);
        let room = self.b.ins().isub(end, frame);
        let tight =
            self.b
                .ins()
                .icmp_imm_s(IntCC::SignedLessThan, room, list.frame as i64 * SIZE as i64);
        let cell = self.b.ins().iconst(
            types::I64,
            &list.jit.call0 as *const std::sync::atomic::AtomicUsize as usize as i64,
        );
        let func = self.b.ins().load(types::I64, trusted(), cell, 0);
        let none = self.b.ins().icmp_imm_s(IntCC::Equal, func, 0);
        let slow = self.b.ins().bor(deep, nested);
        let slow = self.b.ins().bor(slow, tight);
        let slow = self.b.ins().bor(slow, none);
        let (direct, through_block, after) = (
            self.b.create_block(),
            self.b.create_block(),
            self.b.create_block(),
        );
        let vc = self
            .b
            .ins()
            .iconst(types::I64, self.vc as *const VmCode as usize as i64);
        let pc = self.b.ins().iconst(types::I64, self.pc as i64);
        self.b.ins().brif(slow, through_block, &[], direct, &[]);

        self.b.switch_to_block(direct);
        let info = self
            .b
            .ins()
            .iconst(types::I64, &fc.info as *const UnitInfo as usize as i64);
        let entry = self.b.ins().iconst(types::I64, ENTRY_CALLED as i64);
        let dn = self.b.ins().iadd_imm_s(self.dn, 1 + ((rel as i64) << 32));
        let call =
            self.b
                .ins()
                .call_indirect(self.self_sig, func, &[self.ctx, frame, info, entry, dn]);
        let out = self.b.inst_results(call)[0];
        let (returned, other) = (self.b.create_block(), self.b.create_block());
        let plain = self
            .b
            .ins()
            .icmp_imm_s(IntCC::Equal, out, (K_RET << KIND_SHIFT) as i64);
        self.b.ins().brif(plain, returned, &[], other, &[]);
        self.b.switch_to_block(returned);
        // The value goes into its place as a whole `Value`: the tag, the eight bytes of a
        // number, and the byte of a Bool.
        let tag = self
            .b
            .ins()
            .load(types::I64, trusted(), self.ctx, CTX_RET_TAG);
        let val = self
            .b
            .ins()
            .load(types::I64, trusted(), self.ctx, CTX_RET_VAL);
        let (dbase, doff) = self.addr(dst);
        self.b.ins().istore8(trusted(), tag, dbase, doff);
        self.b
            .ins()
            .istore8(trusted(), val, dbase, doff + 1);
        self.b
            .ins()
            .store(trusted(), val, dbase, doff + PAYLOAD);
        self.b.ins().jump(after, &[]);
        self.b.switch_to_block(other);
        let fix = self
            .b
            .ins()
            .iconst(types::I64, ahs_call_exit as *const () as usize as i64);
        let call = self.b.ins().call_indirect(
            self.step_sig,
            fix,
            &[self.ctx, out, vc, self.slots, pc, self.dn],
        );
        let at = self.b.inst_results(call)[0];
        let away = self.b.create_block();
        let on = self.b.ins().icmp_imm_s(IntCC::Equal, at, self.pc as i64 + 1);
        self.b.ins().brif(on, after, &[], away, &[]);
        self.b.switch_to_block(away);
        self.b.ins().return_(&[at]);

        self.b.switch_to_block(through_block);
        let step = self.b.ins().iconst(types::I64, through as i64);
        let call = self.b.ins().call_indirect(
            self.step_sig,
            step,
            &[self.ctx, vc, self.slots, self.info, pc, self.dn],
        );
        let at = self.b.inst_results(call)[0];
        let away = self.b.create_block();
        let on = self.b.ins().icmp_imm_s(IntCC::Equal, at, self.pc as i64 + 1);
        self.b.ins().brif(on, after, &[], away, &[]);
        self.b.switch_to_block(away);
        self.b.ins().return_(&[at]);

        self.b.switch_to_block(after);
        let sp = self
            .b
            .ins()
            .load(types::I64, trusted(), self.ctx, CTX_SCRIPT);
        self.b.def_var(self.sp, sp);
        // The frame below the arguments is as it was. The arguments and what stood behind
        // them are empty, the answer is in its place, and any name may have changed.
        for loc in 0..self.nloc {
            if loc == dst {
                st.ty[loc] = Ty::Unk;
                st.phys[loc] = Phys::Sync;
                st.hint[loc] = hint;
            } else if loc >= self.nframe {
                if st.ty[loc].typed() {
                    st.hint[loc] = st.ty[loc];
                }
                st.ty[loc] = Ty::Unk;
                st.phys[loc] = Phys::Sync;
            } else if loc >= base {
                if st.ty[loc].typed() {
                    st.hint[loc] = st.ty[loc];
                }
                st.ty[loc] = Ty::U;
                st.phys[loc] = Phys::UnitMem;
            }
        }
        true
    }

    /// When nothing is known of what `src` holds and `other`, the other operand of
    /// arithmetic, is a number: guess the same kind (a later read tests the guess, and a
    /// wrong one is noted for the next compilation).
    fn hint_like(&self, st: &mut St, src: Src, other: Ty) {
        if !matches!(other, Ty::I | Ty::F) {
            return;
        }
        if let Some(loc) = self.loc_of(src) {
            if st.ty[loc] == Ty::Unk && st.hint[loc] == Ty::Unk {
                st.hint[loc] = other;
            }
        }
    }

    /// The kind an operand is known or guessed to be, without reading it.
    fn kind_of(&self, st: &St, src: Src) -> Ty {
        match self.loc_of(src) {
            Some(loc) if st.ty[loc].typed() => st.ty[loc],
            Some(loc) => st.hint[loc],
            None => match self.vc.consts.get(src.at()) {
                Some(Value::Int(_)) if src.kind() == CONST => Ty::I,
                Some(Value::Float(_)) if src.kind() == CONST => Ty::F,
                _ => Ty::Unk,
            },
        }
    }

    fn bin(&mut self, st: &mut St, op: BinOp, dst: usize, a: Src, b: Src) -> bool {
        if matches!(
            op,
            BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Rem
        ) {
            let (ka, kb) = (self.kind_of(st, a), self.kind_of(st, b));
            self.hint_like(st, a, kb);
            self.hint_like(st, b, ka);
        }
        let (Read::Val(ta, va), Read::Val(tb, vb)) = (self.read(st, a, 0), self.read(st, b, 1))
        else {
            // Two texts or two lists, as like as not: `vm.rs`'s fast case, with no
            // hand-over (docs/DESIGN_V202.md).
            return match op {
                BinOp::Add
                | BinOp::Eq
                | BinOp::Ne
                | BinOp::Lt
                | BinOp::Le
                | BinOp::Gt
                | BinOp::Ge
                    if matches!(self.vc.ops[self.pc as usize], Op::Bin { .. }) =>
                {
                    self.fast(st, None)
                }
                _ => self.step(st, None),
            };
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

    /// [`Op::OCall`]: two numbers as [`Self::bin`]; anything else is the call, made by
    /// [`ahs_ocall`] without handing the instruction over (docs/DESIGN_V194.md).
    fn ocall(&mut self, st: &mut St, op: BinOp, base: usize, dst: usize) -> bool {
        let (a, b) = (Src::temp(base as u32), Src::temp(base as u32 + 1));
        if matches!(
            op,
            BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Rem
        ) {
            let (ka, kb) = (self.kind_of(st, a), self.kind_of(st, b));
            self.hint_like(st, a, kb);
            self.hint_like(st, b, ka);
        }
        let (Read::Val(ta, va), Read::Val(tb, vb)) = (self.read(st, a, 0), self.read(st, b, 1))
        else {
            return self.ocall_call(st, base, dst);
        };
        if !Self::arith_ok(op, ta, tb) {
            return self.ocall_call(st, base, dst);
        }
        self.prep_write(st, dst, false);
        let (ty, v) = self.arith(op, (ta, va), (tb, vb), self.konst(b));
        self.take(st, a);
        self.take(st, b);
        self.write(st, dst, ty, v);
        true
    }

    /// The call of an operator on an object ([`ahs_ocall`]); the frame afterwards is as
    /// after any call ([`Self::call_with`]).
    fn ocall_call(&mut self, st: &mut St, base: usize, dst: usize) -> bool {
        // The answer is stored over what its place holds: nothing to free, as for a call.
        if st.ty[dst] == Ty::Unk {
            let tag = self.tag_of(dst);
            let owns = self
                .b
                .ins()
                .icmp_imm_s(IntCC::UnsignedGreaterThan, tag, TAG_UNIT as i64);
            self.guard(owns);
        }
        self.flush(st);
        let f = self
            .b
            .ins()
            .iconst(types::I64, ahs_ocall as *const () as usize as i64);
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
        let went = self.b.inst_results(call)[0];
        let (away, after) = (self.b.create_block(), self.b.create_block());
        self.b.set_cold_block(away);
        let on = self
            .b
            .ins()
            .icmp_imm_s(IntCC::Equal, went, self.pc as i64 + 1);
        self.b.ins().brif(on, after, &[], away, &[]);
        self.b.switch_to_block(away);
        self.b.ins().return_(&[went]);
        self.b.switch_to_block(after);
        let sp = self
            .b
            .ins()
            .load(types::I64, trusted(), self.ctx, CTX_SCRIPT);
        self.b.def_var(self.sp, sp);
        for loc in 0..self.nloc {
            if loc == dst {
                st.ty[loc] = Ty::Unk;
                st.phys[loc] = Phys::Sync;
            } else if loc >= self.nframe {
                if st.ty[loc].typed() {
                    st.hint[loc] = st.ty[loc];
                }
                st.ty[loc] = Ty::Unk;
                st.phys[loc] = Phys::Sync;
            } else if loc >= base {
                if st.ty[loc].typed() {
                    st.hint[loc] = st.ty[loc];
                }
                st.ty[loc] = Ty::U;
                st.phys[loc] = Phys::UnitMem;
            }
        }
        true
    }

    fn jump_cmp(&mut self, st: &mut St, op: BinOp, a: Src, b: Src, sense: bool, to: u32) -> bool {
        let (Read::Val(ta, va), Read::Val(tb, vb)) = (self.read(st, a, 0), self.read(st, b, 1))
        else {
            return self.fast(st, Some(to));
        };
        if !Self::is_cmp(op) || !Self::arith_ok(op, ta, tb) {
            return self.fast(st, Some(to));
        }
        let Some(cond) = self.compare(op, (ta, va), (tb, vb)) else {
            return self.fast(st, Some(to));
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

    /// `push` of `val` into the list at `loc`: a number or Bool of the list's own kind, or
    /// a value a temporary holds into a list of whole values, into room the list has. A
    /// list that is full, shared or of another kind is `vm.rs`'s.
    fn push_to(&mut self, st: &mut St, loc: usize, val: Src) -> bool {
        let kept = self.meta.keep.get(loc).copied().unwrap_or(TAG_NONE);
        if kept == KEEP_VALUES && self.meta.elem.get(loc).is_none_or(|t| *t == TAG_NONE) {
            // An empty list takes the form of its first item: compiled again once
            // the list has one. A comprehension's own step does that work as quickly.
            return if matches!(self.vc.ops[self.pc as usize], Op::CompPush { .. }) {
                self.fast(st, None)
            } else {
                self.step(st, None)
            };
        }
        let guessed = (
            self.heap_guess(st, loc, 2, TAG_LIST),
            self.keep_guess(3, kept),
        );
        if let (true, Some(Keep::Values)) = guessed {
            // A value a temporary holds (a map, a text, a list) moves into room a
            // list of whole values has: its 40 bytes are copied and the temporary
            // holds nothing.
            let Some(t) = self.loc_of(val).filter(|_| val.kind() == TEMP) else {
                return self.fast(st, None);
            };
            if st.ty[t] != Ty::Unk {
                return self.fast(st, None);
            }
            let (ptr, len, shared) = self.list_of(loc, 2);
            self.guard_keep(shared, Keep::Values, 3);
            self.guard_unshared(shared);
            self.guard_room(shared, len);
            let addr = self.kept_addr(ptr, len, Keep::Values);
            let (base, off) = self.addr(t);
            let from = self.b.ins().iadd_imm_s(base, off as i64);
            self.move_value(from, addr);
            let more = self.b.ins().iadd_imm_s(len, 1);
            self.b
                .ins()
                .store(trusted(), more, shared, layout().vec_len);
            st.ty[t] = Ty::U;
            st.phys[t] = Phys::UnitMem;
            return true;
        }
        let (true, Some(keep @ Keep::Plain(kind))) = guessed else {
            return self.fast(st, None);
        };
        let Read::Val(tv, v) = self.read(st, val, 0) else {
            return self.fast(st, None);
        };
        if tv != kind {
            return self.fast(st, None);
        }
        let (ptr, len, shared) = self.list_of(loc, 2);
        self.guard_keep(shared, keep, 3);
        self.guard_unshared(shared);
        self.guard_room(shared, len);
        let addr = self.kept_addr(ptr, len, keep);
        if kind == Ty::B {
            self.b.ins().istore8(trusted(), v, addr, 0);
        } else {
            self.b.ins().store(trusted(), v, addr, 0);
        }
        let more = self.b.ins().iadd_imm_s(len, 1);
        self.b
            .ins()
            .store(trusted(), more, shared, layout().vec_len);
        self.take(st, val);
        true
    }

    /// [`Op::CompSplit`] of a pair of numbers (a list of two plain items, as `(i, i % 7)`
    /// makes): the two go to `a` and `b`. The pair stays in `t` until the next element
    /// takes its place. Anything else is the instruction list's own step (`fast`).
    fn comp_split(&mut self, st: &mut St, t: usize, a: usize, b: usize) -> bool {
        let seen = self.meta.elem.get(t).copied().unwrap_or(TAG_NONE);
        let kept = self.meta.keep.get(t).copied().unwrap_or(TAG_NONE);
        let (true, Some(keep @ Keep::Plain(_))) =
            (self.heap_guess(st, t, 0, TAG_LIST), self.keep_guess(3, kept))
        else {
            return self.fast(st, None);
        };
        let Some(kind) = self.kept_kind(keep, 2, seen) else {
            return self.fast(st, None);
        };
        // A map's values wait at `t + 1` when its items are walked: not this case.
        match st.ty[t + 1] {
            Ty::U => {}
            Ty::Unk => {
                let tag = self.tag_of(t + 1);
                self.miss_unless(tag, TAG_UNIT, 4);
            }
            _ => return self.fast(st, None),
        }
        let (ptr, len, shared) = self.list_of(t, 0);
        self.guard_keep(shared, keep, 3);
        let other = self.b.ins().icmp_imm_s(IntCC::NotEqual, len, 2);
        self.guard(other);
        let zero = self.b.ins().iconst(types::I64, 0);
        let one = self.b.ins().iconst(types::I64, 1);
        let at0 = self.kept_addr(ptr, zero, keep);
        let at1 = self.kept_addr(ptr, one, keep);
        let x = self.load_kept(at0, keep, kind);
        let y = self.load_kept(at1, keep, kind);
        self.prep_write(st, a, false);
        self.write(st, a, kind, x);
        self.prep_write(st, b, false);
        self.write(st, b, kind, y);
        true
    }

    /// A comprehension's next element ([`Op::CompNext`], and [`Op::CompMore`] when `more`):
    /// over a range, in machine code; otherwise the instruction list's own step (`fast`).
    /// `to` is where `CompNext` goes when there is none, and where `CompMore` goes when
    /// there is one.
    fn comp_next(&mut self, st: &mut St, base: u32, var: u32, to: u32, more: bool) -> bool {
        let b = base as usize;
        if self.heap_guess(st, b, 4, TAG_LIST) {
            return self.comp_next_item(st, b, var as usize, to, more);
        }
        let (Read::Val(Ty::I, cur), Read::Val(Ty::I, end)) =
            (self.read_loc(st, b, 0), self.read_loc(st, b + 1, 1))
        else {
            return self.fast(st, Some(to));
        };
        let done = self
            .b
            .ins()
            .icmp(IntCC::SignedGreaterThanOrEqual, cur, end);
        let next = self.b.ins().iadd_imm_s(cur, 1);
        if !more {
            self.branch(st, done, true, to);
            self.prep_write(st, var as usize, false);
            self.write(st, b, Ty::I, next);
            self.write(st, var as usize, Ty::I, cur);
            return true;
        }
        let again = self.b.create_block();
        let on = self.b.create_block();
        self.b.ins().brif(done, on, &[], again, &[]);
        self.b.switch_to_block(again);
        let mut looped = st.clone();
        self.prep_write(&mut looped, var as usize, false);
        self.write(&mut looped, b, Ty::I, next);
        self.write(&mut looped, var as usize, Ty::I, cur);
        let there = self.edge(to, looped);
        self.b.ins().jump(there, &[]);
        self.b.switch_to_block(on);
        true
    }

    /// [`Self::comp_next`] over a list that keeps plain numbers or Bools: the item at the
    /// position `b + 1` holds goes to `var` in machine code. Any other list is the
    /// instruction list's own step (`fast`).
    fn comp_next_item(&mut self, st: &mut St, b: usize, var: usize, to: u32, more: bool) -> bool {
        let kept = self.meta.keep.get(b).copied().unwrap_or(TAG_NONE);
        let Some(keep @ Keep::Plain(kind)) = self.keep_guess(5, kept) else {
            return self.fast(st, Some(to));
        };
        let Read::Val(Ty::I, at) = self.read_loc(st, b + 1, 6) else {
            return self.fast(st, Some(to));
        };
        let (ptr, len, shared) = self.list_of(b, 4);
        self.guard_keep(shared, keep, 5);
        let done = self
            .b
            .ins()
            .icmp(IntCC::UnsignedGreaterThanOrEqual, at, len);
        let next = self.b.ins().iadd_imm_s(at, 1);
        if !more {
            self.branch(st, done, true, to);
            let addr = self.kept_addr(ptr, at, keep);
            let item = self.load_kept(addr, keep, kind);
            self.prep_write(st, var, false);
            self.write(st, b + 1, Ty::I, next);
            self.write(st, var, kind, item);
            return true;
        }
        let again = self.b.create_block();
        let on = self.b.create_block();
        self.b.ins().brif(done, on, &[], again, &[]);
        self.b.switch_to_block(again);
        let addr = self.kept_addr(ptr, at, keep);
        let item = self.load_kept(addr, keep, kind);
        let mut looped = st.clone();
        self.prep_write(&mut looped, var, false);
        self.write(&mut looped, b + 1, Ty::I, next);
        self.write(&mut looped, var, kind, item);
        let there = self.edge(to, looped);
        self.b.ins().jump(there, &[]);
        self.b.switch_to_block(on);
        true
    }

    /// [`Op::CompKey`] in machine code: the key and the element go onto their lists, a
    /// number or Bool in hand into a list that keeps its kind, a value a temporary holds
    /// moved into a list of whole values. Every check is made before either list changes,
    /// so a check that fails leaves both to the instruction list. Anything else is the
    /// instruction list's own step (`fast`).
    fn comp_key(&mut self, st: &mut St, b: usize, t: usize, x: usize) -> bool {
        // Per side: the place of the list, the guesses about it, the temporary.
        let sides = [(b + 2, 2u32, 3u32, t, 0u32), (x, 7, 8, t + 1, 1)];
        let mut plan = Vec::with_capacity(2);
        for (list, kt, kk, tmp, kr) in sides {
            let kept = self.meta.keep.get(list).copied().unwrap_or(TAG_NONE);
            if kept == KEEP_VALUES && self.meta.elem.get(list).is_none_or(|t| *t == TAG_NONE) {
                return self.fast(st, None);
            }
            if !self.heap_guess(st, list, kt, TAG_LIST) {
                return self.fast(st, None);
            }
            match (self.keep_guess(kk, kept), st.ty[tmp]) {
                (Some(keep @ Keep::Plain(kind)), ty) if ty == kind => {
                    plan.push((list, kt, kk, tmp, kr, keep))
                }
                (Some(Keep::Values), Ty::Unk) => plan.push((list, kt, kk, tmp, kr, Keep::Values)),
                _ => return self.fast(st, None),
            }
        }
        let mut vals = Vec::with_capacity(2);
        for &(_, _, _, tmp, kr, keep) in &plan {
            vals.push(match keep {
                Keep::Plain(_) => match self.read_loc(st, tmp, kr) {
                    Read::Val(_, v) => Some(v),
                    _ => return self.fast(st, None),
                },
                Keep::Values => None,
            });
        }
        let mut lists = Vec::with_capacity(2);
        for &(list, kt, kk, _, _, keep) in &plan {
            let (ptr, len, shared) = self.list_of(list, kt);
            self.guard_keep(shared, keep, kk);
            self.guard_unshared(shared);
            self.guard_room(shared, len);
            lists.push((ptr, len, shared));
        }
        for (i, &(_, _, _, tmp, _, keep)) in plan.iter().enumerate() {
            let (ptr, len, shared) = lists[i];
            let addr = self.kept_addr(ptr, len, keep);
            match (keep, vals[i]) {
                (Keep::Plain(Ty::B), Some(v)) => {
                    self.b.ins().istore8(trusted(), v, addr, 0);
                }
                (Keep::Plain(_), Some(v)) => {
                    self.b.ins().store(trusted(), v, addr, 0);
                }
                _ => {
                    let (base, off) = self.addr(tmp);
                    let from = self.b.ins().iadd_imm_s(base, off as i64);
                    self.move_value(from, addr);
                }
            }
            let more = self.b.ins().iadd_imm_s(len, 1);
            self.b
                .ins()
                .store(trusted(), more, shared, layout().vec_len);
            if keep == Keep::Values {
                st.ty[tmp] = Ty::U;
                st.phys[tmp] = Phys::UnitMem;
            } else {
                self.take(st, Src::temp(tmp as u32));
            }
        }
        true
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

    /// What a way with the state `from` hands to a block that starts with `to`: the values
    /// of the places the block knows the kind of.
    fn args(&mut self, from: &St, to: &St) -> Vec<CValue> {
        let mut args = Vec::new();
        for loc in 0..self.nloc {
            if !to.ty[loc].typed() {
                continue;
            }
            args.push(if from.ty[loc] == to.ty[loc] {
                from.val[loc]
            } else if to.ty[loc] == Ty::F {
                // A build that is thrown away (`ok` is false by now).
                self.b.ins().f64const(0.0)
            } else {
                self.b.ins().iconst(types::I64, 0)
            });
        }
        args
    }

    /// The code that enters the block at `pc` from the instruction list: the frame must
    /// hold what the block starts with.
    fn stub(&mut self, pc: u32, st: &St, mode: i64) {
        let blk = self.b.create_block();
        self.b.switch_to_block(blk);
        let key = match mode {
            MODE_ENTERED => pc as u64,
            MODE_CALLED => ENTRY_CALLED,
            _ => ENTRY_LENT,
        };
        let mode = self.b.ins().iconst(types::I64, mode);
        self.b.def_var(self.mode, mode);
        let mut args = Vec::new();
        for (loc, &ty) in st.ty.iter().enumerate().take(self.nloc) {
            match ty {
                Ty::Unk => {}
                Ty::U => {
                    let tag = self.tag_of(loc);
                    let wrong = self.b.ins().icmp_imm_s(IntCC::NotEqual, tag, TAG_UNIT as i64);
                    let cont = self.b.create_block();
                    self.b.ins().brif(wrong, self.refuse, &[], cont, &[]);
                    self.b.switch_to_block(cont);
                }
                ty => {
                    let tag = self.tag_of(loc);
                    let wrong = self.b.ins().icmp_imm_s(IntCC::NotEqual, tag, ty.tag() as i64);
                    let cont = self.b.create_block();
                    self.b.ins().brif(wrong, self.refuse, &[], cont, &[]);
                    self.b.switch_to_block(cont);
                    args.push(self.load_payload(loc, ty));
                }
            }
        }
        // Only now, with nothing left that could refuse: where the block expects the
        // frame to hold nothing for a value it has in a register, the frame is emptied.
        for loc in 0..self.nloc {
            if st.ty[loc].typed() && st.phys[loc] == Phys::UnitMem {
                self.store_tag(loc, TAG_UNIT);
            }
        }
        let to = self.blocks[&pc];
        let args: Vec<BlockArg> = args.iter().map(|&v| v.into()).collect();
        self.b.ins().jump(to, &args);
        self.entries.push((key, blk));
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
                    Some(mut st) => {
                        // What the block knows the kind of comes in as its parameters.
                        let blk = self.blocks[&pc];
                        for loc in 0..self.nloc {
                            if st.ty[loc].typed() {
                                let ty = if st.ty[loc] == Ty::F {
                                    types::F64
                                } else {
                                    types::I64
                                };
                                st.val[loc] = self.b.append_block_param(blk, ty);
                            }
                        }
                        self.b.switch_to_block(blk);
                        self.ins.insert(pc, st.clone());
                        started.push((pc, st.clone()));
                        cur = Some(st);
                    }
                    None => continue,
                }
            }
            if pc < self.skip {
                continue;
            }
            let Some(mut st) = cur.take() else {
                continue;
            };
            if self.banned[pc as usize] {
                // A stretch that is quicker as a list: machine code goes no further.
                self.leave(&mut st);
                continue;
            }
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
                            let args = self.args(&st, &to);
                            let args: Vec<BlockArg> =
                                args.iter().map(|&v| v.into()).collect();
                            self.b.ins().jump(next, &args);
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
                        .store(trusted(), site, self.ctx, CTX_MISS_SITE);
                    let tag = self.b.ins().uextend(types::I64, tag);
                    self.b
                        .ins()
                        .store(trusted(), tag, self.ctx, CTX_MISS_TAG);
                    let vc = self
                        .b
                        .ins()
                        .iconst(types::I64, self.vc as *const VmCode as usize as i64);
                    self.b
                        .ins()
                        .store(trusted(), vc, self.ctx, CTX_MISS_VC);
                    self.b.ins().jump(exit, &[]);
                }
            }
        }
        // The ways in from the instruction list.
        for (pc, st) in started {
            if self.candidates[pc as usize] && !self.banned[pc as usize] {
                self.stub(pc, &st, MODE_ENTERED);
                if pc == 0 && self.vc.unit != 0 {
                    self.stub(pc, &st, MODE_CALLED);
                    if self.lent_place().is_some() {
                        self.stub(pc, &st, MODE_LENT);
                    }
                }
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
            .load(types::I64, trusted(), self.ctx, CTX_SCRIPT_LEN);
        let need = self.script_len() as i64;
        let short = self.b.ins().icmp_imm_s(IntCC::UnsignedLessThan, have, need);
        let table = self.b.create_block();
        self.b.ins().brif(short, self.refuse, &[], table, &[]);
        self.b.switch_to_block(table);
        let entry_pc = self.entry_pc;
        let mut switch = Switch::new();
        for (key, blk) in self.entries.iter() {
            switch.set_entry(*key as u128, *blk);
        }
        switch.emit(&mut self.b, entry_pc, self.refuse);
        self.ok
    }
}

/// The flags of every load and store: trusted memory.
fn trusted() -> MemFlagsData {
    MemFlagsData::trusted()
}

#[cfg(test)]
mod tests {
    use super::magic;

    /// What `Cg::div_const` computes, in plain arithmetic.
    fn div_model(n: i64, d: i64) -> i64 {
        let abs = d.unsigned_abs();
        if d == 1 {
            return n;
        }
        if abs.is_power_of_two() {
            let s = abs.trailing_zeros();
            let bias = ((n >> 63) as u64 >> (64 - s)) as i64;
            let q = n.wrapping_add(bias) >> s;
            return if d < 0 { q.wrapping_neg() } else { q };
        }
        let (m, s) = magic(d);
        let mut q = ((n as i128 * m as i128) >> 64) as i64;
        if d > 0 && m < 0 {
            q = q.wrapping_add(n);
        } else if d < 0 && m > 0 {
            q = q.wrapping_sub(n);
        }
        q >>= s;
        q.wrapping_add(((q as u64) >> 63) as i64)
    }

    #[test]
    fn division_by_a_literal_is_the_processors_division() {
        let mut divisors: Vec<i64> = (2..=300).collect();
        divisors.extend([
            641,
            997,
            1000,
            1024,
            4095,
            4096,
            4097,
            65535,
            65536,
            1_000_003,
            1 << 31,
            (1 << 31) - 1,
            (1 << 31) + 1,
            1 << 32,
            3_000_000_000,
            1 << 62,
            (1 << 62) + 1,
            i64::MAX,
            i64::MAX - 1,
        ]);
        let negs: Vec<i64> = divisors.iter().map(|d| -d).collect();
        divisors.extend(negs);
        divisors.push(i64::MIN);
        divisors.push(i64::MIN + 1);
        let mut state = 0x9e37_79b9_7f4a_7c15u64;
        let mut values = vec![
            0,
            1,
            -1,
            2,
            -2,
            3,
            -3,
            7,
            -7,
            12,
            13,
            14,
            255,
            256,
            257,
            -255,
            -256,
            -257,
            i64::MAX,
            i64::MAX - 1,
            i64::MIN,
            i64::MIN + 1,
            1 << 32,
            -(1 << 32),
            (1 << 62) - 1,
            1 << 62,
        ];
        for _ in 0..2000 {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            values.push(state as i64);
            values.push((state >> 40) as i64 - (1 << 23));
        }
        for d in divisors {
            for n in values.iter().copied() {
                if n == i64::MIN && d == -1 {
                    continue;
                }
                assert_eq!(div_model(n, d), n / d, "{n} / {d}");
                for near in [
                    d.wrapping_mul(3),
                    d.wrapping_mul(3).wrapping_add(1),
                    d.wrapping_sub(1),
                ] {
                    assert_eq!(div_model(near, d), near / d, "{near} / {d}");
                }
            }
        }
    }
}
