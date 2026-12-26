//! Function bodies and loops as instruction lists.
//!
//! `resolve.rs` leaves a tree, and `eval.rs` walks it: one Rust call per node, each with its
//! own checks and its own `Result` to hand back. For the bodies that take the time (calls,
//! loops, arithmetic, reads and writes of elements and fields) this module flattens the
//! tree once more, into a list of small instructions that one loop runs.
//!
//! The frame is the one `eval.rs` uses: the function's places first. The values an
//! expression is working on ("temporaries") come right after them, at places chosen when
//! the list is built, so the arguments of a call are already where the called function's
//! frame starts.
//!
//! What a program can observe stays as `eval.rs` defines it:
//!
//! * A node the list has no instruction for (a method call, `print`, a comprehension, a
//!   lending call other than the one shape below, ...) is handed to `eval.rs` as it is, at
//!   its nesting level.
//! * A few shapes that loop programs are made of have an instruction of their own, which
//!   answers the plain case and leaves every other case to the general instructions that
//!   follow it: a call that lends one item of a list (`f(v, xs[i])`), a count kept in a map
//!   (`m[k] = (m[k] else 0) + 1`), a text with holes, and `a[i][k]`.
//! * The list asks no question about the nesting limit. Each list knows the deepest level
//!   any of its own nodes stands at ([`VmCode::dmax`]); it runs only when that level is
//!   below the limit, and `eval.rs` walks the body otherwise and stops at the exact node.
//! * Operands are read in the order the tree walk reads them. A name is read late, where
//!   it is stored, only when nothing evaluated in between can change it.
//! * An error is noted with the line of the innermost statement around the instruction
//!   that raised it, as the tree walk notes it.
//! * A temporary that has been read is `Unit` again at once, so everything beyond the
//!   running frames is `Unit`, which `eval.rs` relies on.

use crate::ast::{BinOp, CompoundOp};
use crate::eval::{add_to, bin_general, clear, depth_error, loop_limit, op_to, Act, Flow};
use crate::interpreter::{
    catchable_message, eval_index, eval_method_call, extract_range_bound, field_of, nesting_error,
    store_in_slot, AhsareInterpreter, PlaceStep,
};
use crate::limits::{MAX_CALL_DEPTH, MAX_EVAL_DEPTH, MAX_LOOP_ITERATIONS};
use crate::list::{ItemRef, Items};
use crate::resolve::*;
use crate::stdlib;
use crate::value::{
    copy_of, eval_neg, eval_not, int_cmp, int_op, int_plain, number_cmp, number_op, number_plain,
    number_to, plain_of, put, put_plain, truth, List, Value,
};
use crate::LangError;
use std::sync::Arc;

/// Where an instruction reads a value: a place of the frame (copied), a temporary (taken:
/// it is `Unit` afterwards), a literal, or a script-level name or declared global.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct Src(u32);

pub(crate) const LOCAL: u32 = 0;
pub(crate) const TEMP: u32 = 1;
pub(crate) const CONST: u32 = 2;
pub(crate) const GLOBAL: u32 = 3;
const KIND_SHIFT: u32 = 30;
const AT_MASK: u32 = (1 << KIND_SHIFT) - 1;

impl std::fmt::Debug for Src {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let kind = match self.kind() {
            LOCAL => 'l',
            TEMP => 't',
            CONST => 'k',
            _ => 'g',
        };
        write!(f, "{kind}{}", self.at())
    }
}

impl Src {
    fn local(slot: u32) -> Src {
        Src(slot | LOCAL << KIND_SHIFT)
    }
    pub(crate) fn temp(slot: u32) -> Src {
        Src(slot | TEMP << KIND_SHIFT)
    }
    fn konst(at: u32) -> Src {
        Src(at | CONST << KIND_SHIFT)
    }
    fn global(id: u32) -> Src {
        Src(id | GLOBAL << KIND_SHIFT)
    }
    #[inline(always)]
    pub(crate) fn kind(self) -> u32 {
        self.0 >> KIND_SHIFT
    }
    #[inline(always)]
    pub(crate) fn at(self) -> usize {
        (self.0 & AT_MASK) as usize
    }
}

/// The position `i` in a list of `len` items, if it has one. An Int is never cut down to a
/// position: the browser build has 32-bit positions, where 2^62 would become 0.
#[inline(always)]
fn position(i: i64, len: usize) -> Option<usize> {
    usize::try_from(i).ok().filter(|at| *at < len)
}

/// The built-ins [`quick_call`] answers for plain arguments, without the search by name.
const QUICK_NONE: u8 = 0;
const QUICK_INT: u8 = 1;
const QUICK_FLOAT: u8 = 2;
const QUICK_STR: u8 = 3;
const QUICK_LEN: u8 = 4;
const QUICK_ABS: u8 = 5;
const QUICK_MIN: u8 = 6;
const QUICK_MAX: u8 = 7;
const QUICK_TYPE: u8 = 8;
/// `str(x)` of a program read by Python's rules (`pyrt.rs`): the same as `str` for a whole
/// number or a text, `True` / `False` for a Bool.
const QUICK_PYSTR: u8 = 9;
/// `m.group(k)` of a Python match (`pyre::match_group`).
const QUICK_RXGROUP: u8 = 10;
/// Any other helper of a program read by Python's rules (`pyrt.rs`) that needs no file
/// access: called by its name at once, past the tables of named built-ins.
const QUICK_PY: u8 = 11;

fn quick_of(name: &str, argc: usize) -> u8 {
    match (name, argc) {
        ("int", 1) => QUICK_INT,
        ("float", 1) => QUICK_FLOAT,
        ("str", 1) => QUICK_STR,
        ("len", 1) => QUICK_LEN,
        ("abs", 1) => QUICK_ABS,
        ("min", 2) => QUICK_MIN,
        ("max", 2) => QUICK_MAX,
        ("type", 1) => QUICK_TYPE,
        (crate::pyrt::STR_FN, 1) => QUICK_PYSTR,
        (crate::pyrt::RX_GROUP, 2) => QUICK_RXGROUP,
        (n, argc)
            if n.starts_with("__py_")
                && n != stdlib::FMT_FN
                && crate::pyrt::arity(n) == Some(argc)
                && !crate::pyrt::needs_files(n) =>
        {
            QUICK_PY
        }
        _ => QUICK_NONE,
    }
}

/// The built-in `quick` names, called with the arguments at `base..`, when they are plain
/// values the call cannot fail on: what [`AhsareInterpreter::try_eval_builtin`] answers
/// for them. The arguments are emptied. `None` leaves every other call, untouched, to the
/// search by name.
#[cfg_attr(debug_assertions, inline)]
#[cfg_attr(not(debug_assertions), inline(always))]
fn quick_call(quick: u8, slots: &mut [Value], base: usize) -> Option<Value> {
    if quick == QUICK_NONE || quick == QUICK_PY {
        return None;
    }
    let val = match (quick, slots.get(base)?) {
        (QUICK_INT, Value::Int(n)) => Value::Int(*n),
        (QUICK_INT, Value::Str(text)) => stdlib::parse_int(text).ok()?,
        (QUICK_FLOAT, Value::Int(n)) => Value::Float(*n as f64),
        (QUICK_FLOAT, Value::Float(f)) => Value::Float(*f),
        (QUICK_FLOAT, Value::Str(text)) => stdlib::parse_float(text).ok()?,
        (QUICK_STR, Value::Int(n)) => {
            let mut text = crate::Text::new();
            text.push_int(*n);
            Value::Str(text)
        }
        (QUICK_STR, Value::Str(text)) => Value::Str(text.clone()),
        (QUICK_STR, Value::Bool(b)) => {
            Value::Str(crate::Text::from(if *b { "true" } else { "false" }))
        }
        (QUICK_PYSTR, Value::Int(n)) => {
            let mut text = crate::Text::new();
            text.push_int(*n);
            Value::Str(text)
        }
        (QUICK_PYSTR, Value::Str(text)) => Value::Str(text.clone()),
        (QUICK_PYSTR, Value::Bool(b)) => {
            Value::Str(crate::Text::from(if *b { "True" } else { "False" }))
        }
        (QUICK_RXGROUP, m) => crate::pyre::match_group(m, slots.get(base + 1)?).ok()?,
        (QUICK_TYPE, Value::Model(record)) => Value::Str(crate::Text::from(record.name())),
        (QUICK_TYPE, val) if !matches!(val, Value::Secret(_)) => {
            Value::Str(crate::Text::from(stdlib::type_name(val)))
        }
        (QUICK_LEN, Value::List(items)) => Value::Int(items.len() as i64),
        (QUICK_LEN, Value::Str(text)) => Value::Int(text.char_len() as i64),
        (QUICK_LEN, Value::Map(map)) => Value::Int(map.len() as i64),
        (QUICK_ABS, Value::Int(n)) => Value::Int(n.checked_abs()?),
        (QUICK_ABS, Value::Float(f)) => Value::Float(f.abs()),
        (QUICK_MIN | QUICK_MAX, Value::Int(a)) => match slots.get(base + 1)? {
            // `a` when it is the smaller for `min`, or not the smaller for `max`.
            Value::Int(b) => Value::Int(if (a < b) == (quick == QUICK_MIN) {
                *a
            } else {
                *b
            }),
            _ => return None,
        },
        _ => return None,
    };
    let argc = if matches!(quick, QUICK_MIN | QUICK_MAX | QUICK_RXGROUP) {
        2
    } else {
        1
    };
    clear(slots, base as Slot, (base + argc) as Slot);
    Some(val)
}

/// How a list ends without a value.
const OUT_END: u8 = 0;
const OUT_BREAK: u8 = 1;
const OUT_NEXT: u8 = 2;

#[derive(Clone, Copy, Debug)]
pub(crate) enum Op {
    /// `dst = src`.
    Load {
        dst: u32,
        src: Src,
    },
    /// A store into a script-level name or declared global that must exist.
    SetG {
        id: u32,
        src: Src,
    },
    /// `let` outside every block of the script.
    LetG {
        id: u32,
        src: Src,
    },
    /// Fails when the name `id` stands for nothing.
    ChkG {
        id: u32,
    },
    /// Jumps when the name `id` can be stored into.
    JmpHasG {
        id: u32,
        to: u32,
    },
    Bin {
        op: BinOp,
        dst: u32,
        a: Src,
        b: Src,
    },
    Neg {
        dst: u32,
        a: Src,
    },
    Not {
        dst: u32,
        a: Src,
    },
    /// `dst = Bool(a)`: the result of `and` / `or`.
    Truth {
        dst: u32,
        a: Src,
    },
    Jmp {
        to: u32,
    },
    JmpIf {
        a: Src,
        to: u32,
    },
    JmpIfNot {
        a: Src,
        to: u32,
    },
    /// Jumps when `a op b` holds.
    JmpCmp {
        op: BinOp,
        a: Src,
        b: Src,
        to: u32,
    },
    /// Jumps when `a op b` does not hold.
    JmpCmpNot {
        op: BinOp,
        a: Src,
        b: Src,
        to: u32,
    },
    /// `dst = a op k`: `a` is a place or a temporary and `b` the whole-number literal `k`.
    /// Anything but a whole number in `a`, and a result that is not a number, goes the way
    /// of [`Op::Bin`].
    BinK {
        op: BinOp,
        dst: u16,
        a: Src,
        b: Src,
        k: i32,
    },
    /// `dst = ((a % k) + k) % k` for a whole-number literal `k` from 1 to 2^30: the
    /// remainder with the sign of `k`, as a program read by Python's rules writes `a % k`
    /// (`habit_py.rs`). One instruction instead of three.
    ModK {
        dst: u16,
        a: Src,
        k: i32,
    },
    /// `dst = (a + b) % b` where `a` holds `x % b`: Python's remainder from the one the
    /// division left, `b` added back where the signs differ (`habit_py::floored_rem` with
    /// any divisor). One instruction and no second division in place of two
    /// (docs/DESIGN_V152.md).
    ModFix {
        dst: u16,
        a: Src,
        b: Src,
    },
    /// `dst = (a - ((a % k) + k) % k) / k` for a whole-number literal `k` from 1 to 2^30:
    /// Python's `a // k` (`habit_lift::floor_div`), for a `Float` too. One instruction
    /// instead of five (docs/DESIGN_V152.md).
    DivK {
        dst: u16,
        a: Src,
        k: i32,
    },
    /// [`Op::JmpCmp`] with a comparison whose right side `b` is the whole-number literal `k`.
    JmpCmpK {
        op: BinOp,
        k: i16,
        a: Src,
        b: Src,
        to: u32,
    },
    /// [`Op::JmpCmpNot`] with a comparison whose right side `b` is the literal `k`.
    JmpCmpNotK {
        op: BinOp,
        k: i16,
        a: Src,
        b: Src,
        to: u32,
    },
    /// `a + b` (and `-`, `*`, `<`, `<=`, `>`, `>=`, `==`) of a program whose classes take
    /// that operator: two numbers at `base` and `base + 1` are answered here, and anything
    /// else is a [`Op::Call`] of `f`, the operator's function (`habit_ops.rs`,
    /// docs/DESIGN_V174.md).
    OCall {
        op: BinOp,
        rel: u16,
        f: u32,
        base: u32,
        dst: u32,
    },
    /// Calls the function `f`; its arguments stand at `base..`, and they and its
    /// statements stand `rel` levels below the body's.
    Call {
        rel: u16,
        f: u32,
        base: u32,
        dst: u32,
    },
    /// Calls the function `lends[x]` names; its arguments stand at `base..`, the last one
    /// still empty: the place the entry names moves into it, and back after the call.
    CallMove {
        x: u32,
        base: u32,
        dst: u32,
    },
    /// `dst = a[i][k]` for the names and literals `pairs[x]` holds, when `a` is a list of
    /// lists and both positions are in it: done in one step, and the body goes on at `to`.
    /// In every other case nothing happens and the instructions that follow read it.
    Index2 {
        dst: u32,
        x: u32,
        to: u32,
    },
    /// `m[k] = (m[k] else d) + n` for a map `m` that has an Int under the key `k`, as
    /// `bumps[x]` describes it: done in one step, and the body goes on at `to`. In every
    /// other case nothing happens and the instructions that follow do the statement.
    MapBump {
        x: u32,
        to: u32,
    },
    /// `m.setdefault(k, d).append(v)` (`__py_sd_push(m, k, d, v)`) as `groups[x]` describes
    /// it, for a map with a text key: done in place, `dst` becomes `()` and the body goes on
    /// at `to`. In every other case the map is put where the call takes it, and the call
    /// that follows does the statement.
    SdPush {
        x: u32,
        to: u32,
    },
    /// `dst` becomes a new text that starts with `lits[lit]`, with room for `cap` bytes.
    StrNew {
        dst: u32,
        lit: u32,
        cap: u32,
    },
    /// The text in `t` grows by `src`, written as a text with holes writes it, and then
    /// by `lits[lit]`.
    StrAdd {
        t: u32,
        src: Src,
        lit: u32,
        /// The hole was `__py_str(src)`: the value is written as Python writes it, with no
        /// text made for it on the way.
        py: bool,
    },
    /// Calls the built-in `bcalls[x]` names; its arguments stand at `base..`.
    CallB {
        x: u32,
        base: u32,
        dst: u32,
    },
    /// Fails when one more call would pass the limit on call depth.
    DepthChk {
        f: u32,
    },
    Index {
        dst: u32,
        a: Src,
        i: Src,
    },
    Field {
        dst: u32,
        a: Src,
        name: u32,
    },
    /// `len(name)`; `exs[x]` is the whole node for the cases the shortcut does not cover.
    Len {
        dst: u32,
        a: Src,
        x: u32,
    },
    /// Goes on at `to` unless `a` holds a list of whole values whose item `i` is a list:
    /// what [`Op::Index2`] needs, asked before the second index of `a[i][k]` is worked out.
    RowChk {
        a: Src,
        i: Src,
        to: u32,
    },
    /// `name[i][k] = val` (or `op= val`) for the operands `pairs[x]` holds: the list, `i`
    /// and `k`.
    IndexSet2 {
        val: Src,
        x: u32,
        op: Option<CompoundOp>,
    },
    /// `dst = name[i].field`: `pairs[x]` holds the list and `i` (its third operand is
    /// unused), `fields[name]` the field. A field of a record at a position the list has is
    /// read where it is, without a copy of the record; anything else is read as `Index`
    /// then `Field` read it.
    FieldAt {
        dst: u32,
        x: u32,
        name: u32,
    },
    /// `name[i].field = val` (or `op= val`): `pairs[x]` holds the list and `i` (its third
    /// operand is unused), `fields[name]` the field. A record at a position the list has
    /// takes the value in place; anything else goes the tree walker's way.
    FieldSetAt {
        val: Src,
        x: u32,
        name: u32,
        op: Option<CompoundOp>,
    },
    /// `name.push(val)`; `exs[x]` is the whole node, for the method's written name when
    /// the name holds no list or the list is full.
    Push {
        root: Src,
        val: Src,
        x: u32,
    },
    /// A call of `__py_call<n>(f, a1, ..)`, the function that calls the function the value
    /// `f` names: when `f` is a text naming one of the plain functions `vals[x]` lists, that
    /// function is called with `a1, ..` straight away, as the dispatcher would call it.
    CallVal {
        x: u32,
        base: u32,
        dst: u32,
    },
    /// `name[key].push(v)`: the value first, then the key, then the place is looked at.
    /// `p` names `[root, key, val]` in the pairs table.
    PushAt {
        p: u32,
        x: u32,
    },
    /// `name.field.push(v)` (`self.items.append(x)`): the value first, then the place is
    /// looked at. `p` names `[root, val, root]` in the pairs table, `name` the field
    /// (docs/DESIGN_V206.md).
    PushField {
        p: u32,
        x: u32,
        name: u32,
    },
    /// `name.field[idx] = val` or `op=` (`self.seen[k] = v`): the value first, then the
    /// index, then the place is looked at. `p` names `[root, idx, val]` in the pairs table
    /// (docs/DESIGN_V206.md).
    IndexSetField {
        p: u32,
        name: u32,
        op: Option<CompoundOp>,
    },
    AddTo {
        dst: u32,
        src: Src,
    },
    ArithTo {
        op: BinOp,
        dst: u32,
        src: Src,
    },
    AddG {
        id: u32,
        src: Src,
    },
    /// [`Op::AddTo`] whose `src` is the whole-number literal `k`.
    AddToK {
        dst: u32,
        src: Src,
        k: i32,
    },
    /// [`Op::AddG`] whose `src` is the whole-number literal `k`.
    AddGK {
        id: u32,
        src: Src,
        k: i32,
    },
    ArithG {
        op: BinOp,
        id: u32,
        src: Src,
    },
    IndexSet {
        root: Src,
        val: Src,
        idx: Src,
        op: Option<CompoundOp>,
    },
    FieldSet {
        root: Src,
        val: Src,
        name: u32,
        op: Option<CompoundOp>,
    },
    /// Fails unless the temporary `t` holds a range bound.
    RangeChk {
        t: u32,
    },
    /// Starts `for var in a..b`: the temporaries at `base` hold the current value, the end
    /// and the passes made.
    ForLoop {
        base: u32,
        var: u32,
        exit: u32,
    },
    ForNext {
        base: u32,
        var: u32,
        body: u32,
    },
    /// Counts a pass of a `while`.
    LoopPass {
        t: u32,
    },
    /// The test at the end of a `while` body: when `a op b` holds, a pass is counted in `t`
    /// as [`Op::LoopPass`] counts it, and the body at `to` runs again.
    LoopCmp {
        op: BinOp,
        t: u16,
        a: Src,
        b: Src,
        to: u32,
    },
    /// Starts `for var in items`: the temporaries at `base` hold the items and the position.
    ForInPrep {
        base: u32,
    },
    ForInNext {
        base: u32,
        var: u32,
        exit: u32,
    },
    /// The end of a `for var in items` body: the next item, if there is one, and the body
    /// at `body` again.
    ForInMore {
        base: u32,
        var: u32,
        body: u32,
    },
    Clear {
        lo: u32,
        hi: u32,
    },
    /// Ends the body with `return`; the temporaries below `hi` are emptied.
    Ret {
        src: Src,
        hi: u32,
    },
    /// Ends the body with the value of its last expression.
    RetVal {
        src: Src,
        hi: u32,
    },
    Out {
        kind: u8,
    },
    /// `dst =` the expression `exs[x]`, evaluated by `eval.rs`.
    Tree {
        dst: u32,
        x: u32,
    },
    /// The statement `sts[x]`, run by `eval.rs`.
    TreeSt {
        x: u32,
    },
    /// `dst =` the method `meths[x]` (one that changes nothing) on what `a` holds.
    Meth {
        dst: u32,
        a: Src,
        x: u32,
    },
    /// `dst = (t0, t1, ..) in a`, the tuple's `n` items in the temporaries at `base`: a map
    /// whose items are whole numbers is asked for the key the tuple would be, with no tuple
    /// made (docs/DESIGN_V177.md); anything else makes the tuple and asks `a` as `Meth` does.
    InTuple {
        dst: u32,
        a: Src,
        base: u32,
        n: u8,
    },
    /// Starts `[item for var in source if cond]`: the temporaries at `base` hold the
    /// source's items (or, with `range`, the range's two ends) and become what the
    /// comprehension walks (`base`, `base + 1`), the list it builds (`base + 2`) and the room
    /// that list is made with (`base + 3`; none with a `cond`).
    CompPrep {
        base: u32,
        range: bool,
        cond: bool,
        /// It builds a map (`{k: v for ...}` of a program read by Python's rules), through
        /// [`Op::CompPut`].
        map: bool,
        /// Two names: `base + 4` takes each element, `base + 5` the values still to come of
        /// a map walked by `.items()` ([`Op::CompSplit`]).
        pairs: bool,
        /// The source is a map's pairs not yet made (what `__pairs(x)` gives): a map is
        /// walked by its keys and values as they are.
        items: bool,
        /// With `items`, the source is the target of `.items()`, which anything but a map
        /// is still given.
        meth: bool,
        /// What is made of `[key, element]` pairs ([`Op::CompKey`]): 0 nothing (a list or a
        /// map), [`BY_SORT`], [`BY_MAX`] or [`BY_MIN`].
        by: u8,
    },
    /// The first element of a comprehension in `var`, or on to `exit` when there is none.
    CompNext {
        base: u32,
        var: u32,
        exit: u32,
    },
    /// The next element in `var` and on to `body`, or on when there is none.
    CompMore {
        base: u32,
        var: u32,
        body: u32,
    },
    /// The element made in the temporary `t` joins the list the comprehension builds.
    CompPush {
        base: u32,
        t: u32,
    },
    /// The key in the temporary `t` gets the value in `t + 1` in the map the comprehension
    /// builds, as `m[k] = v` stores it.
    CompPut {
        base: u32,
        t: u32,
    },
    /// `a, b =` the pair in the temporary `t`, for `[.. for a, b in pairs]`; `t` is emptied.
    /// When `t + 1` holds the values of a map still to come (last first), `t` holds the key
    /// and the value is taken from there.
    CompSplit {
        t: u32,
        a: u32,
        b: u32,
    },
    /// The key in the temporary `t` joins the keys at `base + 2`, the element in `t + 1`
    /// the elements at `x`, for `xs by key`, `sorted(xs, key=f)`, `max(xs, key=f)`.
    CompKey {
        base: u32,
        t: u32,
        x: u32,
    },
    /// `dst =` what the keys at `base + 2` and the elements at `x` make, as `by` says; the
    /// temporaries are emptied.
    CompByEnd {
        base: u32,
        dst: u32,
        x: u32,
        by: u8,
    },
    /// `dst =` the record `recs[x]` makes, its given fields taken out of the temporaries
    /// from `base` in the order they were written.
    Rec {
        dst: u32,
        base: u32,
        x: u32,
    },
    /// The value in the temporary `t` becomes the text `print` shows of it.
    Show {
        t: u32,
    },
    /// `print` of the `n` texts from `base`, taken out of them: one line; `dst = ()`.
    PrintLine {
        base: u32,
        n: u32,
        dst: u32,
    },
    /// `dst =` the list the comprehension built; its temporaries are emptied.
    CompEnd {
        base: u32,
        dst: u32,
    },
    /// `dst =` a list of the `n` values in the temporaries from `base`.
    ListNew {
        dst: u32,
        base: u32,
        n: u32,
        /// One of Python's tuples.
        tuple: bool,
    },
    /// `dst =` a map of the keys `keys[x]` (literals, in the order written) and the values
    /// in the temporaries from `base`.
    MapNew {
        dst: u32,
        base: u32,
        x: u32,
    },
    /// `dst =` the method `muts[x]`, one that changes its target, on the name `root`; its
    /// arguments are in temporaries.
    MutM {
        dst: u32,
        root: Src,
        x: u32,
    },
    /// `dst =` the method `muts[x]` on the list in a field of the name: `self.stack.pop()`.
    /// `p` names `[root, field, root]` in the pairs table, the field a text constant
    /// (docs/DESIGN_V206.md).
    MutMField {
        dst: u32,
        x: u32,
        p: u32,
    },
}

const _: () = assert!(std::mem::size_of::<Op>() == 16);

/// A `try` whose body is the instructions `start..end`.
struct Handler {
    start: u32,
    end: u32,
    target: u32,
    /// The first temporary the body may have left a value in.
    tmp: u32,
    /// The places the body and the blocks inside it bind.
    lo: Slot,
    hi: Slot,
    err: Option<Slot>,
    recover_only: bool,
}

/// A call that takes the item `root[idx]` of a list for its last parameter and gives it back.
pub(crate) struct Lend {
    pub(crate) f: u32,
    /// As in [`Op::Call`].
    pub(crate) rel: u16,
    pub(crate) argc: u32,
    pub(crate) root: VarRef,
    name: Box<str>,
    /// The index: a literal, a name of the body or a temporary that lives through the call.
    pub(crate) idx: Src,
    /// `true` when the whole name is lent (`acc.deposit(5)`, a method of a class), not an
    /// item of it; `idx` is then not read.
    pub(crate) whole: bool,
    /// The argument the item goes into: the last one for an item.
    pub(crate) pos: u32,
}

/// What [`Op::CallVal`] calls: the dispatcher `f` and the functions its plain arms call.
/// `carry` are the arms for a function that holds one value (a function written inside
/// another and given out, `[name, value]`): the function takes that value, then the `n`
/// arguments of the call.
pub(crate) struct CallVal {
    pub(crate) f: u32,
    pub(crate) rel: u16,
    pub(crate) names: Box<[(Box<str>, u32)]>,
    pub(crate) carry: Box<[(Box<str>, u32)]>,
    pub(crate) n: u32,
}

#[cfg_attr(
    not(all(feature = "jit", not(target_arch = "wasm32"))),
    allow(dead_code)
)]
impl CallVal {
    /// The arm the value at `slot` names: its position, counted from 1; 0 when the value
    /// names none and the dispatcher is called.
    pub(crate) fn pick(&self, slot: &Value) -> usize {
        match slot {
            Value::Str(name) => {
                let name = name.as_str();
                self.names
                    .iter()
                    .position(|(n, _)| same_name(n, name))
                    .map_or(0, |at| at + 1)
            }
            Value::List(items) if !self.carry.is_empty() && items.len() == 2 => {
                match items.items().item(0) {
                    Some(crate::list::ItemRef::Value(Value::Str(name))) => {
                        let name = name.as_str();
                        self.carry
                            .iter()
                            .position(|(n, _)| same_name(n, name))
                            .map_or(0, |at| self.names.len() + at + 1)
                    }
                    _ => 0,
                }
            }
            _ => 0,
        }
    }

    /// The function a call through the value at `slot` goes to, and where its frame
    /// starts, for a call at `base`.
    pub(crate) fn target(&self, slot: &Value, base: u32) -> (u32, u32) {
        match self.pick(slot) {
            0 => (self.f, base),
            at if at <= self.names.len() => (self.names[at - 1].1, base + 1),
            at => (self.carry[at - 1 - self.names.len()].1, base + 1),
        }
    }

    /// [`CallVal::pick`] for the call at `base` of the frame `slots`, with the frame made
    /// ready for the arm: for a function that holds a value, the arguments move up one
    /// place and the value goes before them, the function value staying where it is. 0
    /// (the dispatcher) when the frame has no room for that.
    pub(crate) fn pick_ready(&self, slots: &mut [Value], base: usize) -> usize {
        let at = self.pick(&slots[base]);
        if at <= self.names.len() {
            return at;
        }
        let n = self.n as usize;
        if base + n + 2 > slots.len() {
            return 0;
        }
        let held = match &slots[base] {
            Value::List(items) => items.get(1).unwrap_or(Value::Unit),
            _ => return 0,
        };
        for k in (0..n).rev() {
            let v = std::mem::replace(&mut slots[base + 1 + k], Value::Unit);
            put(&mut slots[base + 2 + k], v);
        }
        put(&mut slots[base + 1], held);
        at
    }
}

/// Whether two names of functions are the same: they are short, so byte by byte, with no
/// call out.
#[inline(always)]
fn same_name(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x == y)
}

/// The arms `if f[0] == "name": return name(f[1], a1, .., an)` of a dispatcher's
/// `if type(f) == "List":`, for functions that hold one value, as names and functions.
fn carry_arms(fc: &FnCode) -> Vec<(Box<str>, u32)> {
    let mut out = Vec::new();
    if !fc.name.starts_with("__py_call") || fc.nparams == 0 {
        return out;
    }
    let is_at = |e: &Ex, k: i64| match e {
        Ex::Index(pair) => matches!(&**pair, [Ex::Local(0), Ex::Const(Value::Int(i))] if *i == k),
        Ex::IndexVar(VarRef::Local(0), i) => matches!(&**i, Ex::Const(Value::Int(i)) if *i == k),
        _ => false,
    };
    for st in fc.body.iter() {
        let StKind::If(_, _, otherwise) = &st.kind else {
            continue;
        };
        let [St {
            kind: StKind::If(_, then, _),
            ..
        }] = &*otherwise.stmts
        else {
            break;
        };
        for arm in then.stmts.iter() {
            let StKind::If(Ex::Bin(BinOp::Eq, pair), body, otherwise) = &arm.kind else {
                continue;
            };
            let [head, Ex::Const(Value::Str(name))] = &**pair else {
                continue;
            };
            if !is_at(head, 0) || !otherwise.stmts.is_empty() {
                continue;
            }
            let [St {
                kind: StKind::Return(Some(Ex::CallFn(c))),
                ..
            }] = &*body.stmts
            else {
                continue;
            };
            let holds_one = c.args.len() == fc.nparams
                && is_at(&c.args[0], 1)
                && c.args[1..]
                    .iter()
                    .enumerate()
                    .all(|(i, a)| matches!(a, Ex::Local(s) if *s as usize == i + 1));
            if holds_one {
                out.push((name.as_str().into(), c.f));
            }
        }
        break;
    }
    out
}

impl CallVal {
    /// Undoes [`CallVal::pick_ready`] for an arm whose function holds a value: the held
    /// value goes and the arguments move back down one place.
    #[cfg_attr(
        not(all(feature = "jit", not(target_arch = "wasm32"))),
        allow(dead_code)
    )]
    pub(crate) fn unready(&self, slots: &mut [Value], base: usize) {
        let n = self.n as usize;
        if base + n + 2 > slots.len() {
            return;
        }
        for k in 0..n {
            let v = std::mem::replace(&mut slots[base + 2 + k], Value::Unit);
            put(&mut slots[base + 1 + k], v);
        }
        put(&mut slots[base + 1 + n], Value::Unit);
    }
}

/// [`Op::CallVal`] through a function that holds a value: the function, with its frame made
/// ready at `base + 1`; `None` leaves the call to the dispatcher.
#[inline(never)]
fn call_val_carry(cv: &CallVal, slots: &mut [Value], base: usize) -> Option<u32> {
    match cv.pick_ready(slots, base) {
        at if at > cv.names.len() => Some(cv.carry[at - 1 - cv.names.len()].1),
        _ => None,
    }
}

/// For a dispatcher `__py_call<n>` (written by `habit_lift.rs`): the arms `if f == "name":
/// return name(a1, .., an)` inside its `if type(f) == "String":`, as names and functions.
fn dispatch_arms(fc: &FnCode) -> Vec<(Box<str>, u32)> {
    let mut out = Vec::new();
    if !fc.name.starts_with("__py_call") || fc.nparams == 0 {
        return out;
    }
    for st in fc.body.iter() {
        let StKind::If(_, then, _) = &st.kind else {
            continue;
        };
        for arm in then.stmts.iter() {
            let StKind::If(Ex::Bin(BinOp::Eq, pair), body, otherwise) = &arm.kind else {
                continue;
            };
            let [Ex::Local(0), Ex::Const(Value::Str(name))] = &**pair else {
                continue;
            };
            if !otherwise.stmts.is_empty() || matches!(name.as_str(), "String" | "List") {
                continue;
            }
            let [St {
                kind: StKind::Return(Some(Ex::CallFn(c))),
                ..
            }] = &*body.stmts
            else {
                continue;
            };
            let passes_on = c.args.len() + 1 == fc.nparams
                && c.args
                    .iter()
                    .enumerate()
                    .all(|(i, a)| matches!(a, Ex::Local(s) if *s as usize == i + 1));
            if passes_on {
                out.push((name.as_str().into(), c.f));
            }
        }
        break;
    }
    out
}

/// `((a % k) + k) % k` with one whole-number literal `k` from 1 to 2^30 in all three
/// places: `a` and `k`.
pub(crate) fn floored_rem(pair: &[Ex; 2]) -> Option<(&Ex, i32)> {
    let lit = |e: &Ex| match e {
        Ex::Const(Value::Int(k)) if (1..=1 << 30).contains(k) => Some(*k as i32),
        _ => None,
    };
    let k = lit(&pair[1])?;
    let Ex::Bin(BinOp::Add, sum) = &pair[0] else {
        return None;
    };
    let Ex::Bin(BinOp::Rem, rem) = &sum[0] else {
        return None;
    };
    (lit(&sum[1]) == Some(k) && lit(&rem[1]) == Some(k)).then_some((&rem[0], k))
}

/// `((x % b) + b) % b` with the same name or literal `b` in all three places: `x % b` and
/// `b`.
pub(crate) fn floored_rem_any(pair: &[Ex; 2]) -> Option<(&Ex, &Ex)> {
    let Ex::Bin(BinOp::Add, sum) = &pair[0] else {
        return None;
    };
    let Ex::Bin(BinOp::Rem, rem) = &sum[0] else {
        return None;
    };
    let plain = match &pair[1] {
        Ex::Local(_) | Ex::Global(_) | Ex::Const(_) => true,
        Ex::Neg(x) => matches!(**x, Ex::Const(_)),
        _ => false,
    };
    (plain && same_ex(&rem[1], &pair[1]) && same_ex(&sum[1], &pair[1]))
        .then_some((&sum[0], &pair[1]))
}

/// `(r + b) % b` for a remainder `r = x % b` that is not two whole numbers: Python's
/// remainder of a `Float` without the rounding of `+ b`, `0.0` signed as `b`; anything else
/// step by step as the two instructions would work it out.
#[inline(never)]
pub(crate) fn mod_fix_general(r: Value, b: Value) -> Result<Value, LangError> {
    let float = |v: &Value| match v {
        Value::Float(x) => Some(*x),
        Value::Int(n) => Some(*n as f64),
        _ => None,
    };
    if let (Value::Float(x), Some(y)) = (&r, float(&b)) {
        let (x, y) = (*x, y);
        return Ok(Value::Float(if x != 0.0 && (x < 0.0) != (y < 0.0) {
            x + y
        } else if x == 0.0 {
            0f64.copysign(y)
        } else {
            x
        }));
    }
    let sum = bin_general(BinOp::Add, r, b.clone())?;
    bin_general(BinOp::Rem, sum, b)
}

/// `(a - ((a % k) + k) % k) / k` with one literal `k` from 1 to 2^30 and the same `a` in
/// both places: `a` and `k`.
pub(crate) fn floored_div(pair: &[Ex; 2]) -> Option<(&Ex, i32)> {
    let Ex::Const(Value::Int(k)) = &pair[1] else {
        return None;
    };
    let Ex::Bin(BinOp::Sub, diff) = &pair[0] else {
        return None;
    };
    let Ex::Bin(BinOp::Rem, rem) = &diff[1] else {
        return None;
    };
    let (inner, k2) = floored_rem(rem)?;
    (i64::from(k2) == *k && same_ex(&diff[0], inner)).then_some((inner, k2))
}

/// Whether two parts of an expression are written the same and read nothing that could
/// change between them: names, literals and arithmetic on them.
fn same_ex(x: &Ex, y: &Ex) -> bool {
    match (x, y) {
        (Ex::Local(a), Ex::Local(b)) => a == b,
        (Ex::Global(a), Ex::Global(b)) => a == b,
        (Ex::Const(Value::Int(a)), Ex::Const(Value::Int(b))) => a == b,
        (Ex::Const(Value::Float(a)), Ex::Const(Value::Float(b))) => a.to_bits() == b.to_bits(),
        (Ex::Neg(a), Ex::Neg(b)) => same_ex(a, b),
        (Ex::Bin(o1, p), Ex::Bin(o2, q)) => {
            o1 == o2 && same_ex(&p[0], &q[0]) && same_ex(&p[1], &q[1])
        }
        _ => false,
    }
}

/// Python's `l // k` for a value `l` that is no whole number: CPython's quotient of a
/// `Float` (`pyrt::float_floor_div`); anything else step by step as the five instructions
/// would work it out.
#[inline(never)]
pub(crate) fn floored_div_general(l: Value, k: i64) -> Result<Value, LangError> {
    if let Value::Float(x) = l {
        return Ok(Value::Float(crate::pyrt::float_floor_div(x, k as f64)));
    }
    let m = floored_rem_general(l.clone(), k)?;
    let diff = bin_general(BinOp::Sub, l, m)?;
    bin_general(BinOp::Div, diff, Value::Int(k))
}

/// `((l % k) + k) % k` for a value `l` that is no whole number: Python's remainder of a
/// `Float` in one step, exact where `+ k` would lose its low digits (docs/DESIGN_V152.md);
/// anything else step by step as the three instructions would work it out.
#[inline(never)]
pub(crate) fn floored_rem_general(l: Value, k: i64) -> Result<Value, LangError> {
    if let Value::Float(x) = l {
        let r = x % k as f64;
        return Ok(Value::Float(if r < 0.0 { r + k as f64 } else { r + 0.0 }));
    }
    let step = |op: BinOp, l: Value| -> Result<Value, LangError> {
        let r = Value::Int(k);
        if let (Value::Int(x), Value::Int(y)) = (&l, &r) {
            if let Some(val) = int_op(op, *x, *y) {
                return Ok(val);
            }
        }
        match number_op(op, &l, &r) {
            Some(val) => Ok(val),
            None => bin_general(op, l, r),
        }
    };
    let r1 = step(BinOp::Rem, l)?;
    let r2 = step(BinOp::Add, r1)?;
    step(BinOp::Rem, r2)
}

/// Answers of [`AhsareInterpreter::vm_fast`].
#[cfg_attr(
    not(all(feature = "jit", not(target_arch = "wasm32"))),
    allow(dead_code)
)]
pub(crate) const FAST_DONE: u64 = 0;
#[cfg_attr(
    not(all(feature = "jit", not(target_arch = "wasm32"))),
    allow(dead_code)
)]
pub(crate) const FAST_NEXT: u64 = 1;
#[cfg_attr(
    not(all(feature = "jit", not(target_arch = "wasm32"))),
    allow(dead_code)
)]
pub(crate) const FAST_SLOW: u64 = 2;

/// Kinds of instruction [`AhsareInterpreter::vm_fast`] has a fast case for: machine code
/// calls a function made for the one kind, so that it holds only that case.
#[cfg_attr(
    not(all(feature = "jit", not(target_arch = "wasm32"))),
    allow(dead_code)
)]
pub(crate) const FK_LOAD: u8 = 0;
#[cfg_attr(
    not(all(feature = "jit", not(target_arch = "wasm32"))),
    allow(dead_code)
)]
pub(crate) const FK_INDEX: u8 = 1;
#[cfg_attr(
    not(all(feature = "jit", not(target_arch = "wasm32"))),
    allow(dead_code)
)]
pub(crate) const FK_LEN: u8 = 2;
#[cfg_attr(
    not(all(feature = "jit", not(target_arch = "wasm32"))),
    allow(dead_code)
)]
pub(crate) const FK_ISET: u8 = 3;
#[cfg_attr(
    not(all(feature = "jit", not(target_arch = "wasm32"))),
    allow(dead_code)
)]
pub(crate) const FK_PUSH: u8 = 4;
#[cfg_attr(
    not(all(feature = "jit", not(target_arch = "wasm32"))),
    allow(dead_code)
)]
pub(crate) const FK_CALLB: u8 = 5;
#[cfg_attr(
    not(all(feature = "jit", not(target_arch = "wasm32"))),
    allow(dead_code)
)]
pub(crate) const FK_STRNEW: u8 = 6;
#[cfg_attr(
    not(all(feature = "jit", not(target_arch = "wasm32"))),
    allow(dead_code)
)]
pub(crate) const FK_STRADD: u8 = 7;
#[cfg_attr(
    not(all(feature = "jit", not(target_arch = "wasm32"))),
    allow(dead_code)
)]
pub(crate) const FK_BUMP: u8 = 8;
#[cfg_attr(
    not(all(feature = "jit", not(target_arch = "wasm32"))),
    allow(dead_code)
)]
pub(crate) const FK_METH: u8 = 9;
#[cfg_attr(
    not(all(feature = "jit", not(target_arch = "wasm32"))),
    allow(dead_code)
)]
pub(crate) const FK_FORIN: u8 = 10;
#[cfg_attr(
    not(all(feature = "jit", not(target_arch = "wasm32"))),
    allow(dead_code)
)]
pub(crate) const FK_CMP: u8 = 11;
#[cfg_attr(
    not(all(feature = "jit", not(target_arch = "wasm32"))),
    allow(dead_code)
)]
pub(crate) const FK_SETG: u8 = 12;
#[cfg_attr(
    not(all(feature = "jit", not(target_arch = "wasm32"))),
    allow(dead_code)
)]
pub(crate) const FK_COMP: u8 = 13;
#[cfg_attr(
    not(all(feature = "jit", not(target_arch = "wasm32"))),
    allow(dead_code)
)]
pub(crate) const FK_CPUSH: u8 = 14;
#[cfg_attr(
    not(all(feature = "jit", not(target_arch = "wasm32"))),
    allow(dead_code)
)]
pub(crate) const FK_NEW: u8 = 15;
#[cfg_attr(
    not(all(feature = "jit", not(target_arch = "wasm32"))),
    allow(dead_code)
)]
pub(crate) const FK_MUT: u8 = 16;
#[cfg_attr(
    not(all(feature = "jit", not(target_arch = "wasm32"))),
    allow(dead_code)
)]
pub(crate) const FK_TRUTH: u8 = 17;
#[cfg_attr(
    not(all(feature = "jit", not(target_arch = "wasm32"))),
    allow(dead_code)
)]
pub(crate) const FK_PUSHAT: u8 = 18;
#[cfg_attr(
    not(all(feature = "jit", not(target_arch = "wasm32"))),
    allow(dead_code)
)]
pub(crate) const FK_FIELD: u8 = 19;
#[cfg_attr(
    not(all(feature = "jit", not(target_arch = "wasm32"))),
    allow(dead_code)
)]
pub(crate) const FK_BIN: u8 = 20;

/// The fast-case kind of `op`, if it has one.
#[cfg_attr(
    not(all(feature = "jit", not(target_arch = "wasm32"))),
    allow(dead_code)
)]
pub(crate) fn fast_kind(op: &Op) -> Option<u8> {
    Some(match op {
        Op::Load { .. } => FK_LOAD,
        Op::Index { .. } => FK_INDEX,
        Op::Len { .. } => FK_LEN,
        Op::IndexSet { op: None, .. } | Op::IndexSetField { op: None, .. } => FK_ISET,
        Op::Push { .. } => FK_PUSH,
        Op::CallB { .. } => FK_CALLB,
        Op::StrNew { .. } => FK_STRNEW,
        Op::StrAdd { .. } => FK_STRADD,
        Op::MapBump { .. } | Op::SdPush { .. } => FK_BUMP,
        Op::Meth { .. } => FK_METH,
        Op::ForInNext { .. } | Op::ForInMore { .. } => FK_FORIN,
        Op::JmpCmp { .. } | Op::JmpCmpNot { .. } => FK_CMP,
        Op::SetG { .. } | Op::LetG { .. } => FK_SETG,
        Op::CompNext { .. } | Op::CompMore { .. } => FK_COMP,
        Op::CompPush { .. } | Op::CompPut { .. } | Op::CompSplit { .. } | Op::CompKey { .. } => {
            FK_CPUSH
        }
        Op::ListNew { .. } | Op::MapNew { .. } => FK_NEW,
        Op::MutM { .. } => FK_MUT,
        Op::JmpIf { .. } | Op::JmpIfNot { .. } => FK_TRUTH,
        Op::PushAt { .. } | Op::PushField { .. } => FK_PUSHAT,
        Op::Field { .. } | Op::FieldSet { op: None, .. } | Op::Rec { .. } => FK_FIELD,
        Op::Bin { .. } => FK_BIN,
        _ => return None,
    })
}
/// The quick form of a built-in call ([`Op::CallB`]): none.
#[cfg_attr(
    not(all(feature = "jit", not(target_arch = "wasm32"))),
    allow(dead_code)
)]
pub(crate) const QUICK_NONE_PUB: u8 = QUICK_NONE;

/// What [`Op::SdPush`] works on: the map's place, and the call's frame, whose first slot
/// is left for the map and whose next three hold the key, the default and the value. A
/// `test` other than [`TEST_NONE`] is a text test of the library instead (`s.isalpha()`,
/// `__py_isalpha(s)`): its one argument is in the frame's first slot and `root` is unused.
pub(crate) struct Group {
    pub(crate) root: Src,
    pub(crate) base: u32,
    pub(crate) dst: u32,
    pub(crate) test: u8,
}

/// [`Group::test`]: `m.setdefault(k, d).append(v)`.
pub(crate) const TEST_NONE: u8 = 0;
const TEST_DIGIT: u8 = 1;
const TEST_ALPHA: u8 = 2;
const TEST_ALNUM: u8 = 3;
const TEST_SPACE: u8 = 4;
const TEST_UPPER: u8 = 5;
const TEST_LOWER: u8 = 6;

/// The text test a call of the library's helper `name` makes, answered in place for an
/// ASCII text (every other value goes to the helper).
fn text_test_of(name: &str) -> Option<u8> {
    Some(match name {
        "__py_isdigit" => TEST_DIGIT,
        "__py_isalpha" => TEST_ALPHA,
        "__py_isalnum" => TEST_ALNUM,
        "__py_isspace" => TEST_SPACE,
        "__py_isupper" => TEST_UPPER,
        "__py_islower" => TEST_LOWER,
        _ => return None,
    })
}

/// What the helper (habit_prelude.txt) answers for an ASCII text `s`: `isdigit` holds only
/// "0123456789", `isspace` only " \t\n\r", a letter is what has two cases.
fn text_test(test: u8, s: &[u8]) -> bool {
    let has = |f: fn(&u8) -> bool| s.iter().any(f);
    let all = |f: fn(&u8) -> bool| !s.is_empty() && s.iter().all(f);
    match test {
        TEST_DIGIT => all(u8::is_ascii_digit),
        TEST_ALPHA => all(u8::is_ascii_alphabetic),
        TEST_ALNUM => all(u8::is_ascii_alphanumeric),
        TEST_SPACE => all(|c| matches!(c, b' ' | b'\t' | b'\n' | b'\r')),
        TEST_UPPER => has(u8::is_ascii_uppercase) && !has(u8::is_ascii_lowercase),
        _ => has(u8::is_ascii_lowercase) && !has(u8::is_ascii_uppercase),
    }
}

/// [`Op::SdPush`] in place: `true` when it was done (the key's list grew, or a new key got
/// the default with the value in it); `false` leaves everything as it was.
#[inline]
fn group_push(map: &mut std::sync::Arc<crate::dict::Dict>, slots: &mut [Value], b: usize) -> bool {
    if !matches!(&slots[b + 1], Value::Str(key) if !key.starts_with(crate::map_keys::MARK))
        || !matches!(slots[b + 2], Value::List(_))
    {
        return false;
    }
    let Some(map) = crate::value::may_change(map) else {
        return false;
    };
    let Value::Str(key) = std::mem::replace(&mut slots[b + 1], Value::Unit) else {
        unreachable!("a text, looked at above")
    };
    match map.get_mut(key.as_str()) {
        Some(Value::List(items)) => {
            let v = std::mem::replace(&mut slots[b + 3], Value::Unit);
            items.items_mut().push(v);
        }
        Some(_) => {
            slots[b + 1] = Value::Str(key);
            return false;
        }
        None => {
            let v = std::mem::replace(&mut slots[b + 3], Value::Unit);
            let mut fresh = std::mem::replace(&mut slots[b + 2], Value::Unit);
            if let Value::List(items) = &mut fresh {
                items.items_mut().push(v);
            }
            map.insert(key, fresh);
        }
    }
    clear(slots, (b + 1) as Slot, (b + 4) as Slot);
    true
}

/// What [`Op::MapBump`] works on.
pub(crate) struct Bump {
    pub(crate) root: Src,
    pub(crate) key: Src,
    /// `m[(a, b)] = m.get((a, b), d) op n`: the names of the tuple key, in order; empty for
    /// the key `key` (docs/DESIGN_V198.md).
    tuple: Box<[Src]>,
    op: BinOp,
    rhs: i64,
    /// A name `n` stands for, read when the statement runs: it must hold a whole number
    /// (docs/DESIGN_V198.md).
    rhs_name: Option<Src>,
    /// The whole number the `else` side gives for a key the map has not, when it is one.
    miss: Option<i64>,
}

/// Item `at` of the list a `for` loop walks (whole values there): moved out when the loop
/// holds the only copy, copied otherwise.
#[inline]
fn loop_item(list: &mut Value, at: usize) -> Value {
    match list {
        Value::List(items) => match items.take_sole(at) {
            Some(item) => item,
            None => items.get(at).unwrap_or(Value::Unit),
        },
        _ => Value::Unit,
    }
}

/// `m[k] = (m[k] else miss) op rhs` on a map that may change in place and a text key: done
/// (`true`) when the key holds a whole number, or is new and the `else` side is one.
#[inline]
fn bump_held(
    bump: &Bump,
    rhs: i64,
    map: &mut std::sync::Arc<crate::dict::Dict>,
    key: &crate::Text,
) -> bool {
    if key.starts_with(crate::map_keys::MARK) {
        return false;
    }
    let Some(map) = crate::value::may_change(map) else {
        return false;
    };
    match map.get_mut(key.as_str()) {
        Some(Value::Int(n)) => match int_op(bump.op, *n, rhs) {
            Some(Value::Int(sum)) => {
                *n = sum;
                true
            }
            _ => false,
        },
        Some(_) => false,
        None => match bump.miss.and_then(|d| int_op(bump.op, d, rhs)) {
            Some(sum @ Value::Int(_)) => {
                map.insert(key.clone(), sum);
                true
            }
            _ => false,
        },
    }
}

/// [`bump_held`] for the key the bump names: a text, or a tuple of whole numbers, whose key
/// is written once and searched for once.
#[inline]
fn bump_any(
    bump: &Bump,
    map: &mut std::sync::Arc<crate::dict::Dict>,
    script: &[Option<Value>],
    slots: &[Value],
    consts: &[Value],
) -> bool {
    let rhs = match bump.rhs_name {
        None => bump.rhs,
        Some(src) => match peek(script, slots, consts, src) {
            Some(Value::Int(n)) => *n,
            _ => return false,
        },
    };
    if bump.tuple.is_empty() {
        return match peek(script, slots, consts, bump.key) {
            Some(Value::Str(key)) => bump_held(bump, rhs, map, key),
            // A whole-number key, searched for as its number.
            Some(Value::Int(key)) => {
                let Some(map) = crate::value::may_change(map) else {
                    return false;
                };
                match map.find_int(*key) {
                    Some(at) => match map.value_at_mut(at) {
                        Some(Value::Int(n)) => match int_op(bump.op, *n, rhs) {
                            Some(Value::Int(sum)) => {
                                *n = sum;
                                true
                            }
                            _ => false,
                        },
                        _ => false,
                    },
                    None => match bump.miss.and_then(|d| int_op(bump.op, d, rhs)) {
                        Some(sum @ Value::Int(_)) => {
                            map.put_int(*key, sum);
                            true
                        }
                        _ => false,
                    },
                }
            }
            _ => false,
        };
    }
    let mut ns = [0i64; 4];
    for (n, src) in ns.iter_mut().zip(bump.tuple.iter()) {
        match peek(script, slots, consts, *src) {
            Some(Value::Int(v)) => *n = *v,
            _ => return false,
        }
    }
    let Some(map) = crate::value::may_change(map) else {
        return false;
    };
    crate::map_keys::with_int_tuple_key(ns[..bump.tuple.len()].iter().copied(), |k| {
        match map.find_formless(k) {
            Some(at) => match map.value_at_mut(at) {
                Some(Value::Int(n)) => match int_op(bump.op, *n, rhs) {
                    Some(Value::Int(sum)) => {
                        *n = sum;
                        true
                    }
                    _ => false,
                },
                _ => false,
            },
            None => match bump.miss.and_then(|d| int_op(bump.op, d, rhs)) {
                Some(sum @ Value::Int(_)) => {
                    let at = map.place_formless(k);
                    if let Some(slot) = map.value_at_mut(at) {
                        *slot = sum;
                    }
                    true
                }
                _ => false,
            },
        }
    })
}

/// One body as an instruction list.
pub(crate) struct VmCode {
    pub(crate) ops: Box<[Op]>,
    /// Per instruction: the line of the innermost statement around it, 0 for none.
    pub(crate) lines: Box<[u32]>,
    pub(crate) consts: Box<[Value]>,
    /// Expressions left to `eval.rs`, each with its nesting level in the body.
    exs: Box<[(Ex, u32)]>,
    sts: Box<[(St, u32)]>,
    pub(crate) bcalls: Box<[(Box<str>, u32, u8)]>,
    pub(crate) lends: Box<[Lend]>,
    pub(crate) bumps: Box<[Bump]>,
    pub(crate) groups: Box<[Group]>,
    pub(crate) pairs: Box<[[Src; 3]]>,
    pub(crate) vals: Box<[CallVal]>,
    pub(crate) meths: Box<[Meth]>,
    pub(crate) keys: Box<[MapKeys]>,
    /// The records made by [`Op::Rec`].
    recs: Box<[RecMake]>,
    pub(crate) muts: Box<[MutCall]>,
    lits: Box<[Box<str>]>,
    pub(crate) fields: Box<[Arc<str>]>,
    handlers: Box<[Handler]>,
    pub(crate) nslots: Slot,
    /// Which body the list is: the function's number plus one, 0 for any other body. An
    /// error shows the names of this body only (`fault.rs`).
    pub(crate) unit: u32,
    /// The frame and the temporaries.
    pub(crate) frame: usize,
    /// The deepest nesting level, counted from the body's statements, of any node the list
    /// covers itself.
    pub(crate) dmax: usize,
    /// Straight-line work only (`return a + b`): no jump, call or loop. A value call
    /// ([`Op::CallVal`]) runs such a body here, as machine code would gain less than
    /// entering it costs.
    pub(crate) small: bool,
    /// The list as machine code, once it has run often enough (`vmjit.rs`).
    pub(crate) jit: crate::vmjit::JitCell,
}

// ----- building -----------------------------------------------------------------------------

/// A node deeper than this below its body is left to `eval.rs`, so building a list never
/// needs a deep native stack.
const DEPTH_CAP: usize = 120;

type Label = u32;

struct Loop {
    brk: Label,
    next: Label,
    /// The blocks open when the loop's body began, the body's own included.
    mark: usize,
}

struct Builder<'c> {
    fns: &'c [FnCode],
    models: &'c [crate::resolve::ModelCode],
    recs: Vec<RecMake>,
    ops: Vec<Op>,
    lines: Vec<u32>,
    consts: Vec<Value>,
    exs: Vec<(Ex, u32)>,
    sts: Vec<(St, u32)>,
    bcalls: Vec<(Box<str>, u32, u8)>,
    lends: Vec<Lend>,
    bumps: Vec<Bump>,
    groups: Vec<Group>,
    pairs: Vec<[Src; 3]>,
    vals: Vec<CallVal>,
    meths: Vec<Meth>,
    keys: Vec<MapKeys>,
    muts: Vec<MutCall>,
    lits: Vec<Box<str>>,
    fields: Vec<Arc<str>>,
    handlers: Vec<Handler>,
    labels: Vec<u32>,
    nslots: u32,
    top: u32,
    max_top: u32,
    dmax: usize,
    line: u32,
    /// The body holds a call that changes a place it is given: a name read before such a
    /// call is copied at once.
    lendy: bool,
    blocks: Vec<(Slot, Slot)>,
    loops: Vec<Loop>,
    /// Instructions that are worth a list.
    native: usize,
    fail: bool,
    /// While the body of an `else` function is built into its caller: what stands for each
    /// of its parameters.
    map: Option<Vec<Src>>,
}

fn trivial(e: &Ex) -> bool {
    matches!(e, Ex::Const(_) | Ex::Local(_) | Ex::Global(_))
}

/// Whether working out `e` changes nothing: names, literals and operators on them. It may
/// still fail (a division by zero, a name that stands for nothing).
fn pure(e: &Ex) -> bool {
    match e {
        Ex::Const(_) | Ex::Local(_) | Ex::Global(_) => true,
        Ex::Neg(inner) => pure(inner),
        Ex::Bin(_, pair) => pure(&pair[0]) && pure(&pair[1]),
        _ => false,
    }
}

/// Whether the statements hold a call that can change a place of the frame.
fn lendy_sts(stmts: &[St]) -> bool {
    stmts.iter().any(|st| match &st.kind {
        StKind::Set(_, e)
        | StKind::AddLocal(_, e)
        | StKind::OpLocal(_, _, e)
        | StKind::LetScript(_, e)
        | StKind::AssignGlobal(_, e)
        | StKind::OpGlobal(_, _, e)
        | StKind::Raise(e)
        | StKind::Expr(e)
        | StKind::ExprTail(e) => lendy(e),
        StKind::LentStore(s) => lendy(&s.value),
        StKind::AddGlobal(a) => lendy(&a.rhs) || a.general.as_ref().is_some_and(lendy),
        StKind::IndexSet(s) => lendy(&s.value) || lendy(&s.index) || lendy_place(&s.place),
        StKind::FieldSet(s) => lendy(&s.value) || lendy_place(&s.place),
        StKind::If(c, a, b) => lendy(c) || lendy_sts(&a.stmts) || lendy_sts(&b.stmts),
        StKind::Try(t) => lendy_sts(&t.body.stmts) || lendy_sts(&t.handler.stmts),
        StKind::While(c, body) => lendy(c) || lendy_sts(&body.stmts),
        StKind::ForRange(f) => lendy(&f.start) || lendy(&f.end) || lendy_sts(&f.body.stmts),
        StKind::ForIn(f) => lendy(&f.iter) || lendy_sts(&f.body.stmts),
        StKind::Return(e) => e.as_ref().is_some_and(lendy),
        StKind::Break | StKind::Continue => false,
    })
}

fn lendy_place(place: &Place) -> bool {
    place.steps.iter().any(|step| match step {
        StepEx::Index(e) => lendy(e),
        StepEx::Field(_) => false,
    })
}

fn lendy(e: &Ex) -> bool {
    match e {
        Ex::Const(_) | Ex::Local(_) | Ex::Global(_) | Ex::Ovr(_) | Ex::Unknown(_) => false,
        Ex::FieldVar(..) | Ex::Len(..) => false,
        Ex::Interp(parts) => parts.iter().any(|part| match part {
            IPart::Lit(_) => false,
            IPart::Ex(e) => lendy(e),
        }),
        Ex::Neg(e) | Ex::Not(e) | Ex::Secret(e) | Ex::IndexVar(_, e) | Ex::Field(e, _) => lendy(e),
        Ex::Bin(_, pair) => lendy(&pair[0]) || lendy(&pair[1]),
        Ex::And(pair) | Ex::Or(pair) | Ex::Range(pair) | Ex::Index(pair) => {
            lendy(&pair[0]) || lendy(&pair[1])
        }
        Ex::Print(items) | Ex::List(items) | Ex::Tuple(items) => items.iter().any(lendy),
        Ex::Cond(parts) => parts.iter().any(lendy),
        Ex::Comp(c) => lendy(&c.iter) || c.cond.as_ref().is_some_and(lendy) || lendy(&c.item),
        Ex::Map(entries) => entries.iter().any(|(k, v)| lendy(k) || lendy(v)),
        Ex::Method(m) => lendy(&m.target) || m.args.iter().any(lendy),
        Ex::Model(m) => m.provided.iter().any(|(_, e)| lendy(e)),
        Ex::CallFn(c) => c.args.iter().any(lendy),
        Ex::CallAny(c) => c.args.iter().any(lendy),
        Ex::MutMethod(_) | Ex::CallLend(_) => true,
    }
}

/// The two expressions of a function `x else y` was lowered to (`desugar.rs`), when both
/// can be built into the caller: `try: return x` / `except: return y`, nothing else.
fn else_parts(fc: &FnCode) -> Option<(&St, &St, &Ex, &St, &Ex)> {
    if fc.lent.is_some() || fc.nslots != fc.nparams {
        return None;
    }
    let [st] = &*fc.body else { return None };
    let StKind::Try(t) = &st.kind else {
        return None;
    };
    if !t.recover_only || t.err.is_some() {
        return None;
    }
    let ([body], [handler]) = (&*t.body.stmts, &*t.handler.stmts) else {
        return None;
    };
    let x = match &body.kind {
        StKind::Return(Some(x)) | StKind::ExprTail(x) => x,
        _ => return None,
    };
    let y = match &handler.kind {
        StKind::Return(Some(y)) | StKind::ExprTail(y) => y,
        _ => return None,
    };
    (inlinable(x, 0) && inlinable(y, 0)).then_some((st, body, x, handler, y))
}

/// Whether the list has an instruction for every node of `e`, none of them a call.
fn inlinable(e: &Ex, depth: usize) -> bool {
    if depth > 24 {
        return false;
    }
    let d = depth + 1;
    match e {
        Ex::Const(_) | Ex::Local(_) | Ex::Global(_) => true,
        Ex::FieldVar(var, _) => !matches!(var, VarRef::Ovr(_)),
        Ex::Neg(e) | Ex::Not(e) | Ex::Field(e, _) => inlinable(e, d),
        Ex::IndexVar(var, e) => !matches!(var, VarRef::Ovr(_)) && inlinable(e, d),
        Ex::Bin(_, pair) => inlinable(&pair[0], d) && inlinable(&pair[1], d),
        Ex::And(pair) | Ex::Or(pair) | Ex::Index(pair) => {
            inlinable(&pair[0], d) && inlinable(&pair[1], d)
        }
        Ex::Cond(parts) => parts.iter().all(|e| inlinable(e, d)),
        _ => false,
    }
}

/// The call `c` when all it lends is the item `root[index]` of a list, moved into the last
/// parameter of a function that takes nothing else by place: the root, its name, the index.
/// The lending call `f(.., name, ..)` that lends a whole name, the only place it lends,
/// which the function cannot reach in another way: the name, and the argument it fills.
fn moved_name<'e>(c: &'e CallLend, fc: &FnCode) -> Option<(VarRef, &'e str, usize)> {
    if c.builtin_first || c.args.len() != fc.nparams {
        return None;
    }
    let mut found = None;
    for (at, arg) in c.args.iter().enumerate() {
        if let LendArg::Place { place, name, moved } = arg {
            if found.is_some() || !*moved || !place.steps.is_empty() {
                return None;
            }
            let root = match place.root {
                Some(root @ (VarRef::Local(_) | VarRef::Global(_))) => root,
                _ => return None,
            };
            found = Some((root, &**name, at));
        }
    }
    let (root, name, at) = found?;
    match fc.lent.as_deref() {
        Some([param]) if param.index as usize == at => Some((root, name, at)),
        _ => None,
    }
}

fn moved_item<'e>(c: &'e CallLend, fc: &FnCode) -> Option<(VarRef, &'e str, &'e Ex)> {
    if c.builtin_first || c.args.len() != fc.nparams {
        return None;
    }
    let (last, values) = c.args.split_last()?;
    if !values.iter().all(|arg| matches!(arg, LendArg::Value(_))) {
        return None;
    }
    let LendArg::Place {
        place,
        name,
        moved: true,
    } = last
    else {
        return None;
    };
    let root = match place.root {
        Some(root @ (VarRef::Local(_) | VarRef::Global(_))) => root,
        _ => return None,
    };
    let [StepEx::Index(index)] = &*place.steps else {
        return None;
    };
    match fc.lent.as_deref() {
        Some([param]) if param.index as usize + 1 == c.args.len() => Some((root, name, index)),
        _ => None,
    }
}

impl<'c> Builder<'c> {
    fn new(
        fns: &'c [FnCode],
        models: &'c [crate::resolve::ModelCode],
        nslots: usize,
        stmts: &[St],
    ) -> Self {
        Builder {
            fns,
            models,
            recs: Vec::new(),
            ops: Vec::new(),
            lines: Vec::new(),
            consts: Vec::new(),
            exs: Vec::new(),
            sts: Vec::new(),
            bcalls: Vec::new(),
            lends: Vec::new(),
            bumps: Vec::new(),
            groups: Vec::new(),
            pairs: Vec::new(),
            vals: Vec::new(),
            meths: Vec::new(),
            keys: Vec::new(),
            muts: Vec::new(),
            lits: Vec::new(),
            fields: Vec::new(),
            handlers: Vec::new(),
            labels: Vec::new(),
            nslots: nslots as u32,
            top: nslots as u32,
            max_top: nslots as u32,
            dmax: 0,
            line: 0,
            lendy: lendy_sts(stmts),
            blocks: Vec::new(),
            loops: Vec::new(),
            native: 0,
            fail: false,
            map: None,
        }
    }

    fn emit(&mut self, op: Op) {
        self.ops.push(op);
        self.lines.push(self.line);
    }

    fn pc(&self) -> u32 {
        self.ops.len() as u32
    }

    fn label(&mut self) -> Label {
        self.labels.push(u32::MAX);
        (self.labels.len() - 1) as Label
    }

    fn place(&mut self, label: Label) {
        self.labels[label as usize] = self.pc();
    }

    fn alloc(&mut self) -> u32 {
        let t = self.top;
        self.top += 1;
        self.max_top = self.max_top.max(self.top);
        t
    }

    fn note(&mut self, lvl: usize) {
        self.dmax = self.dmax.max(lvl);
    }

    fn konst(&mut self, val: &Value) -> Src {
        self.consts.push(val.clone());
        Src::konst((self.consts.len() - 1) as u32)
    }

    fn local(&self, slot: Slot) -> Src {
        match &self.map {
            Some(map) => map[slot as usize],
            None => Src::local(slot),
        }
    }

    fn field(&mut self, name: &Arc<str>) -> u32 {
        if let Some(at) = self.fields.iter().position(|f| Arc::ptr_eq(f, name)) {
            return at as u32;
        }
        self.fields.push(name.clone());
        (self.fields.len() - 1) as u32
    }

    fn clear(&mut self, lo: Slot, hi: Slot) {
        if hi > lo {
            self.emit(Op::Clear { lo, hi });
        }
    }

    /// A literal or a name, read where it is.
    fn leaf(&mut self, e: &Ex) -> Option<Src> {
        match e {
            Ex::Const(val) => Some(self.konst(val)),
            Ex::Local(slot) => Some(self.local(*slot)),
            Ex::Global(id) => Some(Src::global(*id)),
            _ => None,
        }
    }

    /// The operand `e`, a node at level `lvl`, when something is evaluated after it and
    /// before the instruction that reads it. `later_trivial`: that something is a literal
    /// or a name.
    fn first(&mut self, e: &Ex, lvl: usize, later_trivial: bool) -> Src {
        let direct = match e {
            Ex::Const(_) => true,
            Ex::Local(_) => !self.lendy || later_trivial,
            Ex::Global(_) => later_trivial,
            _ => false,
        };
        if direct {
            self.note(lvl);
            if let Some(src) = self.leaf(e) {
                return src;
            }
        }
        let t = self.alloc();
        self.into(e, lvl, t);
        Src::temp(t)
    }

    /// The operand `e` when the instruction that reads it comes right after it.
    fn last(&mut self, e: &Ex, lvl: usize) -> Src {
        if let Some(src) = self.leaf(e) {
            self.note(lvl);
            return src;
        }
        let t = self.alloc();
        self.into(e, lvl, t);
        Src::temp(t)
    }

    fn tree(&mut self, e: &Ex, lvl: usize, dst: u32) {
        if self.map.is_some() {
            // Never reached: `inlinable` admits no such node.
            self.fail = true;
        }
        self.exs.push((e.clone(), lvl as u32));
        let x = (self.exs.len() - 1) as u32;
        self.emit(Op::Tree { dst, x });
    }

    /// Builds `dst = e` for the node `e` at level `lvl`. `dst` is written by the last
    /// instruction only.
    fn into(&mut self, e: &Ex, lvl: usize, dst: u32) {
        if lvl > DEPTH_CAP {
            return self.tree(e, lvl, dst);
        }
        self.note(lvl);
        let n1 = lvl + 1;
        let mark = self.top;
        match e {
            Ex::Const(_) | Ex::Local(_) | Ex::Global(_) => {
                if let Some(src) = self.leaf(e) {
                    self.emit(Op::Load { dst, src });
                }
            }
            Ex::Bin(BinOp::Rem, pair)
                if floored_rem(pair).is_some() && u16::try_from(dst).is_ok() =>
            {
                let Some((inner, k)) = floored_rem(pair) else {
                    return self.tree(e, lvl, dst);
                };
                let a = self.last(inner, n1);
                self.emit(Op::ModK {
                    dst: dst as u16,
                    a,
                    k,
                });
                self.native += 1;
            }
            Ex::Bin(BinOp::Rem, pair)
                if floored_rem_any(pair).is_some() && u16::try_from(dst).is_ok() =>
            {
                let Some((rem, b)) = floored_rem_any(pair) else {
                    return self.tree(e, lvl, dst);
                };
                let a = self.first(rem, n1, trivial(b));
                let b = self.last(b, n1);
                self.emit(Op::ModFix {
                    dst: dst as u16,
                    a,
                    b,
                });
                self.native += 1;
            }
            Ex::Bin(BinOp::Div, pair)
                if floored_div(pair).is_some() && u16::try_from(dst).is_ok() =>
            {
                let Some((inner, k)) = floored_div(pair) else {
                    return self.tree(e, lvl, dst);
                };
                let a = self.last(inner, n1);
                self.emit(Op::DivK {
                    dst: dst as u16,
                    a,
                    k,
                });
                self.native += 1;
            }
            Ex::Bin(op, pair) => {
                let a = self.first(&pair[0], n1, trivial(&pair[1]));
                let b = self.last(&pair[1], n1);
                self.emit(Op::Bin { op: *op, dst, a, b });
                self.native += 1;
            }
            Ex::Neg(inner) => {
                let a = self.last(inner, n1);
                self.emit(Op::Neg { dst, a });
            }
            Ex::Not(inner) => {
                let a = self.last(inner, n1);
                self.emit(Op::Not { dst, a });
            }
            Ex::And(pair) | Ex::Or(pair) => {
                // `and` gives false as soon as its left side is false, `or` true as soon
                // as its left side is true; else the right side decides.
                let short = matches!(e, Ex::Or(_));
                let (decided, end) = (self.label(), self.label());
                self.jump(&pair[0], n1, short, decided);
                let b = self.last(&pair[1], n1);
                self.emit(Op::Truth { dst, a: b });
                self.emit(Op::Jmp { to: end });
                self.place(decided);
                let src = self.konst(&Value::Bool(short));
                self.emit(Op::Load { dst, src });
                self.place(end);
            }
            Ex::Cond(parts) => {
                let (other, end) = (self.label(), self.label());
                self.jump(&parts[0], n1, false, other);
                self.into(&parts[1], n1, dst);
                self.emit(Op::Jmp { to: end });
                self.place(other);
                self.into(&parts[2], n1, dst);
                self.place(end);
            }
            Ex::Index(pair) => {
                // An item of a list in a list is read without a copy of the inner list.
                let done = self.label();
                if let (Ex::IndexVar(var, inner), None) = (&pair[0], &self.map) {
                    let a = match *var {
                        VarRef::Local(slot) => Some(Src::local(slot)),
                        VarRef::Global(id) => Some(Src::global(id)),
                        VarRef::Ovr(_) => None,
                    };
                    if let (Some(a), true, true) = (a, trivial(inner), trivial(&pair[1])) {
                        if let (Some(i), Some(k)) = (self.leaf(inner), self.leaf(&pair[1])) {
                            self.pairs.push([a, i, k]);
                            let x = (self.pairs.len() - 1) as u32;
                            self.emit(Op::Index2 { dst, x, to: done });
                        }
                    } else if let (Some(a), true, true) = (a, pure(inner), pure(&pair[1])) {
                        // `dp[i - 1][k]`: the first index, then a look whether the row is
                        // there, then the second index, then the item. Without the row,
                        // the general instructions run in the tree walker's order: the
                        // row is read (and may fail) before the second index is worked out.
                        if let VarRef::Global(id) = *var {
                            self.emit(Op::ChkG { id });
                        }
                        let (slow, general) = (self.label(), self.label());
                        let i = self.last(inner, n1 + 1);
                        self.emit(Op::RowChk { a, i, to: slow });
                        let tk = self.alloc();
                        self.into(&pair[1], n1, tk);
                        let k = Src::temp(tk);
                        self.pairs.push([a, i, k]);
                        let x = (self.pairs.len() - 1) as u32;
                        self.emit(Op::Index2 { dst, x, to: done });
                        self.emit(Op::Jmp { to: general });
                        self.place(slow);
                        let tr = self.alloc();
                        self.emit(Op::Index { dst: tr, a, i });
                        self.into(&pair[1], n1, tk);
                        self.emit(Op::Index {
                            dst,
                            a: Src::temp(tr),
                            i: k,
                        });
                        self.emit(Op::Jmp { to: done });
                        self.place(general);
                        self.emit(Op::Index { dst: tr, a, i });
                        self.emit(Op::Index {
                            dst,
                            a: Src::temp(tr),
                            i: k,
                        });
                        self.place(done);
                        self.native += 1;
                        self.top = mark;
                        return;
                    }
                }
                let a = self.first(&pair[0], n1, trivial(&pair[1]));
                let i = self.last(&pair[1], n1);
                self.emit(Op::Index { dst, a, i });
                self.place(done);
                self.native += 1;
            }
            Ex::IndexVar(var, index) => {
                let a = match *var {
                    VarRef::Local(slot) => self.local(slot),
                    VarRef::Global(id) => {
                        if !trivial(index) {
                            // A name that stands for nothing fails before its index runs.
                            self.emit(Op::ChkG { id });
                        }
                        Src::global(id)
                    }
                    VarRef::Ovr(_) => return self.tree(e, lvl, dst),
                };
                self.note(n1);
                let i = self.last(index, n1);
                self.emit(Op::Index { dst, a, i });
                self.native += 1;
            }
            Ex::Field(target, name)
                if self.map.is_none()
                    && matches!(&**target, Ex::IndexVar(VarRef::Local(_) | VarRef::Global(_), index)
                        if trivial(index)) =>
            {
                if let Ex::IndexVar(var, index) = &**target {
                    let a = match *var {
                        VarRef::Local(slot) => Src::local(slot),
                        VarRef::Global(id) => Src::global(id),
                        VarRef::Ovr(_) => Src::local(0),
                    };
                    self.note(n1);
                    if let Some(i) = self.leaf(index) {
                        self.pairs.push([a, i, a]);
                        let x = (self.pairs.len() - 1) as u32;
                        let name = self.field(name);
                        self.emit(Op::FieldAt { dst, x, name });
                        self.native += 1;
                    }
                }
            }
            Ex::Field(target, name) => {
                let a = self.last(target, n1);
                let name = self.field(name);
                self.emit(Op::Field { dst, a, name });
                self.native += 1;
            }
            Ex::FieldVar(var, name) => {
                let a = match *var {
                    VarRef::Local(slot) => self.local(slot),
                    VarRef::Global(id) => Src::global(id),
                    VarRef::Ovr(_) => return self.tree(e, lvl, dst),
                };
                self.note(n1);
                let name = self.field(name);
                self.emit(Op::Field { dst, a, name });
                self.native += 1;
            }
            Ex::Len(var, _) if self.map.is_none() => {
                let a = match *var {
                    VarRef::Local(slot) => Src::local(slot),
                    VarRef::Global(id) => Src::global(id),
                    VarRef::Ovr(_) => return self.tree(e, lvl, dst),
                };
                self.note(n1);
                self.exs.push((e.clone(), lvl as u32));
                let x = (self.exs.len() - 1) as u32;
                self.emit(Op::Len { dst, a, x });
            }
            Ex::MutMethod(m)
                if self.map.is_none()
                    && m.args.len() == 1
                    && matches!(&*m.method, "push" | "append")
                    && !m
                        .place
                        .as_ref()
                        .is_some_and(|place| !place.steps.is_empty()) =>
            {
                // `xs.push(v)` on a name: the argument first, then the name is looked at.
                let root = match m.place.as_ref() {
                    Some(place) if place.steps.is_empty() => match place.root {
                        Some(VarRef::Local(slot)) => Src::local(slot),
                        Some(VarRef::Global(id)) => Src::global(id),
                        _ => return self.tree(e, lvl, dst),
                    },
                    _ => return self.tree(e, lvl, dst),
                };
                let val = self.last(&m.args[0], n1);
                self.exs.push((e.clone(), lvl as u32));
                let x = (self.exs.len() - 1) as u32;
                self.emit(Op::Push { root, val, x });
                let unit = self.konst(&Value::Unit);
                self.emit(Op::Load { dst, src: unit });
                self.native += 1;
            }
            Ex::MutMethod(m)
                if self.map.is_none()
                    && m.args.len() == 1
                    && matches!(&*m.method, "push" | "append")
                    && m.place.as_ref().is_some_and(|place| {
                        matches!(&*place.steps, [StepEx::Field(_)])
                            && matches!(place.root, Some(VarRef::Local(_) | VarRef::Global(_)))
                    }) =>
            {
                // `self.items.append(x)`: the argument, then the object's field is looked at
                // (docs/DESIGN_V206.md).
                let Some(place) = m.place.as_ref() else {
                    return self.tree(e, lvl, dst);
                };
                let root = match place.root {
                    Some(VarRef::Local(slot)) => Src::local(slot),
                    Some(VarRef::Global(id)) => Src::global(id),
                    _ => return self.tree(e, lvl, dst),
                };
                let [StepEx::Field(field)] = &*place.steps else {
                    return self.tree(e, lvl, dst);
                };
                let field = field.clone();
                let val = self.last(&m.args[0], n1);
                self.exs.push((e.clone(), lvl as u32));
                let x = (self.exs.len() - 1) as u32;
                self.pairs.push([root, val, root]);
                let p = (self.pairs.len() - 1) as u32;
                let name = self.field(&field);
                self.emit(Op::PushField { p, x, name });
                let unit = self.konst(&Value::Unit);
                self.emit(Op::Load { dst, src: unit });
                self.native += 1;
            }
            Ex::MutMethod(m)
                if self.map.is_none()
                    && m.args.len() == 1
                    && matches!(&*m.method, "push" | "append")
                    && m.place.as_ref().is_some_and(|place| {
                        matches!(&*place.steps, [StepEx::Index(_)])
                            && matches!(place.root, Some(VarRef::Local(_) | VarRef::Global(_)))
                    }) =>
            {
                // `groups[key].push(v)`: the argument, then the key, as the tree walker
                // works them out; the place is looked at after both.
                let Some(place) = m.place.as_ref() else {
                    return self.tree(e, lvl, dst);
                };
                let root = match place.root {
                    Some(VarRef::Local(slot)) => Src::local(slot),
                    Some(VarRef::Global(id)) => Src::global(id),
                    _ => return self.tree(e, lvl, dst),
                };
                let [StepEx::Index(key)] = &*place.steps else {
                    return self.tree(e, lvl, dst);
                };
                let val = self.first(&m.args[0], n1, trivial(key));
                let key = self.last(key, n1);
                self.exs.push((e.clone(), lvl as u32));
                let x = (self.exs.len() - 1) as u32;
                self.pairs.push([root, key, val]);
                let p = (self.pairs.len() - 1) as u32;
                self.emit(Op::PushAt { p, x });
                let unit = self.konst(&Value::Unit);
                self.emit(Op::Load { dst, src: unit });
                self.native += 1;
            }
            // `{k: v for ...}` of a program read by Python's rules: the pairs go straight into
            // the map, with no list of them made first.
            Ex::CallFn(c)
                if self.map.is_none()
                    && &*self.fns[c.f as usize].name == "__py_dict"
                    && matches!(&c.args[..], [Ex::Comp(cc)]
                        if comp_native(cc)
                            && matches!(&cc.item, Ex::List(p) | Ex::Tuple(p) if p.len() == 2)) =>
            {
                let Ex::Comp(cc) = &c.args[0] else {
                    unreachable!("matched above")
                };
                self.comp(cc, n1, dst, true, 0);
            }
            // `all(x for x in xs)`, `any(...)` of a program read by Python's rules: a loop
            // that stops at the first element that settles the answer, with no list made
            // (docs/DESIGN_V196.md).
            Ex::CallFn(c)
                if self.map.is_none()
                    && matches!(
                        &*self.fns[c.f as usize].name,
                        crate::parser::ALL_GEN | crate::parser::ANY_GEN
                    )
                    && matches!(&c.args[..], [Ex::Comp(cc)] if comp_native(cc)) =>
            {
                let Ex::Comp(cc) = &c.args[0] else {
                    unreachable!("matched above")
                };
                let all = &*self.fns[c.f as usize].name == crate::parser::ALL_GEN;
                self.comp_settle(cc, n1, dst, all);
            }
            // An operator a class of the program takes: two numbers are answered without
            // the call.
            Ex::CallFn(c)
                if self.map.is_none()
                    && c.args.len() == 2
                    && self.fns[c.f as usize].nparams == 2
                    && operator_of(&self.fns[c.f as usize].name).is_some() =>
            {
                let Some(op) = operator_of(&self.fns[c.f as usize].name) else {
                    unreachable!("matched above")
                };
                let base = self.top;
                for arg in c.args.iter() {
                    let t = self.alloc();
                    self.into(arg, n1, t);
                }
                self.emit(Op::OCall {
                    op,
                    rel: n1 as u16,
                    f: c.f,
                    base,
                    dst,
                });
                self.native += 1;
            }
            Ex::CallFn(c) if self.map.is_none() => {
                let fns = self.fns;
                let fc = &fns[c.f as usize];
                if c.args.len() != fc.nparams {
                    return self.tree(e, lvl, dst);
                }
                if let Some(parts) = else_parts(fc) {
                    return self.else_call(c, fc, parts, lvl, dst);
                }
                let base = self.top;
                // `m.setdefault(k, d).append(v)` on a named map: the map is not copied into
                // the frame, as `SdPush` changes it where it is.
                let group = match (&*fc.name, &c.args[..]) {
                    ("__py_sd_push", [Ex::Local(slot), ..]) => Some(Src::local(*slot)),
                    ("__py_sd_push", [Ex::Global(id), ..]) => Some(Src::global(*id)),
                    _ => None,
                };
                // `s.isalpha()` and its kin: an ASCII text is answered before the call.
                let test = match &c.args[..] {
                    [_] if group.is_none() => text_test_of(&fc.name).unwrap_or(TEST_NONE),
                    _ => TEST_NONE,
                };
                if let Some(root) = group.filter(|root| root.kind() == GLOBAL) {
                    // The map is read first, as the call reads its arguments.
                    self.emit(Op::ChkG {
                        id: root.at() as u32,
                    });
                }
                for (i, arg) in c.args.iter().enumerate() {
                    let t = self.alloc();
                    if i > 0 || group.is_none() {
                        self.into(arg, n1, t);
                    }
                }
                let group = match test {
                    TEST_NONE => group,
                    _ => Some(Src::local(base)),
                };
                let done = group.map(|root| {
                    let done = self.label();
                    self.groups.push(Group {
                        root,
                        base,
                        dst,
                        test,
                    });
                    let x = (self.groups.len() - 1) as u32;
                    self.emit(Op::SdPush { x, to: done });
                    done
                });
                // A function without parameters still starts its frame at `base`.
                self.max_top = self.max_top.max(base + 1);
                let arms = dispatch_arms(fc);
                let carry = carry_arms(fc);
                if arms
                    .iter()
                    .all(|(_, f)| fns[*f as usize].nparams + 1 == fc.nparams)
                    && carry
                        .iter()
                        .all(|(_, f)| fns[*f as usize].nparams == fc.nparams)
                    && !(arms.is_empty() && carry.is_empty())
                {
                    self.vals.push(CallVal {
                        f: c.f,
                        rel: n1 as u16,
                        names: arms.into(),
                        carry: carry.into(),
                        n: (fc.nparams - 1) as u32,
                    });
                    let x = (self.vals.len() - 1) as u32;
                    self.emit(Op::CallVal { x, base, dst });
                } else {
                    self.emit(Op::Call {
                        rel: n1 as u16,
                        f: c.f,
                        base,
                        dst,
                    });
                }
                if let Some(done) = done {
                    self.place(done);
                }
                self.native += 1;
            }
            Ex::Interp(parts) if self.map.is_none() => {
                let t = self.alloc();
                let cap: usize = parts
                    .iter()
                    .map(|part| match part {
                        IPart::Lit(text) => text.len(),
                        IPart::Ex(_) => 12,
                    })
                    .sum();
                let mut parts = parts.iter().peekable();
                let lit =
                    |b: &mut Self, parts: &mut std::iter::Peekable<std::slice::Iter<'_, IPart>>| {
                        // The literal pieces up to the next hole, as one.
                        let mut text = String::new();
                        while let Some(IPart::Lit(piece)) = parts.peek() {
                            text.push_str(piece);
                            parts.next();
                        }
                        b.lits.push(text.into());
                        (b.lits.len() - 1) as u32
                    };
                let head = lit(self, &mut parts);
                self.emit(Op::StrNew {
                    dst: t,
                    lit: head,
                    cap: cap.min(1 << 16) as u32,
                });
                while let Some(part) = parts.next() {
                    if let IPart::Ex(inner) = part {
                        // A hole of a program read by Python's rules is `__py_str(x)`.
                        let (inner, py) = match inner {
                            Ex::CallAny(c)
                                if c.f.is_none()
                                    && c.args.len() == 1
                                    && &*c.name == crate::pyrt::STR_FN =>
                            {
                                (&c.args[0], true)
                            }
                            other => (other, false),
                        };
                        let src = self.last(inner, n1);
                        let tail = lit(self, &mut parts);
                        self.emit(Op::StrAdd {
                            t,
                            src,
                            lit: tail,
                            py,
                        });
                        // The hole's own temporaries are free again.
                        self.top = t + 1;
                    }
                }
                self.emit(Op::Load {
                    dst,
                    src: Src::temp(t),
                });
                self.native += 1;
            }
            Ex::CallLend(c)
                if self.map.is_none() && moved_name(c, &self.fns[c.f as usize]).is_some() =>
            {
                // `acc.deposit(5)`: the name's value moves into the call and back.
                let fns = self.fns;
                let fc = &fns[c.f as usize];
                let Some((root, name, pos)) = moved_name(c, fc) else {
                    return self.tree(e, lvl, dst);
                };
                let base = self.top;
                for arg in c.args.iter() {
                    let t = self.alloc();
                    if let LendArg::Value(value) = arg {
                        self.into(value, n1, t);
                    }
                }
                let idx = self.konst(&Value::Unit);
                self.lends.push(Lend {
                    f: c.f,
                    rel: n1 as u16,
                    argc: c.args.len() as u32,
                    root,
                    name: name.into(),
                    idx,
                    whole: true,
                    pos: pos as u32,
                });
                let x = (self.lends.len() - 1) as u32;
                self.emit(Op::CallMove { x, base, dst });
                self.native += 1;
            }
            Ex::CallLend(c) if self.map.is_none() => {
                let fns = self.fns;
                let fc = &fns[c.f as usize];
                let Some((root, name, index)) = moved_item(c, fc) else {
                    return self.tree(e, lvl, dst);
                };
                // The index outlives the call, so it stands below the called frame.
                let ti = self.alloc();
                let base = self.top;
                for arg in c.args.iter() {
                    let t = self.alloc();
                    if let LendArg::Value(value) = arg {
                        self.into(value, n1, t);
                    }
                }
                let idx = match index {
                    Ex::Const(_) | Ex::Local(_) => {
                        self.note(n1);
                        match self.leaf(index) {
                            Some(src) => src,
                            None => return self.tree(e, lvl, dst),
                        }
                    }
                    _ => {
                        self.into(index, n1, ti);
                        Src::temp(ti)
                    }
                };
                self.lends.push(Lend {
                    f: c.f,
                    rel: n1 as u16,
                    argc: c.args.len() as u32,
                    root,
                    name: name.into(),
                    idx,
                    whole: false,
                    pos: c.args.len() as u32 - 1,
                });
                let x = (self.lends.len() - 1) as u32;
                self.emit(Op::CallMove { x, base, dst });
                self.native += 1;
            }
            Ex::List(items) | Ex::Tuple(items) if self.map.is_none() => {
                let base = self.top;
                for item in items.iter() {
                    let t = self.alloc();
                    self.into(item, n1, t);
                }
                self.emit(Op::ListNew {
                    dst,
                    base,
                    n: items.len() as u32,
                    tuple: matches!(e, Ex::Tuple(_)),
                });
            }
            // Keys that are literals are made into keys here, once.
            Ex::Map(entries)
                if self.map.is_none()
                    && entries.iter().all(|(k, _)| match k {
                        // A `True` or `2.0` key is written as Python wrote it only while a
                        // program runs by Python's rules: made into a key then.
                        Ex::Const(Value::Bool(_) | Value::Float(_)) => false,
                        Ex::Const(k) => crate::interpreter::extract_map_key(k.clone()).is_ok(),
                        _ => false,
                    }) =>
            {
                let base = self.top;
                let mut keys = Vec::with_capacity(entries.len());
                for (k, v) in entries.iter() {
                    if let Ex::Const(k) = k {
                        if let Ok(key) = crate::interpreter::extract_map_key(k.clone()) {
                            keys.push(key);
                        }
                    }
                    let t = self.alloc();
                    self.into(v, n1, t);
                }
                self.keys.push(MapKeys::new(keys));
                let x = (self.keys.len() - 1) as u32;
                self.emit(Op::MapNew { dst, base, x });
            }
            Ex::MutMethod(m)
                if self.map.is_none()
                    && m.args.len() <= 4
                    && m.place.as_ref().is_some_and(|p| {
                        p.steps.is_empty()
                            && matches!(p.root, Some(VarRef::Local(_) | VarRef::Global(_)))
                    }) =>
            {
                // The arguments first, then the name, as `eval.rs` does it.
                let mut args = Vec::with_capacity(m.args.len());
                for arg in m.args.iter() {
                    let t = self.alloc();
                    self.into(arg, n1, t);
                    args.push(t);
                }
                let root = match m.place.as_ref().and_then(|p| p.root) {
                    Some(VarRef::Local(slot)) => self.local(slot),
                    Some(VarRef::Global(id)) => Src::global(id),
                    _ => return self.tree(e, lvl, dst),
                };
                self.muts.push((m.method.clone(), args.into()));
                let x = (self.muts.len() - 1) as u32;
                self.emit(Op::MutM { dst, root, x });
            }
            Ex::MutMethod(m)
                if self.map.is_none()
                    && m.args.len() <= 4
                    && m.place.as_ref().is_some_and(|p| {
                        matches!(&*p.steps, [StepEx::Field(_)])
                            && matches!(p.root, Some(VarRef::Local(_) | VarRef::Global(_)))
                    }) =>
            {
                // `self.stack.pop()`: the arguments first, then the object's field, as
                // `eval.rs` does it (docs/DESIGN_V206.md).
                let mut args = Vec::with_capacity(m.args.len());
                for arg in m.args.iter() {
                    let t = self.alloc();
                    self.into(arg, n1, t);
                    args.push(t);
                }
                let Some(place) = m.place.as_ref() else {
                    return self.tree(e, lvl, dst);
                };
                let root = match place.root {
                    Some(VarRef::Local(slot)) => self.local(slot),
                    Some(VarRef::Global(id)) => Src::global(id),
                    _ => return self.tree(e, lvl, dst),
                };
                let [StepEx::Field(field)] = &*place.steps else {
                    return self.tree(e, lvl, dst);
                };
                let field = self.konst(&Value::Str(crate::Text::from(&**field)));
                self.muts.push((m.method.clone(), args.into()));
                let x = (self.muts.len() - 1) as u32;
                self.pairs.push([root, field, root]);
                let p = (self.pairs.len() - 1) as u32;
                self.emit(Op::MutMField { dst, x, p });
            }
            // A literal for every element is built in one step by `eval.rs`.
            Ex::Comp(c)
                if self.map.is_none()
                    && comp_native(c)
                    && !(matches!(c.item, Ex::Const(_)) && c.cond.is_none()) =>
            {
                self.comp(c, n1, dst, false, 0);
            }
            Ex::Method(m)
                if self.map.is_none()
                    && &*m.method == "contains"
                    && matches!(&m.args[..], [Ex::Tuple(items)] if (2..=4).contains(&items.len())) =>
            {
                let [Ex::Tuple(items)] = &m.args[..] else {
                    return;
                };
                let a = self.first(&m.target, n1, items.iter().all(trivial));
                let base = self.top;
                for item in items.iter() {
                    let t = self.alloc();
                    self.into(item, n1, t);
                }
                self.emit(Op::InTuple {
                    dst,
                    a,
                    base,
                    n: items.len() as u8,
                });
            }
            Ex::Method(m) if self.map.is_none() && m.args.len() <= 4 => {
                // The target first, then the arguments, as `eval.rs` works them out; each
                // is read where it is when nothing worked out after it can change it.
                let a = self.first(&m.target, n1, m.args.iter().all(trivial));
                let mut args = Vec::with_capacity(m.args.len());
                for (i, arg) in m.args.iter().enumerate() {
                    let src = if i + 1 == m.args.len() {
                        self.last(arg, n1)
                    } else {
                        self.first(arg, n1, m.args[i + 1..].iter().all(trivial))
                    };
                    args.push(src);
                }
                self.meths.push(Meth {
                    name: m.method.clone(),
                    args: args.into(),
                });
                let x = (self.meths.len() - 1) as u32;
                self.emit(Op::Meth { dst, a, x });
            }
            // `xs by key`, `sorted(xs, key=f)`, `max(xs, key=f)`, `min(xs, key=f)`: the keys
            // and the elements gathered apart, with no pair made for each.
            Ex::CallAny(c)
                if self.map.is_none()
                    && c.f.is_none()
                    && by_kind(&c.name) != 0
                    && matches!(&c.args[..], [Ex::Comp(cc)]
                        if comp_native(cc)
                            && matches!(&cc.item, Ex::List(p) | Ex::Tuple(p) if p.len() == 2)) =>
            {
                let Ex::Comp(cc) = &c.args[0] else {
                    unreachable!("matched above")
                };
                self.comp(cc, n1, dst, false, by_kind(&c.name));
            }
            // `Model(a=..)`, and a class's first record: the given fields as instructions,
            // the rest from defaults that are constants.
            Ex::Model(m) if self.map.is_none() && self.rec_plan(m).is_some() => {
                let Some(parts) = self.rec_plan(m) else {
                    unreachable!("planned above")
                };
                let base = self.top;
                for (_, value) in m.provided.iter() {
                    let t = self.alloc();
                    self.into(value, n1, t);
                }
                self.recs.push(RecMake {
                    shape: self.models[m.model as usize].shape,
                    parts,
                });
                let x = (self.recs.len() - 1) as u32;
                self.emit(Op::Rec { dst, base, x });
                self.native += 1;
            }
            // `print(a, b)`: each value shown as it is worked out, then the line written.
            Ex::Print(items) if self.map.is_none() => {
                let base = self.top;
                for arg in items.iter() {
                    let t = self.alloc();
                    self.into(arg, n1, t);
                    self.emit(Op::Show { t });
                }
                self.emit(Op::PrintLine {
                    base,
                    n: items.len() as u32,
                    dst,
                });
            }
            Ex::CallAny(c) if self.map.is_none() && c.f.is_none() => {
                let base = self.top;
                for arg in c.args.iter() {
                    let t = self.alloc();
                    self.into(arg, n1, t);
                }
                self.bcalls.push((
                    c.name.clone(),
                    c.args.len() as u32,
                    quick_of(&c.name, c.args.len()),
                ));
                let x = (self.bcalls.len() - 1) as u32;
                self.emit(Op::CallB { x, base, dst });
            }
            _ => return self.tree(e, lvl, dst),
        }
        self.top = mark;
    }

    /// The statement `s`, a store under `root`, when it is `m[k] = (m[k] else d) op n` with
    /// names for `m` and `k` and an Int literal `n`.
    fn bump(&mut self, s: &IndexSet, root: Src) -> Option<Bump> {
        if self.map.is_some() {
            return None;
        }
        let src = |e: &Ex| match e {
            Ex::Local(slot) => Some(Src::local(*slot)),
            Ex::Global(id) => Some(Src::global(*id)),
            _ => None,
        };
        // A tuple of two to four names: the names, in order.
        let names = |e: &Ex| match e {
            Ex::Tuple(items) if (2..=4).contains(&items.len()) => {
                items.iter().map(src).collect::<Option<Box<[Src]>>>()
            }
            _ => None,
        };
        let (key, tuple) = match &s.index {
            Ex::Local(slot) => (Src::local(*slot), Box::default()),
            Ex::Global(id) => (Src::global(*id), Box::default()),
            index => {
                let tuple = names(index)?;
                (tuple[0], tuple)
            }
        };
        // `m[k] += n` (`-=`, `*=`) with an Int literal `n`: the key must be there, so a key
        // the map has not takes the statement as written (a `defaultdict` makes it there)
        // (docs/DESIGN_V198.md).
        // `n`: an Int literal, or a name read when the statement runs.
        let amount = |e: &Ex| match e {
            Ex::Const(Value::Int(n)) => Some((*n, None)),
            e => src(e).map(|name| (0, Some(name))),
        };
        if let Some(cop) = s.op {
            let op = cop.bin_op();
            let (rhs, rhs_name) = amount(&s.value)?;
            return matches!(op, BinOp::Add | BinOp::Sub | BinOp::Mul).then_some(Bump {
                root,
                key,
                tuple,
                op,
                rhs,
                rhs_name,
                miss: None,
            });
        }
        let Ex::Bin(op, pair) = &s.value else {
            return None;
        };
        let (rhs, rhs_name) = amount(&pair[1])?;
        let c = match &pair[0] {
            Ex::CallFn(c) => c,
            // `m[k] = m.get(k, d) op n`, as Python programs write it: the method `get` gives
            // `d` for a key the map has not, whatever the map is (a `Counter` too).
            Ex::Method(m) if &*m.method == "get" => {
                let [k, Ex::Const(Value::Int(d))] = &*m.args else {
                    return None;
                };
                let same = if tuple.is_empty() {
                    src(k)? == key
                } else {
                    names(k)? == tuple
                };
                return (src(&m.target)? == root && same).then_some(Bump {
                    root,
                    key,
                    tuple,
                    op: *op,
                    rhs,
                    rhs_name,
                    miss: Some(*d),
                });
            }
            _ => return None,
        };
        if !tuple.is_empty() {
            return None;
        }
        let fc = &self.fns[c.f as usize];
        if c.args.len() != fc.nparams {
            return None;
        }
        let (_, _, x, _, y) = else_parts(fc)?;
        // What a name of the `else` function stands for in the calling body.
        let outer = |e: &Ex| match e {
            Ex::Local(param) => match c.args.get(*param as usize)? {
                Ex::Local(slot) => Some(Src::local(*slot)),
                Ex::Global(id) => Some(Src::global(*id)),
                _ => None,
            },
            Ex::Global(id) => Some(Src::global(*id)),
            _ => None,
        };
        let (map, index) = match x {
            Ex::Index(pair) => (outer(&pair[0])?, outer(&pair[1])?),
            Ex::IndexVar(VarRef::Local(param), index) => {
                (outer(&Ex::Local(*param))?, outer(index)?)
            }
            Ex::IndexVar(VarRef::Global(id), index) => (Src::global(*id), outer(index)?),
            _ => return None,
        };
        (map == root && index == key).then_some(Bump {
            root,
            key,
            tuple,
            op: *op,
            rhs,
            rhs_name,
            miss: match y {
                Ex::Const(Value::Int(d)) => Some(*d),
                _ => None,
            },
        })
    }
    /// How [`Op::Rec`] makes the record `m` writes: per field of the shape, the temporary
    /// its given value comes in or its constant default. `None` where `eval.rs` must make
    /// it: a field unknown or given twice, a wrong count, or a default worked out at the time.
    fn rec_plan(&self, m: &crate::resolve::ModelEx) -> Option<Box<[RecPart]>> {
        let model = self.models.get(m.model as usize)?;
        if let Some(given) = m.argc {
            crate::checker::check_positional_count(&model.name, model.fields.len(), given).ok()?;
        }
        let mut parts: Vec<Option<RecPart>> = vec![None; model.fields.len()];
        for (at, (prov, _)) in m.provided.iter().enumerate() {
            let crate::resolve::Prov::At(pos) = prov else {
                return None;
            };
            parts[*pos as usize] = Some(RecPart::Temp(at as u32));
        }
        for (at, field) in model.fields.iter().enumerate() {
            if parts[at].is_none() {
                let default = if m.ovr {
                    &field.default_ovr
                } else {
                    &field.default
                };
                match default.as_ref().map(|unit| &unit.ex) {
                    Some(Ex::Const(value)) => parts[at] = Some(RecPart::Const(value.clone())),
                    _ => return None,
                }
            }
        }
        model
            .order
            .iter()
            .map(|at| parts[*at as usize].clone())
            .collect()
    }

    /// `[item for var in source if cond]` as instructions; with `map`, the item is a pair
    /// and the comprehension builds a map of them (`__py_dict` of it, as written).
    fn comp(&mut self, c: &CompEx, n1: usize, dst: u32, map: bool, by: u8) {
        let (next, exit) = (self.label(), self.label());
        let pairs = c.vars.len() == 2;
        let base = self.alloc();
        for _ in 0..if pairs { 5 } else { 3 } {
            self.alloc();
        }
        // `__by`, `__maxby`, `__minby` of the pairs: the elements wait here, the keys at
        // `base + 2` ([`by_items`]).
        if by != 0 {
            self.alloc();
        }
        // `for k, v in m` and `for k, v in m.items()` (the parser's `__pairs(m)`): the map
        // itself, its pairs never made.
        let items = match &c.iter {
            Ex::CallAny(p)
                if pairs && p.f.is_none() && &*p.name == stdlib::PAIRS_FN && p.args.len() == 1 =>
            {
                Some(items_of(&p.args[0]))
            }
            Ex::Method(_) if pairs => Some(items_of(&c.iter)).filter(|(_, meth)| *meth),
            _ => None,
        };
        let range = if let Some((target, _)) = items {
            self.into(target, n1, base);
            false
        } else if let Ex::Range(pair) = &c.iter {
            // Each end is checked as it is worked out, as `eval.rs` does it.
            self.into(&pair[0], n1, base);
            self.emit(Op::RangeChk { t: base });
            self.into(&pair[1], n1, base + 1);
            self.emit(Op::RangeChk { t: base + 1 });
            true
        } else {
            self.into(&c.iter, n1, base);
            false
        };
        self.emit(Op::CompPrep {
            base,
            range,
            cond: c.cond.is_some(),
            map,
            pairs,
            items: items.is_some(),
            meth: items.is_some_and(|(_, meth)| meth),
            by,
        });
        // Two names: each element comes into a temporary of its own and is split there.
        let var = if pairs { base + 4 } else { c.vars[0] };
        self.emit(Op::CompNext { base, var, exit });
        let head = self.label();
        self.place(head);
        if let [a, b] = c.vars[..] {
            self.emit(Op::CompSplit { t: var, a, b });
        }
        if let Some(cond) = &c.cond {
            self.jump(cond, n1, false, next);
        }
        let t = self.alloc();
        match (&c.item, map || by != 0) {
            (Ex::List(pair) | Ex::Tuple(pair), true) => {
                self.alloc();
                self.into(&pair[0], n1, t);
                self.into(&pair[1], n1, t + 1);
                if by != 0 {
                    let x = by_items(base, pairs);
                    self.emit(Op::CompKey { base, t, x });
                } else {
                    self.emit(Op::CompPut { base, t });
                }
            }
            _ => {
                self.into(&c.item, n1, t);
                self.emit(Op::CompPush { base, t });
            }
        }
        self.top = t;
        self.place(next);
        self.clear(c.lo, c.hi);
        self.emit(Op::CompMore {
            base,
            var,
            body: head,
        });
        self.place(exit);
        if by != 0 {
            let x = by_items(base, pairs);
            self.emit(Op::CompByEnd { base, dst, x, by });
        } else {
            self.emit(Op::CompEnd { base, dst });
        }
        if pairs {
            self.clear(base + 4, base + 6);
        }
        self.native += 1;
    }

    /// [`Self::comp`] for `all` (`all` true) or `any` of a generator: each element is
    /// tested as it comes, and the first that is false (for `all`) or true (for `any`)
    /// ends the walk with that answer; at the end the answer is the other one.
    fn comp_settle(&mut self, c: &CompEx, n1: usize, dst: u32, all: bool) {
        let (next, exit, found, end) = (self.label(), self.label(), self.label(), self.label());
        let pairs = c.vars.len() == 2;
        let base = self.alloc();
        for _ in 0..if pairs { 5 } else { 3 } {
            self.alloc();
        }
        let items = match &c.iter {
            Ex::CallAny(p)
                if pairs && p.f.is_none() && &*p.name == stdlib::PAIRS_FN && p.args.len() == 1 =>
            {
                Some(items_of(&p.args[0]))
            }
            Ex::Method(_) if pairs => Some(items_of(&c.iter)).filter(|(_, meth)| *meth),
            _ => None,
        };
        let range = if let Some((target, _)) = items {
            self.into(target, n1, base);
            false
        } else if let Ex::Range(pair) = &c.iter {
            self.into(&pair[0], n1, base);
            self.emit(Op::RangeChk { t: base });
            self.into(&pair[1], n1, base + 1);
            self.emit(Op::RangeChk { t: base + 1 });
            true
        } else {
            self.into(&c.iter, n1, base);
            false
        };
        self.emit(Op::CompPrep {
            base,
            range,
            cond: c.cond.is_some(),
            map: false,
            pairs,
            items: items.is_some(),
            meth: items.is_some_and(|(_, meth)| meth),
            by: 0,
        });
        let var = if pairs { base + 4 } else { c.vars[0] };
        self.emit(Op::CompNext { base, var, exit });
        let head = self.label();
        self.place(head);
        if let [a, b] = c.vars[..] {
            self.emit(Op::CompSplit { t: var, a, b });
        }
        if let Some(cond) = &c.cond {
            self.jump(cond, n1, false, next);
        }
        // The element itself, tested by Python's truth as `all` and `any` test it.
        self.jump(&c.item, n1, !all, found);
        self.place(next);
        self.clear(c.lo, c.hi);
        self.emit(Op::CompMore {
            base,
            var,
            body: head,
        });
        self.place(exit);
        self.emit(Op::CompEnd { base, dst });
        let walked = self.konst(&Value::Bool(all));
        self.emit(Op::Load { dst, src: walked });
        self.emit(Op::Jmp { to: end });
        self.place(found);
        self.clear(c.lo, c.hi);
        self.emit(Op::CompEnd { base, dst });
        let settled = self.konst(&Value::Bool(!all));
        self.emit(Op::Load { dst, src: settled });
        self.place(end);
        if pairs {
            self.clear(base + 4, base + 6);
        }
        self.native += 1;
    }

    /// `x else y`: the function it was lowered to, built into the caller. The arguments are
    /// evaluated as for the call; `x` runs as the body of a `try`, `y` as its handler.
    fn else_call(
        &mut self,
        c: &CallFn,
        fc: &FnCode,
        (try_st, body_st, x, handler_st, y): (&St, &St, &Ex, &St, &Ex),
        lvl: usize,
        dst: u32,
    ) {
        let n1 = lvl + 1;
        let mark = self.top;
        let mut map = Vec::with_capacity(c.args.len());
        for (i, arg) in c.args.iter().enumerate() {
            let later_trivial = c.args[i + 1..].iter().all(trivial);
            let src = match arg {
                Ex::Const(val) => self.konst(val),
                // Read where it is: nothing in `x` or `y` can change a name.
                Ex::Local(slot) if !self.lendy || later_trivial => Src::local(*slot),
                Ex::Global(id) if later_trivial => {
                    self.emit(Op::ChkG { id: *id });
                    Src::global(*id)
                }
                _ => {
                    let t = self.alloc();
                    self.into(arg, n1, t);
                    // The copy is read as a place: as often as the function reads it.
                    Src::local(t)
                }
            };
            self.note(n1);
            map.push(src);
        }
        let held = self.top;
        self.emit(Op::DepthChk { f: c.f });
        // The function's statement stands at `n1`, its `try` body and handler one level
        // down, their expressions one more.
        self.note(n1 + 1);
        let (saved_line, handler, end) = (self.line, self.label(), self.label());
        let line_of = |st: &St, or: u32| if st.line != 0 { st.line } else { or };
        let try_line = line_of(try_st, saved_line);
        self.map = Some(map);
        self.line = line_of(body_st, try_line);
        let start = self.pc();
        self.into(x, n1 + 2, dst);
        let stop = self.pc();
        self.line = saved_line;
        self.emit(Op::Jmp { to: end });
        self.place(handler);
        self.line = line_of(handler_st, try_line);
        self.into(y, n1 + 2, dst);
        self.line = saved_line;
        self.place(end);
        self.map = None;
        self.clear(mark, held);
        self.handlers.push(Handler {
            start,
            end: stop,
            target: handler,
            tmp: held,
            lo: 0,
            hi: 0,
            err: None,
            recover_only: true,
        });
        self.native += 1;
        self.top = mark;
        let _ = fc;
    }

    /// Builds a jump to `target` taken when the condition `e`, a node at level `lvl`, is
    /// `sense`.
    fn jump(&mut self, e: &Ex, lvl: usize, sense: bool, target: Label) {
        self.note(lvl);
        let n1 = lvl + 1;
        let mark = self.top;
        match e {
            _ if lvl > DEPTH_CAP => {
                let a = self.last(e, lvl);
                self.jump_on(a, sense, target);
            }
            Ex::Bin(op, pair) => {
                let a = self.first(&pair[0], n1, trivial(&pair[1]));
                let b = self.last(&pair[1], n1);
                let (op, to) = (*op, target);
                self.emit(if sense {
                    Op::JmpCmp { op, a, b, to }
                } else {
                    Op::JmpCmpNot { op, a, b, to }
                });
                self.native += 1;
            }
            Ex::And(pair) | Ex::Or(pair) => {
                // The sense that decides the whole condition at its left side.
                let short = matches!(e, Ex::Or(_));
                if sense == short {
                    self.jump(&pair[0], n1, sense, target);
                    self.jump(&pair[1], n1, sense, target);
                } else {
                    let skip = self.label();
                    self.jump(&pair[0], n1, short, skip);
                    self.jump(&pair[1], n1, sense, target);
                    self.place(skip);
                }
            }
            _ => {
                let a = self.last(e, lvl);
                self.jump_on(a, sense, target);
            }
        }
        self.top = mark;
    }

    fn jump_on(&mut self, a: Src, sense: bool, to: Label) {
        self.emit(if sense {
            Op::JmpIf { a, to }
        } else {
            Op::JmpIfNot { a, to }
        });
        self.native += 1;
    }

    fn block(&mut self, block: &Block, lvl: usize) {
        self.blocks.push((block.lo, block.hi));
        self.stmts(&block.stmts, lvl);
        self.blocks.pop();
        self.clear(block.lo, block.hi);
    }

    fn stmts(&mut self, stmts: &[St], lvl: usize) {
        for st in stmts {
            self.stmt(st, lvl);
        }
    }

    fn tree_st(&mut self, st: &St, lvl: usize) {
        self.sts.push((st.clone(), lvl as u32));
        let x = (self.sts.len() - 1) as u32;
        self.emit(Op::TreeSt { x });
    }

    /// Leaves the blocks opened since the innermost loop's body began.
    fn leave_blocks(&mut self, mark: usize) {
        for at in (mark..self.blocks.len()).rev() {
            let (lo, hi) = self.blocks[at];
            self.clear(lo, hi);
        }
    }

    /// The end of a loop: `next` is where `continue` lands, `brk` where `break` does.
    fn loop_body(&mut self, body: &Block, lvl: usize, brk: Label, next: Label) {
        self.blocks.push((body.lo, body.hi));
        self.loops.push(Loop {
            brk,
            next,
            mark: self.blocks.len(),
        });
        self.stmts(&body.stmts, lvl);
        self.loops.pop();
        self.blocks.pop();
        self.place(next);
        self.clear(body.lo, body.hi);
    }

    fn stmt(&mut self, st: &St, lvl: usize) {
        if lvl > DEPTH_CAP {
            // Statements nested this deep may leave a loop of the list from inside
            // `eval.rs`; such a body is walked as a whole.
            self.fail = true;
            return;
        }
        self.note(lvl);
        let saved_line = self.line;
        if st.line != 0 {
            self.line = st.line;
        }
        let n1 = lvl + 1;
        let mark = self.top;
        match &st.kind {
            StKind::Set(slot, value) => self.into(value, n1, *slot),
            StKind::AddLocal(slot, value) => {
                let src = self.last(value, n1);
                self.emit(Op::AddTo { dst: *slot, src });
                self.native += 1;
            }
            StKind::OpLocal(slot, op, value) => {
                let src = self.last(value, n1);
                self.emit(Op::ArithTo {
                    op: *op,
                    dst: *slot,
                    src,
                });
                self.native += 1;
            }
            StKind::If(cond, then_body, else_body) => {
                let (other, end) = (self.label(), self.label());
                self.jump(cond, n1, false, other);
                self.block(then_body, n1);
                if else_body.stmts.is_empty() && else_body.hi <= else_body.lo {
                    self.place(other);
                } else {
                    self.emit(Op::Jmp { to: end });
                    self.place(other);
                    self.block(else_body, n1);
                }
                self.place(end);
            }
            StKind::Expr(expr) => {
                let t = self.alloc();
                self.into(expr, n1, t);
                self.emit(Op::Clear { lo: t, hi: t + 1 });
            }
            StKind::ExprTail(expr) => {
                let src = self.last(expr, n1);
                self.emit(Op::RetVal { src, hi: mark });
            }
            StKind::Return(value) => {
                let src = match value {
                    Some(expr) => self.last(expr, n1),
                    None => self.konst(&Value::Unit),
                };
                self.emit(Op::Ret { src, hi: mark });
            }
            StKind::Break | StKind::Continue => {
                let is_break = matches!(st.kind, StKind::Break);
                match self.loops.last() {
                    Some(lp) => {
                        let (to, mark) = (if is_break { lp.brk } else { lp.next }, lp.mark);
                        self.leave_blocks(mark);
                        self.emit(Op::Jmp { to });
                    }
                    None => self.emit(Op::Out {
                        kind: if is_break { OUT_BREAK } else { OUT_NEXT },
                    }),
                }
            }
            StKind::While(cond, body) => {
                let (head, brk, next, exit) =
                    (self.label(), self.label(), self.label(), self.label());
                let passes = self.alloc();
                let zero = self.konst(&Value::Int(0));
                self.emit(Op::Load {
                    dst: passes,
                    src: zero,
                });
                // The condition is built twice, before the loop and at the end of the body:
                // a pass is the body and one test, with no jump back to a test at the top.
                self.jump(cond, n1, false, exit);
                self.place(head);
                self.emit(Op::LoopPass { t: passes });
                self.loop_body(body, n1, brk, next);
                self.jump(cond, n1, true, head);
                self.place(brk);
                self.clear(body.lo, body.hi);
                self.place(exit);
                self.emit(Op::Clear {
                    lo: passes,
                    hi: passes + 1,
                });
                self.native += 1;
            }
            StKind::ForRange(f) => {
                let (body, brk, next, exit) =
                    (self.label(), self.label(), self.label(), self.label());
                let base = self.alloc();
                self.alloc();
                self.alloc();
                self.into(&f.start, n1, base);
                self.emit(Op::RangeChk { t: base });
                self.into(&f.end, n1, base + 1);
                self.emit(Op::RangeChk { t: base + 1 });
                self.emit(Op::ForLoop {
                    base,
                    var: f.var,
                    exit,
                });
                self.place(body);
                self.loop_body(&f.body, n1, brk, next);
                self.emit(Op::ForNext {
                    base,
                    var: f.var,
                    body,
                });
                self.place(brk);
                self.clear(f.body.lo, f.body.hi);
                self.place(exit);
                self.emit(Op::Clear {
                    lo: base,
                    hi: base + 3,
                });
                self.native += 1;
            }
            StKind::ForIn(f) => {
                let (head, brk, next, exit) =
                    (self.label(), self.label(), self.label(), self.label());
                let base = self.alloc();
                self.alloc();
                self.into(&f.iter, n1, base);
                self.emit(Op::ForInPrep { base });
                self.emit(Op::ForInNext {
                    base,
                    var: f.var,
                    exit,
                });
                self.place(head);
                self.loop_body(&f.body, n1, brk, next);
                self.emit(Op::ForInMore {
                    base,
                    var: f.var,
                    body: head,
                });
                self.place(brk);
                self.clear(f.body.lo, f.body.hi);
                self.place(exit);
                self.emit(Op::Clear {
                    lo: base,
                    hi: base + 2,
                });
                self.native += 1;
            }
            StKind::IndexSet(s) if s.place.steps.is_empty() => {
                let root = match s.place.root {
                    Some(VarRef::Local(slot)) => Src::local(slot),
                    Some(VarRef::Global(id)) => Src::global(id),
                    _ => {
                        self.tree_st(st, lvl);
                        self.line = saved_line;
                        return;
                    }
                };
                let bump = self.bump(s, root);
                let done = self.label();
                if let Some(bump) = bump {
                    self.bumps.push(bump);
                    let x = (self.bumps.len() - 1) as u32;
                    self.emit(Op::MapBump { x, to: done });
                }
                let val = self.first(&s.value, n1, trivial(&s.index));
                let idx = self.last(&s.index, n1);
                self.emit(Op::IndexSet {
                    root,
                    val,
                    idx,
                    op: s.op,
                });
                self.place(done);
                self.native += 1;
            }
            StKind::IndexSet(s)
                if self.map.is_none()
                    && matches!(&*s.place.steps, [StepEx::Index(_)])
                    && matches!(s.place.root, Some(VarRef::Local(_) | VarRef::Global(_))) =>
            {
                // `grid[i][k] = v`: the value first, then `k`, then `i`, as the tree
                // walker works them out; the place is looked at after all three.
                let root = match s.place.root {
                    Some(VarRef::Local(slot)) => Src::local(slot),
                    Some(VarRef::Global(id)) => Src::global(id),
                    _ => Src::local(0),
                };
                if let [StepEx::Index(inner)] = &*s.place.steps {
                    let val = self.first(&s.value, n1, trivial(&s.index) && trivial(inner));
                    let k = self.first(&s.index, n1, trivial(inner));
                    let i = self.last(inner, n1);
                    self.pairs.push([root, i, k]);
                    let x = (self.pairs.len() - 1) as u32;
                    self.emit(Op::IndexSet2 { val, x, op: s.op });
                    self.native += 1;
                }
            }
            StKind::IndexSet(s)
                if self.map.is_none()
                    && matches!(&*s.place.steps, [StepEx::Field(_)])
                    && matches!(s.place.root, Some(VarRef::Local(_) | VarRef::Global(_))) =>
            {
                // `self.seen[k] = v`: the value first, then `k`, as the tree walker works
                // them out; the object's field is looked at after both (docs/DESIGN_V206.md).
                let root = match s.place.root {
                    Some(VarRef::Local(slot)) => Src::local(slot),
                    Some(VarRef::Global(id)) => Src::global(id),
                    _ => Src::local(0),
                };
                if let [StepEx::Field(field)] = &*s.place.steps {
                    let field = field.clone();
                    let val = self.first(&s.value, n1, trivial(&s.index));
                    let idx = self.last(&s.index, n1);
                    self.pairs.push([root, idx, val]);
                    let p = (self.pairs.len() - 1) as u32;
                    let name = self.field(&field);
                    self.emit(Op::IndexSetField { p, name, op: s.op });
                    self.native += 1;
                }
            }
            StKind::FieldSet(s) if s.place.steps.is_empty() => {
                let root = match s.place.root {
                    Some(VarRef::Local(slot)) => Src::local(slot),
                    Some(VarRef::Global(id)) => Src::global(id),
                    _ => {
                        self.tree_st(st, lvl);
                        self.line = saved_line;
                        return;
                    }
                };
                let val = self.last(&s.value, n1);
                let name = self.field(&s.field);
                self.emit(Op::FieldSet {
                    root,
                    val,
                    name,
                    op: s.op,
                });
                self.native += 1;
            }
            StKind::FieldSet(s)
                if self.map.is_none()
                    && matches!(&*s.place.steps, [StepEx::Index(_)])
                    && matches!(s.place.root, Some(VarRef::Local(_) | VarRef::Global(_))) =>
            {
                // `ps[i].y = v`: the value first, then `i`, as the tree walker works them
                // out; the place is looked at after both.
                let root = match s.place.root {
                    Some(VarRef::Local(slot)) => Src::local(slot),
                    Some(VarRef::Global(id)) => Src::global(id),
                    _ => Src::local(0),
                };
                if let [StepEx::Index(inner)] = &*s.place.steps {
                    let val = self.first(&s.value, n1, trivial(inner));
                    let i = self.last(inner, n1);
                    self.pairs.push([root, i, root]);
                    let x = (self.pairs.len() - 1) as u32;
                    let name = self.field(&s.field);
                    self.emit(Op::FieldSetAt {
                        val,
                        x,
                        name,
                        op: s.op,
                    });
                    self.native += 1;
                }
            }
            StKind::Try(t) => {
                let (handler, end) = (self.label(), self.label());
                let start = self.pc();
                self.blocks.push((t.body.lo, t.body_hi));
                self.stmts(&t.body.stmts, n1);
                self.blocks.pop();
                let stop = self.pc();
                self.clear(t.body.lo, t.body_hi);
                self.emit(Op::Jmp { to: end });
                self.place(handler);
                self.block(&t.handler, n1);
                self.place(end);
                self.handlers.push(Handler {
                    start,
                    end: stop,
                    target: handler,
                    tmp: mark,
                    lo: t.body.lo,
                    hi: t.body_hi,
                    err: t.err,
                    recover_only: t.recover_only,
                });
            }
            StKind::LetScript(id, value) => {
                let src = self.last(value, n1);
                self.emit(Op::LetG { id: *id, src });
            }
            StKind::AssignGlobal(id, value) => {
                let src = self.last(value, n1);
                self.emit(Op::SetG { id: *id, src });
            }
            StKind::AddGlobal(a) => {
                let (found, end) = (self.label(), self.label());
                if a.general.is_some() {
                    // `name = name + more` on a name that does not exist: `eval.rs` knows
                    // how that fails.
                    self.emit(Op::JmpHasG {
                        id: a.id,
                        to: found,
                    });
                    self.tree_st(st, lvl);
                    self.emit(Op::Jmp { to: end });
                }
                self.place(found);
                let src = self.last(&a.rhs, n1);
                self.emit(Op::AddG { id: a.id, src });
                self.place(end);
                self.native += 1;
            }
            StKind::OpGlobal(id, op, value) => {
                let src = self.last(value, n1);
                self.emit(Op::ArithG {
                    op: *op,
                    id: *id,
                    src,
                });
                self.native += 1;
            }
            StKind::IndexSet(_) | StKind::FieldSet(_) | StKind::Raise(_) | StKind::LentStore(_) => {
                self.tree_st(st, lvl)
            }
        }
        self.top = mark;
        self.line = saved_line;
    }

    fn finish(mut self) -> Option<VmCode> {
        self.emit(Op::Out { kind: OUT_END });
        // Places are numbered below 2^30, and a frame must fit the value stack.
        if self.fail || self.native == 0 || self.max_top >= 1 << 20 {
            return None;
        }
        let labels = &self.labels;
        let at = |label: u32| labels[label as usize];
        for op in &mut self.ops {
            match op {
                Op::Jmp { to }
                | Op::JmpIf { to, .. }
                | Op::JmpIfNot { to, .. }
                | Op::JmpCmp { to, .. }
                | Op::JmpCmpNot { to, .. }
                | Op::JmpHasG { to, .. }
                | Op::MapBump { to, .. }
                | Op::SdPush { to, .. }
                | Op::Index2 { to, .. }
                | Op::RowChk { to, .. } => *to = at(*to),
                Op::ForLoop { exit, .. }
                | Op::ForInNext { exit, .. }
                | Op::CompNext { exit, .. } => *exit = at(*exit),
                Op::ForNext { body, .. }
                | Op::ForInMore { body, .. }
                | Op::CompMore { body, .. } => *body = at(*body),
                _ => {}
            }
        }
        // A test that jumps back to the count of a pass makes the count itself.
        for at in 0..self.ops.len() {
            if let Op::JmpCmp { op, a, b, to } = self.ops[at] {
                if let Some(Op::LoopPass { t }) = self.ops.get(to as usize) {
                    if let Ok(t) = u16::try_from(*t) {
                        self.ops[at] = Op::LoopCmp {
                            op,
                            t,
                            a,
                            b,
                            to: to + 1,
                        };
                    }
                }
            }
        }
        // A whole-number literal on the right of a place is carried in the instruction.
        for at in 0..self.ops.len() {
            let int = |b: Src| match self.consts.get(b.at()) {
                Some(Value::Int(k)) if b.kind() == CONST => Some(*k),
                _ => None,
            };
            let lit = |a: Src, b: Src| int(b).filter(|_| a.kind() <= TEMP);
            let cmp = |op: BinOp| int_cmp(op, 0, 0).is_some();
            match self.ops[at] {
                Op::Bin { op, dst, a, b } => {
                    let k = lit(a, b).and_then(|k| i32::try_from(k).ok());
                    if let (Some(k), Ok(dst)) = (k, u16::try_from(dst)) {
                        if !matches!(op, BinOp::And | BinOp::Or) {
                            self.ops[at] = Op::BinK { op, dst, a, b, k };
                        }
                    }
                }
                Op::AddTo { dst, src } => {
                    if let Some(k) = int(src).and_then(|k| i32::try_from(k).ok()) {
                        self.ops[at] = Op::AddToK { dst, src, k };
                    }
                }
                Op::AddG { id, src } => {
                    if let Some(k) = int(src).and_then(|k| i32::try_from(k).ok()) {
                        self.ops[at] = Op::AddGK { id, src, k };
                    }
                }
                Op::JmpCmp { op, a, b, to } if cmp(op) => {
                    if let Some(k) = lit(a, b).and_then(|k| i16::try_from(k).ok()) {
                        self.ops[at] = Op::JmpCmpK { op, k, a, b, to };
                    }
                }
                Op::JmpCmpNot { op, a, b, to } if cmp(op) => {
                    if let Some(k) = lit(a, b).and_then(|k| i16::try_from(k).ok()) {
                        self.ops[at] = Op::JmpCmpNotK { op, k, a, b, to };
                    }
                }
                _ => {}
            }
        }
        for handler in &mut self.handlers {
            handler.target = at(handler.target);
        }
        let small = self.ops.len() <= 8
            && self.ops.iter().all(|op| {
                matches!(
                    op,
                    Op::Load { .. }
                        | Op::Bin { .. }
                        | Op::BinK { .. }
                        | Op::ModK { .. }
                        | Op::DivK { .. }
                        | Op::ModFix { .. }
                        | Op::Clear { .. }
                        | Op::Ret { .. }
                        | Op::RetVal { .. }
                        | Op::Out { .. }
                )
            });
        Some(VmCode {
            ops: self.ops.into(),
            lines: self.lines.into(),
            consts: self.consts.into(),
            exs: self.exs.into(),
            sts: self.sts.into(),
            bcalls: self.bcalls.into(),
            lends: self.lends.into(),
            bumps: self.bumps.into(),
            groups: self.groups.into(),
            pairs: self.pairs.into(),
            vals: self.vals.into(),
            meths: self.meths.into(),
            keys: self.keys.into(),
            recs: self.recs.into(),
            muts: self.muts.into(),
            lits: self.lits.into(),
            fields: self.fields.into(),
            handlers: self.handlers.into(),
            nslots: self.nslots,
            unit: 0,
            frame: self.max_top as usize,
            dmax: self.dmax + 1,
            small,
            jit: crate::vmjit::JitCell::new(),
        })
    }
}

fn build(
    fns: &[FnCode],
    models: &[crate::resolve::ModelCode],
    nslots: usize,
    stmts: &[St],
) -> Option<VmCode> {
    let mut b = Builder::new(fns, models, nslots, stmts);
    b.stmts(stmts, 0);
    b.finish()
}

/// Gives every function body, the script and every route its instruction list.
pub(crate) fn compile_all(code: &mut Compiled) {
    let lists: Vec<Option<VmCode>> = code
        .fns
        .iter()
        .map(|fc| build(&code.fns, &code.models, fc.nslots, &fc.body))
        .collect();
    let top = build(
        &code.fns,
        &code.models,
        code.top.nslots,
        &code.top.block.stmts,
    );
    let routes: Vec<Option<VmCode>> = code
        .routes
        .iter()
        .map(|route| {
            build(
                &code.fns,
                &code.models,
                route.unit.nslots,
                &route.unit.block.stmts,
            )
        })
        .collect();
    for (at, (fc, list)) in code.fns.iter_mut().zip(lists).enumerate() {
        fc.vm = list.map(|mut list| {
            list.unit = at as u32 + 1;
            list
        });
    }
    code.top.vm = top;
    for (route, list) in code.routes.iter_mut().zip(routes) {
        route.unit.vm = list;
    }
    if std::env::var_os("AHSARE_VM_DUMP").is_some() {
        for fc in code.fns.iter() {
            if let Some(vc) = &fc.vm {
                eprintln!("fn {} nparams={} {}", fc.name, fc.nparams, vc.dump());
            }
        }
        if let Some(vc) = &code.top.vm {
            eprintln!("script {}", vc.dump());
        }
    }
}

impl VmCode {
    /// Whether the statement `Op::TreeSt { x }` runs is a `raise`.
    #[cfg_attr(
        not(all(feature = "jit", not(target_arch = "wasm32"))),
        allow(dead_code)
    )]
    pub(crate) fn st_raises(&self, x: u32) -> bool {
        matches!(self.sts[x as usize].0.kind, StKind::Raise(_))
    }

    /// How many temporaries the record [`Op::Rec`] `x` makes takes its given fields from.
    #[cfg_attr(
        not(all(feature = "jit", not(target_arch = "wasm32"))),
        allow(dead_code)
    )]
    pub(crate) fn recs_given(&self, x: usize) -> usize {
        self.recs[x]
            .parts
            .iter()
            .filter(|p| matches!(p, RecPart::Temp(_)))
            .count()
    }

    /// How many instructions the list has.
    #[cfg_attr(
        not(all(feature = "jit", not(target_arch = "wasm32"))),
        allow(dead_code)
    )]
    pub(crate) fn len(&self) -> usize {
        self.ops.len()
    }

    /// The list as text, one instruction a line (a debugging aid).
    pub(crate) fn dump(&self) -> String {
        use std::fmt::Write;
        let mut out = format!(
            "nslots={} frame={} dmax={} consts={:?}\n",
            self.nslots, self.frame, self.dmax, self.consts
        );
        for (pc, op) in self.ops.iter().enumerate() {
            let _ = writeln!(out, "  {pc:4} L{:<4} {op:?}", self.lines[pc]);
        }
        for h in self.handlers.iter() {
            let _ = writeln!(out, "  try {}..{} -> {}", h.start, h.end, h.target);
        }
        for (x, (name, argc, _)) in self.bcalls.iter().enumerate() {
            let _ = writeln!(out, "  call {x}: {name}/{argc}");
        }
        out
    }
}

// ----- running ------------------------------------------------------------------------------

/// A call the list is in the middle of: what the calling body goes on with. A call from
/// one list into another needs no native call: the loop that runs the lists keeps these.
#[derive(Clone, Copy)]
pub(crate) struct VmFrame {
    /// The calling function, [`ROOT`] for the body the run began with.
    caller: u32,
    /// The calling instruction.
    pc: u32,
    dst: u32,
    /// Where the calling body's frame starts.
    fb: u32,
    nest: u32,
    /// The entry of the caller's `lends` the call was made for, [`NO_LEND`] for a plain call.
    lend: u32,
}

const ROOT: u32 = u32::MAX;
const NO_LEND: u32 = u32::MAX;

/// The value a literal, a place or a temporary holds, read where it is.
#[cfg_attr(debug_assertions, inline)]
#[cfg_attr(not(debug_assertions), inline(always))]
fn held<'v>(slots: &'v [Value], consts: &'v [Value], s: Src) -> &'v Value {
    if s.kind() == CONST {
        &consts[s.at()]
    } else {
        &slots[s.at()]
    }
}

/// A method that changes its target ([`Op::MutM`]): its name and the temporaries that
/// hold its arguments.
pub(crate) type MutCall = (Box<str>, Box<[u32]>);

/// A method that changes nothing, called by [`Op::Meth`]: its name and where its arguments
/// are read.
pub(crate) struct Meth {
    pub(crate) name: Box<str>,
    pub(crate) args: Box<[Src]>,
}

/// The method `m` on what `a` holds, its arguments read where they are; `None` when a
/// script name it reads has no value (yet).
#[inline]
fn meth_call(
    script: &[Option<Value>],
    slots: &[Value],
    consts: &[Value],
    m: &Meth,
    a: Src,
) -> Option<Result<Value, LangError>> {
    let target = peek(script, slots, consts, a)?;
    Some(match &*m.args {
        [] => eval_method_call(target, &m.name, &[]),
        [x] => {
            let x = peek(script, slots, consts, *x)?;
            // `key in map`, the commonest test a loop makes: the map read in place.
            if let (Value::Map(map), "contains") = (target, &*m.name) {
                match x {
                    Value::Str(key) if !key.starts_with(crate::map_keys::MARK) => {
                        return Some(Ok(Value::Bool(map.contains_key(key))));
                    }
                    Value::Int(n) => {
                        return Some(Ok(Value::Bool(map.find_int(*n).is_some())));
                    }
                    // `(r, c) in seen`: the key written out where the tuple is, with no text
                    // made when its items are whole numbers.
                    Value::List(t)
                        if matches!(t.items(), Items::Int(_)) && !t.shape().is_bytes() =>
                    {
                        if let Items::Int(ns) = t.items() {
                            return Some(Ok(Value::Bool(crate::map_keys::with_int_tuple_key(
                                ns.iter().copied(),
                                |k| map.find_formless(k).is_some(),
                            ))));
                        }
                    }
                    Value::List(_) => {
                        return Some(
                            crate::map_keys::key_of(x).map(|k| Value::Bool(map.contains_key(&k))),
                        );
                    }
                    _ => {}
                }
            }
            eval_method_call(target, &m.name, std::slice::from_ref(x))
        }
        // `xs[a:b]` of a list with whole-number or missing bounds: the part copied from where
        // the list is, the bounds read where they are.
        [lo, hi] if &*m.name == "slice" && matches!(target, Value::List(_)) => {
            let lo = peek(script, slots, consts, *lo)?;
            let hi = peek(script, slots, consts, *hi)?;
            match (target, lo, hi) {
                (Value::List(items), Value::Unit | Value::Int(_), Value::Unit | Value::Int(_)) => {
                    stdlib::slice_bounds(lo, hi, items.len()).map(|(a, b)| {
                        Value::List(
                            crate::list::List::from_items(items.items().slice(a, b))
                                .shaped(items.shape()),
                        )
                    })
                }
                _ => eval_method_call(target, &m.name, &[lo.clone(), hi.clone()]),
            }
        }
        // `m.get(key, default)` with a text key: read in place, nothing copied but the answer.
        [k, d] if &*m.name == "get" && matches!(target, Value::Map(_)) => {
            let key = peek(script, slots, consts, *k)?;
            let default = peek(script, slots, consts, *d)?;
            match (target, key) {
                (Value::Map(map), Value::Str(key)) if !key.starts_with(crate::map_keys::MARK) => {
                    Ok(map
                        .get(key.as_str())
                        .cloned()
                        .unwrap_or_else(|| default.clone()))
                }
                (Value::Map(map), Value::Int(n)) => {
                    Ok(map.get_int(*n).cloned().unwrap_or_else(|| default.clone()))
                }
                // `counts.get((a, b), 0)`: a tuple of whole numbers asked with no text made.
                (Value::Map(map), Value::List(t))
                    if matches!(t.items(), Items::Int(_)) && !t.shape().is_bytes() =>
                {
                    let Items::Int(ns) = t.items() else {
                        unreachable!("checked just above")
                    };
                    Ok(
                        crate::map_keys::with_int_tuple_key(ns.iter().copied(), |k| {
                            map.find_formless(k).and_then(|at| map.value_at(at)).cloned()
                        })
                        .unwrap_or_else(|| default.clone()),
                    )
                }
                _ => eval_method_call(target, &m.name, &[key.clone(), default.clone()]),
            }
        }
        many => {
            let mut args = [Value::Unit, Value::Unit, Value::Unit, Value::Unit];
            for (slot, src) in args.iter_mut().zip(many.iter()) {
                *slot = peek(script, slots, consts, *src)?.clone();
            }
            eval_method_call(target, &m.name, &args[..many.len()])
        }
    })
}

/// As [`held`], and a script-level name the script has bound.
#[cfg_attr(debug_assertions, inline)]
#[cfg_attr(not(debug_assertions), inline(always))]
fn peek<'v>(
    script: &'v [Option<Value>],
    slots: &'v [Value],
    consts: &'v [Value],
    s: Src,
) -> Option<&'v Value> {
    match s.kind() {
        CONST => Some(&consts[s.at()]),
        GLOBAL => match script.get(s.at()) {
            Some(Some(val)) => Some(val),
            _ => None,
        },
        _ => Some(&slots[s.at()]),
    }
}

/// `val` as `__py_str` writes it: Python's text of it, a secret refused as there.
#[inline(never)]
fn python_shown(val: &Value) -> Result<String, LangError> {
    if val.contains_secret() {
        val.to_observable_string(crate::pyrt::STR_FN)?;
    }
    let mut out = String::new();
    crate::pyrt::python_text(val, false, &mut out);
    Ok(out)
}

/// Adds what `src` holds to the text in `slots[t]` in place, when that is a text and `src`
/// holds a whole number or another text; `false` (nothing done) otherwise.
#[inline]
fn str_add_in_place(
    script: &[Option<Value>],
    slots: &mut [Value],
    consts: &[Value],
    t: usize,
    src: Src,
) -> bool {
    let at = src.at();
    if let Some(n) = int_of(script, slots, consts, src) {
        return match &mut slots[t] {
            Value::Str(out) => {
                out.push_int(n);
                true
            }
            _ => false,
        };
    }
    let (from, out): (Option<&Value>, &mut Value) = match src.kind() {
        CONST => (consts.get(at), &mut slots[t]),
        GLOBAL => (script.get(at).and_then(Option::as_ref), &mut slots[t]),
        _ if at < t => {
            let (low, high) = slots.split_at_mut(t);
            (Some(&low[at]), &mut high[0])
        }
        _ if at > t => {
            let (low, high) = slots.split_at_mut(at);
            (Some(&high[0]), &mut low[t])
        }
        _ => return false,
    };
    match (from, out) {
        (Some(Value::Str(text)), Value::Str(out)) => {
            out.push_str(text);
            true
        }
        _ => false,
    }
}

/// The Int an operand holds.
#[cfg_attr(debug_assertions, inline)]
#[cfg_attr(not(debug_assertions), inline(always))]
fn int_of(script: &[Option<Value>], slots: &[Value], consts: &[Value], s: Src) -> Option<i64> {
    match peek(script, slots, consts, s) {
        Some(Value::Int(n)) => Some(*n),
        _ => None,
    }
}

/// Reads an operand that is no script-level name: a temporary is `Unit` afterwards.
#[cfg_attr(debug_assertions, inline)]
#[cfg_attr(not(debug_assertions), inline(always))]
fn take_held(slots: &mut [Value], consts: &[Value], s: Src) -> Value {
    match s.kind() {
        TEMP => std::mem::replace(&mut slots[s.at()], Value::Unit),
        CONST => copy_of(&consts[s.at()]),
        _ => copy_of(&slots[s.at()]),
    }
}

/// Empties a temporary that was read where it is.
#[cfg_attr(debug_assertions, inline)]
#[cfg_attr(not(debug_assertions), inline(always))]
fn release(slots: &mut [Value], s: Src) {
    if s.kind() == TEMP {
        put(&mut slots[s.at()], Value::Unit);
    }
}

/// [`release`] of a temporary that holds a number: nothing to give back.
#[cfg_attr(debug_assertions, inline)]
#[cfg_attr(not(debug_assertions), inline(always))]
fn release_plain(slots: &mut [Value], s: Src) {
    if s.kind() == TEMP {
        std::mem::forget(std::mem::replace(&mut slots[s.at()], Value::Unit));
    }
}

/// The next element of the comprehension whose temporaries start at `b`, put in `var`;
/// `false` when there is none. A range's next number, or the next item of the list.
#[inline]
fn comp_step(slots: &mut [Value], b: usize, var: usize) -> bool {
    if let Value::Int(cur) = slots[b] {
        let end = int_at(slots, b + 1);
        if cur >= end {
            return false;
        }
        put(&mut slots[var], Value::Int(cur));
        set_int(&mut slots[b], cur + 1);
        return true;
    }
    let at = int_at(slots, b + 1) as usize;
    let found = match &slots[b] {
        Value::List(items) => items.items().item(at),
        _ => None,
    };
    let Some(found) = found else {
        return false;
    };
    match found {
        ItemRef::Plain(item) => put_plain(&mut slots[var], item),
        ItemRef::Value(found) => {
            let item = found.clone();
            put(&mut slots[var], item);
        }
    }
    set_int(&mut slots[b + 1], at as i64 + 1);
    true
}

/// A number that grows by one with each pass of the comprehension whose temporaries start
/// at `b`: the range's next number, or the list's next position.
#[inline(always)]
fn comp_pass(slots: &[Value], b: usize) -> usize {
    match slots[b] {
        Value::Int(cur) => cur as usize,
        _ => int_at(slots, b + 1) as usize,
    }
}

/// Starts a comprehension ([`Op::CompPrep`]).
#[inline(never)]
fn comp_prep(slots: &mut [Value], b: usize, op: Op) -> Result<(), LangError> {
    let Op::CompPrep {
        range,
        cond,
        map,
        pairs,
        items,
        meth,
        by,
        ..
    } = op
    else {
        unreachable!("only `CompPrep` is given")
    };
    if items {
        // The keys are walked; the values wait at `b + 5`, the last first.
        let (keys, values) = match &slots[b] {
            Value::Map(m) => (
                Value::list(m.keys().map(|k| crate::map_keys::value_of(k)).collect()),
                Value::list(m.values().rev().cloned().collect()),
            ),
            other if meth => (eval_method_call(other, "items", &[])?, Value::Unit),
            // What `__pairs` gives for anything but a map: the value itself.
            _ => (std::mem::replace(&mut slots[b], Value::Unit), Value::Unit),
        };
        put(&mut slots[b], keys);
        put(&mut slots[b + 5], values);
    } else if pairs {
        put(&mut slots[b + 5], Value::Unit);
    }
    let count = if range {
        // Both ends were checked as they were worked out.
        let s0 = extract_range_bound(&slots[b])?;
        let e0 = extract_range_bound(&slots[b + 1])?;
        if e0 > s0 && (i128::from(e0) - i128::from(s0)) > stdlib::MAX_BUILT_LEN as i128 {
            return Err(LangError::RuntimeError(format!(
                "Range size exceeds limit ({})",
                stdlib::MAX_BUILT_LEN
            )));
        }
        put(&mut slots[b], Value::Int(s0));
        put(&mut slots[b + 1], Value::Int(e0));
        if e0 > s0 {
            (e0 - s0) as usize
        } else {
            0
        }
    } else {
        let items = match std::mem::replace(&mut slots[b], Value::Unit) {
            Value::List(items) => items,
            other => List::new(stdlib::iteration_items(other)?),
        };
        let count = items.len();
        slots[b] = Value::List(items);
        put(&mut slots[b + 1], Value::Int(0));
        count
    };
    if count > MAX_LOOP_ITERATIONS {
        return Err(loop_limit());
    }
    let out = if map {
        Value::map(crate::Dict::new())
    } else {
        Value::List(List::new(Vec::new()))
    };
    if by != 0 {
        let x = by_items(b as u32, pairs) as usize;
        put(&mut slots[x], Value::List(List::new(Vec::new())));
    }
    put(&mut slots[b + 2], out);
    put(
        &mut slots[b + 3],
        Value::Int(if cond { 0 } else { count as i64 }),
    );
    Ok(())
}

/// A list of the `n` values in the temporaries from `base`, taken out of them.
#[inline(never)]
fn list_new(slots: &mut [Value], base: usize, n: usize, tuple: bool) -> Value {
    let mut out = crate::list::Builder::new(n);
    for slot in &mut slots[base..base + n] {
        out.push(std::mem::replace(slot, Value::Unit));
    }
    Value::List(out.finish().into_tuple(tuple))
}

/// A map of `keys` and the values in the temporaries from `base`, in the order written.
#[inline(never)]
fn map_new(slots: &mut [Value], base: usize, keys: &MapKeys) -> Value {
    let values = &mut slots[base..base + keys.keys.len()];
    if keys.unique {
        let entries = keys
            .keys
            .iter()
            .zip(values)
            .map(|(key, slot)| (key.clone(), std::mem::replace(slot, Value::Unit)))
            .collect();
        return Value::map(crate::Dict::from_unique(entries, keys.sorted));
    }
    let mut map = crate::Dict::new();
    for (key, slot) in keys.keys.iter().zip(values) {
        map.insert(key.as_str(), std::mem::replace(slot, Value::Unit));
    }
    Value::map(map)
}

/// The keys of a written-out map, made once when the instructions are made.
pub(crate) struct MapKeys {
    keys: Box<[crate::text::Text]>,
    /// No key comes twice: the map is the keys in the order written.
    unique: bool,
    /// The keys are in increasing order as written.
    sorted: bool,
}

impl MapKeys {
    fn new(keys: Vec<String>) -> MapKeys {
        let unique = {
            let mut seen: Vec<&str> = keys.iter().map(String::as_str).collect();
            seen.sort_unstable();
            seen.windows(2).all(|w| w[0] != w[1])
        };
        let sorted = keys.windows(2).all(|w| w[0] < w[1]);
        MapKeys {
            keys: keys.into_iter().map(crate::text::Text::from).collect(),
            unique,
            sorted,
        }
    }

    #[cfg_attr(
        not(all(feature = "jit", not(target_arch = "wasm32"))),
        allow(dead_code)
    )]
    pub(crate) fn len(&self) -> usize {
        self.keys.len()
    }
}

/// [`Op::CompPrep`]'s `by`: the elements in the order of their keys.
pub(crate) const BY_SORT: u8 = 1;
/// The first element with the largest key.
pub(crate) const BY_MAX: u8 = 2;
/// The first element with the smallest key.
pub(crate) const BY_MIN: u8 = 3;

/// The `by` of a call of `name` given pairs; 0 for any other name.
fn by_kind(name: &str) -> u8 {
    match name {
        stdlib::BY_FN => BY_SORT,
        stdlib::MAXBY_FN => BY_MAX,
        stdlib::MINBY_FN => BY_MIN,
        _ => 0,
    }
}

/// Where the elements of a comprehension at `base` wait for its keys' order.
fn by_items(base: u32, pairs: bool) -> u32 {
    base + if pairs { 6 } else { 4 }
}

/// Where [`Op::Rec`] finds one field of the record it makes.
#[derive(Clone)]
enum RecPart {
    /// The temporary this many places from the instruction's `base`.
    Temp(u32),
    /// A default that is a constant.
    Const(Value),
}

/// A record [`Op::Rec`] makes: its shape and its fields in the shape's order.
pub(crate) struct RecMake {
    shape: &'static crate::value::Shape,
    parts: Box<[RecPart]>,
}

/// The operator of a function `habit_ops.rs` writes for an operator a class takes
/// (`__py_o_add`), where two numbers give what the plain operator gives.
/// A method an operator found for a class: the running program, the operator's function,
/// the shape of the class's records and the method (`u32::MAX` when it has none of its own).
pub(crate) type OCallHit = (usize, u32, usize, u32);

/// The method `__py_c_<class>___<op>__` of two parameters that the operator function `f`
/// (`__py_o_add`, ...) calls first for an object of `class` (`habit_ops::cases`), found once.
/// A class of the library, an operator not taken here and a method with more parameters (it
/// takes defaults) leave the call to `f`.
#[cold]
#[inline(never)]
fn ocall_method_find(fns: &[crate::resolve::FnCode], op: BinOp, class: &str) -> Option<u32> {
    let dunder = match op {
        BinOp::Add => "__add__",
        BinOp::Sub => "__sub__",
        BinOp::Mul => "__mul__",
        BinOp::Lt => "__lt__",
        BinOp::Le => "__le__",
        BinOp::Gt => "__gt__",
        BinOp::Ge => "__ge__",
        _ => return None,
    };
    if class.starts_with("__") {
        return None;
    }
    let want = format!("__py_c_{class}_{dunder}");
    fns.iter()
        .position(|fc| *fc.name == *want && fc.nparams == 2)
        .map(|i| i as u32)
}

#[inline]
fn ocall_method(
    cache: &mut Vec<OCallHit>,
    code: usize,
    fns: &[crate::resolve::FnCode],
    f: u32,
    op: BinOp,
    r: &crate::value::Record,
) -> Option<u32> {
    let shape = r.shape_id();
    if let Some(hit) = cache
        .iter()
        .find(|h| h.2 == shape && h.1 == f && h.0 == code)
    {
        return (hit.3 != u32::MAX).then_some(hit.3);
    }
    let found = ocall_method_find(fns, op, r.name());
    if cache.len() < 64 {
        cache.push((code, f, shape, found.unwrap_or(u32::MAX)));
    }
    found
}

impl AhsareInterpreter {
    /// The function an operator calls for `left`: its class's own method where it has one
    /// (`ocall_method`), else the operator's function `f` (docs/DESIGN_V194.md).
    #[cfg_attr(
        not(all(feature = "jit", not(target_arch = "wasm32"))),
        allow(dead_code)
    )]
    pub(crate) fn ocall_target(&mut self, code: &Compiled, f: u32, op: BinOp, left: &Value) -> u32 {
        match left {
            Value::Model(r) => {
                let at = std::ptr::from_ref(code) as usize;
                ocall_method(&mut self.ocall_cache, at, &code.fns, f, op, r).unwrap_or(f)
            }
            _ => f,
        }
    }
}

fn operator_of(name: &str) -> Option<BinOp> {
    Some(match name.strip_prefix("__py_o_")? {
        "add" => BinOp::Add,
        "sub" => BinOp::Sub,
        "mul" => BinOp::Mul,
        "lt" => BinOp::Lt,
        "le" => BinOp::Le,
        "gt" => BinOp::Gt,
        "ge" => BinOp::Ge,
        "eq" => BinOp::Eq,
        _ => return None,
    })
}

/// [`Op::Rec`]: the record, its given fields taken out of their temporaries.
#[inline(never)]
fn rec_make(slots: &mut [Value], base: usize, rec: &RecMake) -> Value {
    let values: Arc<[Value]> = rec
        .parts
        .iter()
        .map(|part| match part {
            RecPart::Temp(at) => std::mem::replace(&mut slots[base + *at as usize], Value::Unit),
            RecPart::Const(value) => value.clone(),
        })
        .collect();
    Value::Model(crate::value::Record::from_parts(rec.shape, values))
}

/// [`Op::Show`]: the value at `t` as the text `print` writes of it.
#[inline(never)]
fn show(slots: &mut [Value], t: usize) -> Result<(), LangError> {
    let shown = slots[t].to_observable_string("print")?;
    put(&mut slots[t], Value::Str(crate::Text::from(shown)));
    Ok(())
}

/// [`Op::CompKey`]: the key and the element taken out of `t` and `t + 1` onto their lists.
#[inline(never)]
fn comp_key(slots: &mut [Value], b: usize, t: usize, x: usize) {
    let key = std::mem::replace(&mut slots[t], Value::Unit);
    let item = std::mem::replace(&mut slots[t + 1], Value::Unit);
    if let Value::List(keys) = &mut slots[b + 2] {
        keys.items_mut().push(key);
    }
    if let Value::List(items) = &mut slots[x] {
        items.items_mut().push(item);
    }
}

/// [`Op::CompByEnd`]: what the keys and the elements make, the temporaries emptied.
#[inline(never)]
fn comp_by_end(slots: &mut [Value], b: usize, x: usize, by: u8) -> Result<Value, LangError> {
    let keys = std::mem::replace(&mut slots[b + 2], Value::Unit);
    let items = std::mem::replace(&mut slots[x], Value::Unit);
    clear(slots, b as Slot, (b + 4) as Slot);
    let (Value::List(keys), Value::List(items)) = (keys, items) else {
        return Err(LangError::RuntimeError(
            "internal: a comprehension lost its keys".into(),
        ));
    };
    let (keys, items) = (keys.into_vec(), items.into_vec());
    match by {
        BY_SORT => stdlib::by_sorted(&keys, items),
        _ => stdlib::by_best(keys, items, by == BY_MIN),
    }
}

/// `m.items()` as its target and `true`; anything else as it is.
fn items_of(x: &Ex) -> (&Ex, bool) {
    match x {
        Ex::Method(m) if m.args.is_empty() && &*m.method == "items" => (&m.target, true),
        other => (other, false),
    }
}

/// Whether a comprehension is worked as instructions: one name, or two over anything but a
/// range (whose numbers cannot be split; `eval.rs` says so).
fn comp_native(c: &CompEx) -> bool {
    match c.vars.len() {
        1 => true,
        2 => !matches!(c.iter, Ex::Range(_)),
        _ => false,
    }
}

/// [`Op::CompSplit`]: a list of two is split as it is, anything else as `a, b = v` splits it
/// (or says why it cannot), before anything is changed.
#[inline(never)]
fn comp_split(slots: &mut [Value], t: usize, a: usize, b: usize) -> Result<(), LangError> {
    if let Value::List(values) = &mut slots[t + 1] {
        let value = values.items_mut().pop();
        let key = std::mem::replace(&mut slots[t], Value::Unit);
        put(&mut slots[a], key);
        put(&mut slots[b], value.unwrap_or(Value::Unit));
        return Ok(());
    }
    let (x, y) = match &slots[t] {
        Value::List(items) if items.len() == 2 => (items.get(0), items.get(1)),
        other => {
            let width = Value::Int(2);
            let split = stdlib::call_function(stdlib::UNPACK_FN, &[other.clone(), width])?;
            match split {
                Some(Value::List(items)) => (items.get(0), items.get(1)),
                _ => (None, None),
            }
        }
    };
    put(&mut slots[t], Value::Unit);
    put(&mut slots[a], x.unwrap_or(Value::Unit));
    put(&mut slots[b], y.unwrap_or(Value::Unit));
    Ok(())
}

/// [`Op::CompPut`]: the key at `t` gets the value at `t + 1`; the key's error (a secret)
/// leaves both where they are.
#[inline(never)]
fn comp_put(slots: &mut [Value], b: usize, t: usize) -> Result<(), LangError> {
    // A whole-number key goes in by its number: its text is written only when it is new.
    if let Value::Int(n) = slots[t] {
        let value = std::mem::replace(&mut slots[t + 1], Value::Unit);
        if let Value::Map(out) = &mut slots[b + 2] {
            crate::value::to_change(out).put_int(n, value);
        }
        return Ok(());
    }
    let key = crate::map_keys::key_text(&slots[t])?;
    let value = std::mem::replace(&mut slots[t + 1], Value::Unit);
    put(&mut slots[t], Value::Unit);
    if let Value::Map(out) = &mut slots[b + 2] {
        crate::value::to_change(out).put(&key, value);
    }
    Ok(())
}

/// The element in the temporary `t` joins the list the comprehension at `b` builds, made
/// with the room `b + 3` holds when it gets its first element (as `list::Builder` does).
#[inline(never)]
fn comp_push(slots: &mut [Value], b: usize, t: usize) {
    let value = std::mem::replace(&mut slots[t], Value::Unit);
    let room = int_at(slots, b + 3).max(0) as usize;
    if let Value::List(out) = &mut slots[b + 2] {
        let items = out.items_mut();
        if items.len() == 0 {
            *items = crate::list::Items::first(value, room);
        } else {
            items.push(value);
        }
    }
}

/// One step of a `for` loop over a text: the character at byte `at` of the text in
/// `slots[b]` goes to `slots[var]`, and `slots[b + 1]` moves past it; false at the end. The
/// text is walked where it lies, not first cut into a list of one-character texts.
#[inline]
fn text_next(slots: &mut [Value], b: usize, var: usize, at: usize) -> bool {
    let c = match &slots[b] {
        Value::Str(t) => match t.as_str().get(at..).and_then(|rest| rest.chars().next()) {
            Some(c) => c,
            None => return false,
        },
        _ => return false,
    };
    put(&mut slots[var], Value::Str(crate::Text::from(c)));
    set_int(&mut slots[b + 1], (at + c.len_utf8()) as i64);
    true
}

/// `*slot = n` for a place only the loop itself writes: it holds a count, nothing to free.
#[cfg_attr(debug_assertions, inline)]
#[cfg_attr(not(debug_assertions), inline(always))]
fn set_int(slot: &mut Value, n: i64) {
    std::mem::forget(std::mem::replace(slot, Value::Int(n)));
}

#[cfg_attr(debug_assertions, inline)]
#[cfg_attr(not(debug_assertions), inline(always))]
fn int_at(slots: &[Value], at: usize) -> i64 {
    match &slots[at] {
        Value::Int(n) => *n,
        _ => 0,
    }
}

/// What the lent parameter of the function `fc`, whose frame is `slots`, gives back: the
/// value it had when it was given a new one, else its last.
pub(crate) fn lent_back(fc: Option<&FnCode>, slots: &mut [Value]) -> Value {
    let Some(param) = fc
        .and_then(|fc| fc.lent.as_deref())
        .and_then(|lent| lent.first())
    else {
        return Value::Unit;
    };
    let from = match param.det {
        Some((flag, kept)) if matches!(slots[flag as usize], Value::Bool(true)) => kept,
        _ => param.index,
    };
    std::mem::replace(&mut slots[from as usize], Value::Unit)
}

/// Appends `n` as `Display` writes it.
fn var_of(root: Src) -> VarRef {
    if root.kind() == GLOBAL {
        VarRef::Global(root.at() as u32)
    } else {
        VarRef::Local(root.at() as Slot)
    }
}

impl AhsareInterpreter {
    #[cfg_attr(debug_assertions, inline)]
    #[cfg_attr(not(debug_assertions), inline(always))]
    fn take(&self, slots: &mut [Value], consts: &[Value], s: Src) -> Result<Value, LangError> {
        if s.kind() == GLOBAL {
            return self.read_global(s.at() as u32);
        }
        Ok(take_held(slots, consts, s))
    }

    /// Runs the instruction list `root` in the frame `act` holds; `root_nest` is the
    /// nesting level of the body's statements. The caller has made sure the list may run
    /// here.
    ///
    /// A call of a function that has a list of its own, and may run it, goes on in this
    /// same loop: the called frame starts at the arguments, and [`VmFrame`] remembers where
    /// the caller goes on. So a call costs no native stack; any other call is made the way
    /// `eval.rs` makes it.
    #[cfg_attr(debug_assertions, inline)]
    #[cfg_attr(not(debug_assertions), inline(always))]
    pub(crate) fn vm_run(
        &mut self,
        root: &VmCode,
        act: &mut Act<'_>,
        root_nest: usize,
    ) -> Result<Flow, LangError> {
        self.vm_run_from::<false>(root, act, root_nest, 0, 0)
    }

    /// Runs the instructions `pc..stop` of the list `root` (with every call they make), for
    /// machine code that has no answer of its own for them (`vmjit.rs`): until the body is
    /// about to run an instruction outside them. `Ok(Some(pc))` is that instruction;
    /// `Ok(None)` says the body has ended, with `flow`.
    #[cfg_attr(
        not(all(feature = "jit", not(target_arch = "wasm32"))),
        allow(dead_code)
    )]
    pub(crate) fn vm_step(
        &mut self,
        root: &VmCode,
        act: &mut Act<'_>,
        root_nest: usize,
        pc: usize,
        stop: usize,
    ) -> Result<(Option<usize>, Flow), LangError> {
        self.vm_step_at = usize::MAX;
        let flow = self.vm_run_from::<true>(root, act, root_nest, pc, stop)?;
        let at = std::mem::replace(&mut self.vm_step_at, usize::MAX);
        Ok(((at != usize::MAX).then_some(at), flow))
    }

    /// The common case of the instruction `pc` of `root`, for machine code (`vmjit.rs`):
    /// [`FAST_DONE`] when it was carried out as `vm.rs` would; [`FAST_NEXT`] when it was
    /// found to have nothing to do and the list goes on with the next instruction;
    /// [`FAST_SLOW`] when nothing was changed and the instruction must run the usual way.
    #[inline(always)]
    #[cfg_attr(
        not(all(feature = "jit", not(target_arch = "wasm32"))),
        allow(dead_code)
    )]
    pub(crate) fn vm_fast<const K: u8>(
        &mut self,
        root: &VmCode,
        slots: &mut [Value],
        pc: usize,
        depth: usize,
    ) -> u64 {
        if self.secrets_seen {
            return FAST_SLOW;
        }
        let consts = &*root.consts;
        match root.ops[pc] {
            Op::Load { dst, src } if K == FK_LOAD => {
                let val = match src.kind() {
                    GLOBAL => match self.script.get(src.at()) {
                        Some(Some(val)) => copy_of(val),
                        _ => return FAST_SLOW,
                    },
                    _ => take_held(slots, consts, src),
                };
                put(&mut slots[dst as usize], val);
            }
            Op::Index { dst, a, i } if K == FK_INDEX => {
                let found = match (
                    peek(&self.script, slots, consts, a),
                    peek(&self.script, slots, consts, i),
                ) {
                    (Some(Value::List(items)), Some(Value::Int(n))) => {
                        usize::try_from(*n).ok().and_then(|n| items.get(n))
                    }
                    (Some(Value::Map(map)), Some(Value::Str(key)))
                        if !key.starts_with(crate::map_keys::MARK) =>
                    {
                        map.get(key.as_str()).map(copy_of)
                    }
                    (Some(Value::Str(text)), Some(Value::Int(n))) => usize::try_from(*n)
                        .ok()
                        .filter(|n| *n < text.char_len())
                        .and_then(|n| text.char_at(n))
                        .map(|c| Value::Str(crate::Text::from(c))),
                    _ => None,
                };
                let Some(val) = found else {
                    return FAST_SLOW;
                };
                release(slots, a);
                release(slots, i);
                put(&mut slots[dst as usize], val);
            }
            Op::Len { dst, a, .. } if K == FK_LEN => {
                let n = match peek(&self.script, slots, consts, a) {
                    Some(Value::List(items)) => items.len(),
                    Some(Value::Map(map)) => map.len(),
                    Some(Value::Str(s)) => s.char_len(),
                    _ => return FAST_SLOW,
                };
                put(&mut slots[dst as usize], Value::Int(n as i64));
            }
            Op::IndexSet {
                root: place,
                val,
                idx,
                op: None,
            } if K == FK_ISET && idx.kind() != GLOBAL && place.kind() != CONST => {
                // As `vm_index_set` does it: a position a list has, or a text key of a map.
                if val.kind() == GLOBAL && !matches!(self.script.get(val.at()), Some(Some(_))) {
                    return FAST_SLOW;
                }
                let target = if place.kind() == GLOBAL {
                    match self.script.get(place.at()) {
                        Some(Some(target)) => target,
                        _ => return FAST_SLOW,
                    }
                } else {
                    &slots[place.at()]
                };
                let fits = match (target, held(slots, consts, idx)) {
                    (Value::List(items), Value::Int(i)) => {
                        usize::try_from(*i).is_ok_and(|i| i < items.len())
                    }
                    (Value::Map(_), Value::Str(k)) => !k.starts_with(crate::map_keys::MARK),
                    (Value::Map(_), Value::Int(_)) => true,
                    // `m[(a, b)] = v`: a tuple of whole numbers, its key written once.
                    (Value::Map(_), Value::List(t)) => {
                        matches!(t.items(), Items::Int(_)) && !t.shape().is_bytes()
                    }
                    _ => false,
                };
                if !fits {
                    return FAST_SLOW;
                }
                let rhs = match self.take(slots, consts, val) {
                    Ok(rhs) => rhs,
                    Err(_) => return FAST_SLOW,
                };
                let mut target = if place.kind() == GLOBAL {
                    match self.script.get_mut(place.at()) {
                        Some(Some(target)) => std::mem::replace(target, Value::Unit),
                        _ => Value::Unit,
                    }
                } else {
                    std::mem::replace(&mut slots[place.at()], Value::Unit)
                };
                match (&mut target, held(slots, consts, idx)) {
                    (Value::List(items), Value::Int(i)) => {
                        items.items_mut().set(*i as usize, rhs);
                    }
                    (Value::Map(map), Value::Str(key))
                        if !key.starts_with(crate::map_keys::MARK) =>
                    {
                        crate::value::to_change(map).put(key, rhs);
                    }
                    (Value::Map(map), Value::Int(n)) => {
                        crate::value::to_change(map).put_int(*n, rhs);
                    }
                    (Value::Map(map), Value::List(t)) => {
                        if let Items::Int(ns) = t.items() {
                            let map = crate::value::to_change(map);
                            let at = crate::map_keys::with_int_tuple_key(
                                ns.iter().copied(),
                                |k| map.place_formless(k),
                            );
                            if let Some(slot) = map.value_at_mut(at) {
                                *slot = rhs;
                            }
                        }
                    }
                    _ => {}
                }
                if place.kind() == GLOBAL {
                    if let Some(Some(slot)) = self.script.get_mut(place.at()) {
                        *slot = target;
                    }
                } else {
                    slots[place.at()] = target;
                }
                release(slots, idx);
            }
            Op::Push {
                root: place, val, ..
            } if place.kind() != CONST && K == FK_PUSH => {
                // A list that has room takes the value; anything else is `vm_push`'s.
                if val.kind() == GLOBAL && !matches!(self.script.get(val.at()), Some(Some(_))) {
                    return FAST_SLOW;
                }
                let room = match if place.kind() == GLOBAL {
                    self.script.get(place.at()).and_then(Option::as_ref)
                } else {
                    slots.get(place.at())
                } {
                    Some(Value::List(items)) => items.len() < stdlib::MAX_BUILT_LEN,
                    _ => false,
                };
                if !room {
                    return FAST_SLOW;
                }
                let plain = peek(&self.script, slots, consts, val).and_then(plain_of);
                let item = match plain {
                    Some(_) => None,
                    None => match self.take(slots, consts, val) {
                        Ok(item) => Some(item),
                        Err(_) => return FAST_SLOW,
                    },
                };
                let target = if place.kind() == GLOBAL {
                    self.script.get_mut(place.at()).and_then(Option::as_mut)
                } else {
                    slots.get_mut(place.at())
                };
                if let Some(Value::List(items)) = target {
                    match (plain, item) {
                        (Some(plain), _) => items.items_mut().push_plain(plain),
                        (None, Some(item)) => items.items_mut().push(item),
                        (None, None) => {}
                    }
                }
                if plain.is_some() {
                    release_plain(slots, val);
                }
            }
            Op::CallB { x, base, dst } if K == FK_CALLB => {
                let (_, _, quick) = &root.bcalls[x as usize];
                let Some(val) = quick_call(*quick, slots, base as usize) else {
                    return FAST_SLOW;
                };
                put(&mut slots[dst as usize], val);
            }
            Op::StrNew { dst, lit, cap } if K == FK_STRNEW => {
                put(
                    &mut slots[dst as usize],
                    Value::Str(crate::Text::with_capacity(cap as usize)),
                );
                if let Value::Str(out) = &mut slots[dst as usize] {
                    out.push_str(&root.lits[lit as usize]);
                }
            }
            Op::StrAdd { t, src, lit, py } if K == FK_STRADD => {
                if !str_add_in_place(&self.script, slots, consts, t as usize, src) {
                    // Any other value as `vm.rs` shows it (a Bool, a number with a point).
                    let shown = match peek(&self.script, slots, consts, src) {
                        Some(val) if py => match python_shown(val) {
                            Ok(shown) => shown,
                            Err(_) => return FAST_SLOW,
                        },
                        Some(val) => match val.to_observable_string("string interpolation") {
                            Ok(shown) => shown,
                            Err(_) => return FAST_SLOW,
                        },
                        None => return FAST_SLOW,
                    };
                    match &mut slots[t as usize] {
                        Value::Str(out) => out.push_str(&shown),
                        _ => return FAST_SLOW,
                    }
                }
                release(slots, src);
                if let Value::Str(out) = &mut slots[t as usize] {
                    out.push_str(&root.lits[lit as usize]);
                }
            }
            Op::SdPush { x, .. } if K == FK_BUMP => {
                let g = &root.groups[x as usize];
                if depth + 1 >= MAX_CALL_DEPTH {
                    return FAST_SLOW;
                }
                if self.sd_push(slots, g) {
                    return FAST_DONE;
                }
                return FAST_NEXT;
            }
            Op::MapBump { x, .. } if K == FK_BUMP => {
                // As `vm.rs` does it, step by step.
                let bump = &root.bumps[x as usize];
                if depth + 1 >= MAX_CALL_DEPTH {
                    return FAST_SLOW;
                }
                let at = bump.root.at();
                let global = bump.root.kind() == GLOBAL;
                let place = if global {
                    self.script.get_mut(at).and_then(|slot| slot.as_mut())
                } else {
                    slots.get_mut(at)
                };
                let Some(place @ Value::Map(_)) = place else {
                    return FAST_NEXT;
                };
                let mut target = std::mem::replace(place, Value::Unit);
                let done = match &mut target {
                    Value::Map(map) => bump_any(bump, map, &self.script, slots, consts),
                    _ => false,
                };
                if global {
                    if let Some(Some(place)) = self.script.get_mut(at) {
                        *place = target;
                    }
                } else {
                    slots[at] = target;
                }
                return if done { FAST_DONE } else { FAST_NEXT };
            }
            Op::Meth { dst, a, x } if K == FK_METH => {
                let m = &root.meths[x as usize];
                match meth_call(&self.script, slots, consts, m, a) {
                    Some(Ok(val)) => put(&mut slots[dst as usize], val),
                    // `vm.rs` reports the error, which it takes from here rather than work
                    // the method out a second time.
                    Some(Err(err)) => {
                        self.meth_err = Some((root as *const VmCode as usize, pc, err));
                        return FAST_SLOW;
                    }
                    None => return FAST_SLOW,
                }
            }
            Op::JmpCmp { op, a, b, .. } | Op::JmpCmpNot { op, a, b, .. } if K == FK_CMP => {
                // Numbers, or two texts compared where they are, as `vm.rs` does it; done
                // means the jump is taken.
                let sense = matches!(root.ops[pc], Op::JmpCmp { .. });
                let (Some(l), Some(r)) = (
                    peek(&self.script, slots, consts, a),
                    peek(&self.script, slots, consts, b),
                ) else {
                    return FAST_SLOW;
                };
                let holds = if let Some(holds) = number_cmp(op, l, r) {
                    release_plain(slots, a);
                    release_plain(slots, b);
                    holds
                } else if let (Value::Str(x), Value::Str(y)) = (l, r) {
                    let order = x.as_str().cmp(y.as_str());
                    let holds = match op {
                        BinOp::Eq => order.is_eq(),
                        BinOp::Ne => order.is_ne(),
                        BinOp::Lt => order.is_lt(),
                        BinOp::Le => order.is_le(),
                        BinOp::Gt => order.is_gt(),
                        BinOp::Ge => order.is_ge(),
                        _ => return FAST_SLOW,
                    };
                    release(slots, a);
                    release(slots, b);
                    holds
                } else {
                    return FAST_SLOW;
                };
                return if holds == sense { FAST_DONE } else { FAST_NEXT };
            }
            Op::SetG { id, src } | Op::LetG { id, src } if K == FK_SETG => {
                // A script name that holds a value (or, for `LetG`, has a place) takes the
                // value; anything else is `vm.rs`'s.
                let set = matches!(root.ops[pc], Op::SetG { .. });
                if src.kind() == GLOBAL && !matches!(self.script.get(src.at()), Some(Some(_))) {
                    return FAST_SLOW;
                }
                match self.script.get(id as usize) {
                    Some(Some(_)) => {}
                    Some(None) if !set => {}
                    _ => return FAST_SLOW,
                }
                let val = match self.take(slots, consts, src) {
                    Ok(val) => val,
                    Err(_) => return FAST_SLOW,
                };
                self.script[id as usize] = Some(val);
            }
            Op::CompNext { base, var, .. } | Op::CompMore { base, var, .. } if K == FK_COMP => {
                // Done means the jump is taken: to the body at the end of a pass, to the
                // exit at the start.
                let more = matches!(root.ops[pc], Op::CompMore { .. });
                let has = comp_step(slots, base as usize, var as usize);
                return if has == more { FAST_DONE } else { FAST_NEXT };
            }
            Op::JmpIf { a, .. } | Op::JmpIfNot { a, .. } if K == FK_TRUTH => {
                // What a value says as a test, as `vm.rs` works it out; done means the jump
                // is taken.
                let sense = matches!(root.ops[pc], Op::JmpIf { .. });
                let Some(val) = peek(&self.script, slots, consts, a) else {
                    return FAST_SLOW;
                };
                let Ok(holds) = truth(val.clone()) else {
                    return FAST_SLOW;
                };
                release(slots, a);
                return if holds == sense { FAST_DONE } else { FAST_NEXT };
            }
            Op::CompPush { base, t } if K == FK_CPUSH => {
                comp_push(slots, base as usize, t as usize);
            }
            Op::CompKey { base, t, x } if K == FK_CPUSH => {
                comp_key(slots, base as usize, t as usize, x as usize);
            }
            Op::CompSplit { t, a, b } if K == FK_CPUSH => {
                if comp_split(slots, t as usize, a as usize, b as usize).is_err() {
                    return FAST_SLOW;
                }
            }
            Op::CompPut { base, t } if K == FK_CPUSH => {
                if comp_put(slots, base as usize, t as usize).is_err() {
                    return FAST_SLOW;
                }
            }
            Op::ListNew {
                dst,
                base,
                n,
                tuple,
            } if K == FK_NEW => {
                let val = list_new(slots, base as usize, n as usize, tuple);
                put(&mut slots[dst as usize], val);
            }
            Op::MapNew { dst, base, x } if K == FK_NEW => {
                let val = map_new(slots, base as usize, &root.keys[x as usize]);
                put(&mut slots[dst as usize], val);
            }
            Op::MutM { dst, root: at, x } if K == FK_MUT => {
                // A name that holds nothing (or is the host's) is `vm.rs`'s, before anything
                // is touched. Once the method has run, its error is kept for `vm.rs`.
                if at.kind() == GLOBAL && !matches!(self.script.get(at.at()), Some(Some(_))) {
                    return FAST_SLOW;
                }
                let (name, temps) = &root.muts[x as usize];
                // The two most common, as `mutate_list` does them: the last item of a list
                // that has one, and a text key a map has.
                let key = match (&**name, &temps[..]) {
                    ("remove", [t]) => match &slots[*t as usize] {
                        Value::Str(key) if !key.starts_with('\u{0}') => Some(key.clone()),
                        _ => None,
                    },
                    _ => None,
                };
                let place = if at.kind() == GLOBAL {
                    match self.script.get_mut(at.at()) {
                        Some(Some(place)) => place,
                        _ => return FAST_SLOW,
                    }
                } else {
                    &mut slots[at.at()]
                };
                let done = match (&**name, temps.len(), place) {
                    ("pop", 0, Value::List(items)) if !items.is_empty() => items.items_mut().pop(),
                    ("remove", 1, Value::Map(map)) => match &key {
                        Some(key) if map.contains_key(key) => crate::value::to_change(map)
                            .remove(key)
                            .map(|_| Value::Unit),
                        _ => None,
                    },
                    _ => None,
                };
                if let Some(val) = done {
                    for t in temps.iter() {
                        release(slots, Src::temp(*t));
                    }
                    put(&mut slots[dst as usize], val);
                    return FAST_DONE;
                }
                let args: Vec<Value> = temps
                    .iter()
                    .map(|t| std::mem::replace(&mut slots[*t as usize], Value::Unit))
                    .collect();
                let place = if at.kind() == GLOBAL {
                    match self.script.get_mut(at.at()) {
                        Some(Some(place)) => place,
                        _ => return FAST_SLOW,
                    }
                } else {
                    &mut slots[at.at()]
                };
                match stdlib::mutate_list(place, name, args) {
                    Ok(val) => put(&mut slots[dst as usize], val),
                    Err(err) => {
                        self.meth_err = Some((root as *const VmCode as usize, pc, err));
                        return FAST_SLOW;
                    }
                }
            }
            Op::Bin { op, dst, a, b } if K == FK_BIN => {
                // Two texts joined or compared, two lists of one kind joined: what
                // `vm_bin` does with them, which cannot fail; anything else is `vm.rs`'s
                // (docs/DESIGN_V202.md).
                let fits = match (
                    peek(&self.script, slots, consts, a),
                    peek(&self.script, slots, consts, b),
                ) {
                    (Some(Value::Str(_)), Some(Value::Str(_))) => matches!(
                        op,
                        BinOp::Add
                            | BinOp::Eq
                            | BinOp::Ne
                            | BinOp::Lt
                            | BinOp::Le
                            | BinOp::Gt
                            | BinOp::Ge
                    ),
                    _ => op == BinOp::Add && lists_join(&self.script, slots, consts, a, b),
                };
                if !fits {
                    return FAST_SLOW;
                }
                match self.vm_bin(op, a, b, slots, consts) {
                    Ok(val) => put(&mut slots[dst as usize], val),
                    Err(_) => return FAST_SLOW,
                }
            }
            Op::Field { dst, a, name } if K == FK_FIELD => {
                // A field of an object in a place or a temporary (`self.p`, `self.p.x`), as
                // `vm.rs` reads it; anything else is `vm.rs`'s (docs/DESIGN_V189.md).
                let field = &root.fields[name as usize];
                let at = a.at();
                let val = match (a.kind(), slots.get(at)) {
                    (LOCAL | TEMP, Some(Value::Model(record))) => match record.get(field) {
                        Some(val) => copy_of(val),
                        None => return FAST_SLOW,
                    },
                    _ => return FAST_SLOW,
                };
                if a.kind() == TEMP {
                    slots[at] = Value::Unit;
                }
                put(&mut slots[dst as usize], val);
            }
            Op::FieldSet {
                root: place,
                val,
                name,
                op: None,
            } if K == FK_FIELD && place.kind() == LOCAL => {
                // An object, or any value, given to a field of an object in a place
                // (`self.p = Vec(...)`), as `vm.rs` stores it (docs/DESIGN_V189.md).
                let field = &root.fields[name as usize];
                let at = match &slots[place.at()] {
                    Value::Model(record) => match record.shape().find(field) {
                        Some(at) => at,
                        None => return FAST_SLOW,
                    },
                    _ => return FAST_SLOW,
                };
                if val.kind() == GLOBAL && !matches!(self.script.get(val.at()), Some(Some(_))) {
                    return FAST_SLOW;
                }
                let Ok(rhs) = self.take(slots, consts, val) else {
                    return FAST_SLOW;
                };
                let Value::Model(record) = &mut slots[place.at()] else {
                    unreachable!("checked above");
                };
                record.values_mut()[at] = rhs;
            }
            Op::Rec { dst, base, x } if K == FK_FIELD => {
                // An object made of its fields' values (`Vec(x, y)`'s record).
                let val = rec_make(slots, base as usize, &root.recs[x as usize]);
                put(&mut slots[dst as usize], val);
            }
            Op::IndexSetField { p, name, op: None } if K == FK_ISET => {
                // `self.seen[k] = v` as `vm.rs` does it, for a position a list in the field
                // has or a text or whole-number key of a map there (docs/DESIGN_V206.md).
                let [at, idx, val] = root.pairs[p as usize];
                if idx.kind() == GLOBAL
                    || (val.kind() == GLOBAL
                        && !matches!(self.script.get(val.at()), Some(Some(_))))
                {
                    return FAST_SLOW;
                }
                let field = &root.fields[name as usize];
                let target = if at.kind() == GLOBAL {
                    self.script.get(at.at()).and_then(Option::as_ref)
                } else {
                    slots.get(at.at())
                };
                let Some(Value::Model(record)) = target else {
                    return FAST_SLOW;
                };
                let Some(f) = record.shape().find(field) else {
                    return FAST_SLOW;
                };
                let fits = match (record.get(field), held(slots, consts, idx)) {
                    (Some(Value::List(items)), Value::Int(i)) => {
                        usize::try_from(*i).is_ok_and(|i| i < items.len())
                    }
                    (Some(Value::Map(_)), Value::Str(k)) => !k.starts_with(crate::map_keys::MARK),
                    (Some(Value::Map(_)), Value::Int(_)) => true,
                    _ => false,
                };
                if !fits {
                    return FAST_SLOW;
                }
                let Ok(rhs) = self.take(slots, consts, val) else {
                    return FAST_SLOW;
                };
                let key = held(slots, consts, idx).clone();
                release(slots, idx);
                let target = if at.kind() == GLOBAL {
                    self.script.get_mut(at.at()).and_then(Option::as_mut)
                } else {
                    slots.get_mut(at.at())
                };
                if let Some(Value::Model(record)) = target {
                    match (&mut record.values_mut()[f], key) {
                        (Value::List(items), Value::Int(i)) => {
                            items.items_mut().set(i as usize, rhs);
                        }
                        (Value::Map(map), Value::Str(key)) => {
                            crate::value::to_change(map).put(&key, rhs);
                        }
                        (Value::Map(map), Value::Int(n)) => {
                            crate::value::to_change(map).put_int(n, rhs);
                        }
                        _ => {}
                    }
                }
            }
            Op::PushField { p, name, .. } if K == FK_PUSHAT => {
                // A list in a field of an object gets the item where it is
                // (docs/DESIGN_V206.md). Anything else is `vm.rs`'s, before anything is
                // touched.
                let [at, val, _] = root.pairs[p as usize];
                if val.kind() == GLOBAL && !matches!(self.script.get(val.at()), Some(Some(_))) {
                    return FAST_SLOW;
                }
                let field = &root.fields[name as usize];
                let target = if at.kind() == GLOBAL {
                    self.script.get(at.at()).and_then(Option::as_ref)
                } else {
                    slots.get(at.at())
                };
                let Some(Value::Model(record)) = target else {
                    return FAST_SLOW;
                };
                let Some(f) = record.shape().find(field) else {
                    return FAST_SLOW;
                };
                if !matches!(record.get(field), Some(Value::List(items)) if items.len() < stdlib::MAX_BUILT_LEN)
                {
                    return FAST_SLOW;
                }
                let Ok(item) = self.take(slots, consts, val) else {
                    return FAST_SLOW;
                };
                let target = if at.kind() == GLOBAL {
                    self.script.get_mut(at.at()).and_then(Option::as_mut)
                } else {
                    slots.get_mut(at.at())
                };
                if let Some(Value::Model(record)) = target {
                    if let Value::List(items) = &mut record.values_mut()[f] {
                        items.items_mut().push(item);
                    }
                }
            }
            Op::PushAt { p, .. } if K == FK_PUSHAT => {
                // As `vm.rs` does it: a list kept in a map under a text key gets the item
                // where it is. Anything else is `vm.rs`'s, before anything is touched.
                let [at, key, val] = root.pairs[p as usize];
                if key.kind() == GLOBAL
                    || (val.kind() == GLOBAL && !matches!(self.script.get(val.at()), Some(Some(_))))
                {
                    return FAST_SLOW;
                }
                let found = {
                    let target = if at.kind() == GLOBAL {
                        self.script.get(at.at()).and_then(Option::as_ref)
                    } else {
                        slots.get(at.at())
                    };
                    let Some(Value::Map(map)) = target else {
                        return FAST_SLOW;
                    };
                    // A whole-number key is searched for by its number.
                    let e = match held(slots, consts, key) {
                        Value::Str(k) if !k.starts_with(crate::map_keys::MARK) => {
                            map.position(k.as_str())
                        }
                        Value::Int(n) => map.find_int(*n),
                        _ => return FAST_SLOW,
                    };
                    match e {
                        Some(e) => match map.value_at(e) {
                            Some(Value::List(items)) if items.len() < stdlib::MAX_BUILT_LEN => e,
                            _ => return FAST_SLOW,
                        },
                        None => return FAST_SLOW,
                    }
                };
                let item = match self.take(slots, consts, val) {
                    Ok(item) => item,
                    Err(_) => return FAST_SLOW,
                };
                release(slots, key);
                let target = if at.kind() == GLOBAL {
                    self.script.get_mut(at.at()).and_then(Option::as_mut)
                } else {
                    slots.get_mut(at.at())
                };
                // A copy of a shared map keeps the entries in their places.
                if let Some(Value::Map(map)) = target {
                    if let Some(Value::List(items)) =
                        crate::value::to_change(map).value_at_mut(found)
                    {
                        items.items_mut().push(item);
                    }
                }
            }
            Op::ForInNext { base, var, .. } | Op::ForInMore { base, var, .. } if K == FK_FORIN => {
                // As `vm.rs` does it; done means the jump is taken.
                let more = matches!(root.ops[pc], Op::ForInMore { .. });
                let b = base as usize;
                let at = match slots[b + 1] {
                    Value::Int(at) if at >= 0 => at as usize,
                    _ => return FAST_SLOW,
                };
                let found = match &slots[b] {
                    Value::List(items) => items.items().item(at),
                    Value::Str(_) => {
                        let stepped = text_next(slots, b, var as usize, at);
                        return match (stepped, more) {
                            (true, true) | (false, false) => FAST_DONE,
                            _ => FAST_NEXT,
                        };
                    }
                    _ => return FAST_SLOW,
                };
                let Some(found) = found else {
                    return if more { FAST_NEXT } else { FAST_DONE };
                };
                if at >= MAX_LOOP_ITERATIONS {
                    return FAST_SLOW;
                }
                match found {
                    ItemRef::Plain(item) => put_plain(&mut slots[var as usize], item),
                    ItemRef::Value(_) => {
                        let item = loop_item(&mut slots[b], at);
                        put(&mut slots[var as usize], item);
                    }
                }
                set_int(&mut slots[b + 1], at as i64 + 1);
                return if more { FAST_DONE } else { FAST_NEXT };
            }
            _ => return FAST_SLOW,
        }
        FAST_DONE
    }

    /// [`Op::SdPush`]: `true` when done in place (the call's result, `()`, is put where it
    /// goes); otherwise the map is copied into the first slot of the call's frame, for the
    /// call that follows.
    #[inline(never)]
    fn sd_push(&mut self, slots: &mut [Value], g: &Group) -> bool {
        let (b, at) = (g.base as usize, g.root.at());
        if g.test != TEST_NONE {
            let answer = match &slots[b] {
                Value::Str(s) if s.is_ascii_text() => text_test(g.test, s.as_bytes()),
                _ => return false,
            };
            put(&mut slots[b], Value::Unit);
            put(&mut slots[g.dst as usize], Value::Bool(answer));
            return true;
        }
        let global = g.root.kind() == GLOBAL;
        let place = if global {
            self.script.get_mut(at).and_then(|slot| slot.as_mut())
        } else {
            slots.get_mut(at)
        };
        if let Some(place @ Value::Map(_)) = place {
            // The map leaves its place while the frame is read.
            let mut target = std::mem::replace(place, Value::Unit);
            let done = match &mut target {
                Value::Map(map) => group_push(map, slots, b),
                _ => false,
            };
            if global {
                if let Some(Some(place)) = self.script.get_mut(at) {
                    *place = target;
                }
            } else {
                slots[at] = target;
            }
            if done {
                put(&mut slots[g.dst as usize], Value::Unit);
                return true;
            }
        }
        let map = if global {
            self.script
                .get(at)
                .and_then(|slot| slot.as_ref())
                .map(copy_of)
        } else {
            slots.get(at).map(copy_of)
        };
        put(&mut slots[b], map.unwrap_or(Value::Unit));
        false
    }

    /// [`Op::MutM`]: the arguments are taken from their temporaries, then the name is
    /// changed by the method; an error a fast case kept for this instruction is reported.
    #[inline(never)]
    fn vm_mutm(
        &mut self,
        vc: &VmCode,
        pc: usize,
        slots: &mut [Value],
        root: Src,
        x: u32,
    ) -> Result<Value, LangError> {
        if let Some((list, at, _)) = &self.meth_err {
            if *list == vc as *const VmCode as usize && *at == pc {
                if let Some((_, _, err)) = self.meth_err.take() {
                    return Err(err);
                }
            }
        }
        let (name, temps) = &vc.muts[x as usize];
        let args: Vec<Value> = temps
            .iter()
            .map(|t| std::mem::replace(&mut slots[*t as usize], Value::Unit))
            .collect();
        let place = match root.kind() {
            GLOBAL => self.global_mut(root.at() as u32)?,
            _ => &mut slots[root.at()],
        };
        stdlib::mutate_list(place, name, args)
    }

    /// [`Op::Meth`]; an error a fast case kept for this instruction is reported.
    #[inline(never)]
    fn vm_meth(
        &mut self,
        vc: &VmCode,
        pc: usize,
        slots: &mut [Value],
        consts: &[Value],
        a: Src,
        x: u32,
    ) -> Result<Value, LangError> {
        if let Some((list, at, _)) = &self.meth_err {
            if *list == vc as *const VmCode as usize && *at == pc {
                if let Some((_, _, err)) = self.meth_err.take() {
                    return Err(err);
                }
            }
        }
        let m = &vc.meths[x as usize];
        if let Some(val) = meth_call(&self.script, slots, consts, m, a) {
            return val;
        }
        // A script name outside the script's places (one the host set), or one that holds
        // nothing: the first such is an error.
        let mut vals = Vec::with_capacity(m.args.len() + 1);
        for src in std::iter::once(a).chain(m.args.iter().copied()) {
            let found = match src.kind() {
                GLOBAL => self.var_ref(VarRef::Global(src.at() as u32), slots),
                _ => peek(&self.script, slots, consts, src),
            };
            match found {
                Some(val) => vals.push(val.clone()),
                None => return Err(self.unknown(VarRef::Global(src.at() as u32))),
            }
        }
        eval_method_call(&vals[0], &m.name, &vals[1..])
    }

    /// [`Op::InTuple`]: whether the tuple of the `n` items at `base` is in what `a` holds.
    #[inline(never)]
    fn vm_in_tuple(
        &mut self,
        slots: &mut [Value],
        consts: &[Value],
        a: Src,
        base: u32,
        n: u8,
    ) -> Result<Value, LangError> {
        let (lo, hi) = (base as usize, base as usize + n as usize);
        let target = match a.kind() {
            GLOBAL => self.var_ref(VarRef::Global(a.at() as u32), slots),
            _ => peek(&self.script, slots, consts, a),
        };
        let Some(target) = target else {
            return Err(self.unknown(VarRef::Global(a.at() as u32)));
        };
        if let Value::Map(map) = target {
            let ints = slots[lo..hi].iter().all(|v| matches!(v, Value::Int(_)));
            if ints {
                let found = crate::map_keys::with_int_tuple_key(
                    slots[lo..hi].iter().map(|v| match v {
                        Value::Int(i) => *i,
                        _ => 0,
                    }),
                    |key| map.find_formless(key).is_some(),
                );
                for slot in &mut slots[lo..hi] {
                    std::mem::forget(std::mem::replace(slot, Value::Unit));
                }
                return Ok(Value::Bool(found));
            }
        }
        let target = target.clone();
        let tuple = list_new(slots, lo, n as usize, true);
        eval_method_call(&target, "contains", std::slice::from_ref(&tuple))
    }

    /// [`Self::vm_run`] from the instruction `start` on. With `STEP` the run ends as soon
    /// as the body `root` itself has run an instruction, is not in the middle of a call
    /// and would go on outside `start..stop`: `vm_step_at` then holds where.
    pub(crate) fn vm_run_from<const STEP: bool>(
        &mut self,
        root: &VmCode,
        act: &mut Act<'_>,
        root_nest: usize,
        start: usize,
        stop: usize,
    ) -> Result<Flow, LangError> {
        #[cfg(not(target_arch = "wasm32"))]
        {
            // One instruction for machine code runs where its body already runs.
            if !STEP && crate::stack::here_inline() < self.stack_floor {
                crate::error::note_fault(root.lines[0] as usize);
                return Err(crate::interpreter::stack_error());
            }
        }
        let code = act.code;
        let root_info = act.info;
        // The calls this run is in the middle of start here.
        let entry = self.vm_frames.len();
        // The running body: its function, list, frame and levels.
        let mut cur = ROOT;
        let mut vc = root;
        let mut info = root_info;
        let mut depth = act.depth;
        let mut nest = root_nest;
        let mut fb = 0usize;
        let mut slots: &mut [Value] = &mut act.slots[..];
        let mut ops = &*vc.ops;
        let mut consts = &*vc.consts;
        let mut pc = start;
        // With `STEP`: the instruction asked for has been started.
        let mut stepped = false;
        // The error in hand was noted for the running body where it was raised.
        let mut noted = false;
        // Goes back to the calling body: the called frame's places are emptied.
        macro_rules! pop {
            () => {{
                let fr = match self.vm_frames.pop() {
                    Some(fr) => fr,
                    // A frame is popped only where one was pushed.
                    None => return Err(nesting_error()),
                };
                // The item a lending call took goes back to its place, whatever happened.
                let back = if fr.lend == NO_LEND {
                    None
                } else {
                    Some(lent_back(code.fns.get(cur as usize), slots))
                };
                if let Some(fc) = code.fns.get(cur as usize) {
                    clear(slots, 0, fc.nslots as Slot);
                }
                cur = fr.caller;
                (vc, info) = match code.fns.get(cur as usize) {
                    Some(fc) => match &fc.vm {
                        Some(list) => (list, &fc.info),
                        None => (root, root_info),
                    },
                    None => (root, root_info),
                };
                fb = fr.fb as usize;
                nest = fr.nest as usize;
                depth -= 1;
                slots = &mut act.slots[fb..];
                ops = &*vc.ops;
                consts = &*vc.consts;
                let stored = match back {
                    Some(back) => {
                        self.vm_give_back(&vc.lends[fr.lend as usize], back, slots, consts)
                    }
                    None => Ok(()),
                };
                (fr, stored)
            }};
        }
        loop {
            let err: LangError = 'run: loop {
                macro_rules! tri {
                    ($e:expr) => {
                        match $e {
                            Ok(val) => val,
                            Err(err) => break 'run err,
                        }
                    };
                }
                // What `eval.rs` runs for this body builds its frames after the temporaries.
                macro_rules! sub {
                    () => {
                        Act {
                            slots: &mut *slots,
                            top: vc.frame,
                            code,
                            info,
                            depth,
                        }
                    };
                }
                // The body ends with a value: the run does, or the caller goes on.
                macro_rules! leave {
                    ($val:expr, $flow:expr) => {{
                        let val = $val;
                        if self.vm_frames.len() == entry {
                            return Ok($flow(val));
                        }
                        let (fr, stored) = pop!();
                        if let Err(err) = stored {
                            pc = fr.pc as usize;
                            break 'run err;
                        }
                        put(&mut slots[fr.dst as usize], val);
                        pc = fr.pc as usize + 1;
                        continue;
                    }};
                }
                // A number or a Bool goes back to a caller in this loop outside its `Value`.
                macro_rules! leave_plain {
                    ($src:expr, $hi:expr) => {{
                        if self.vm_frames.len() != entry {
                            if let Some(val) =
                                peek(&self.script, slots, consts, $src).and_then(plain_of)
                            {
                                release_plain(slots, $src);
                                clear(slots, vc.nslots, $hi);
                                let (fr, stored) = pop!();
                                if let Err(err) = stored {
                                    pc = fr.pc as usize;
                                    break 'run err;
                                }
                                put_plain(&mut slots[fr.dst as usize], val);
                                pc = fr.pc as usize + 1;
                                continue;
                            }
                        }
                    }};
                }
                // A statement ended the running body with `flow` (its temporaries are
                // emptied already): the run ends, or the caller goes on.
                macro_rules! flow_out {
                    ($flow:expr) => {{
                        let flow = $flow;
                        if self.vm_frames.len() == entry {
                            return Ok(flow);
                        }
                        let val = match flow {
                            Flow::Ret(val) | Flow::Val(val) => val,
                            _ => Value::Unit,
                        };
                        let (fr, stored) = pop!();
                        if let Err(err) = stored {
                            pc = fr.pc as usize;
                            break 'run err;
                        }
                        put(&mut slots[fr.dst as usize], val);
                        pc = fr.pc as usize + 1;
                        continue;
                    }};
                }
                // The running body goes on at `pc` as machine code, as far as that gets.
                macro_rules! native {
                    () => {{
                        #[cfg(all(feature = "jit", not(target_arch = "wasm32")))]
                        {
                            if !(STEP && self.vm_frames.len() == entry) {
                                match crate::vmjit::enter(
                                    self, code, vc, slots, info, pc, depth, nest,
                                ) {
                                    crate::vmjit::Enter::At(at) => pc = at,
                                    crate::vmjit::Enter::Left(flow) => flow_out!(flow),
                                    crate::vmjit::Enter::Err(err) => {
                                        noted = true;
                                        break 'run err;
                                    }
                                }
                            }
                        }
                    }};
                }
                if STEP {
                    if stepped && self.vm_frames.len() == entry && (pc < start || pc >= stop) {
                        self.vm_step_at = pc;
                        return Ok(Flow::Go);
                    }
                    stepped = true;
                }
                // `f(..)` with its arguments at `base..`: on in this loop when the function
                // has a list it may run here, else the way `eval.rs` calls.
                macro_rules! call_op {
                    ($rel:expr, $f:expr, $base:expr, $dst:expr, $jit:expr) => {{
                        let (rel, f, base, dst): (u16, u32, u32, u32) = ($rel, $f, $base, $dst);
                        let fc = &code.fns[f as usize];
                        let n1 = nest + rel as usize;
                        match &fc.vm {
                            Some(list)
                                if self.trace_events.is_none()
                                    && depth + 1 < MAX_CALL_DEPTH
                                    && n1 + list.dmax < MAX_EVAL_DEPTH
                                    && slots.len() - base as usize >= list.frame =>
                            {
                                self.vm_frames.push(VmFrame {
                                    caller: cur,
                                    pc: pc as u32,
                                    dst,
                                    fb: fb as u32,
                                    nest: nest as u32,
                                    lend: NO_LEND,
                                });
                                cur = f;
                                vc = list;
                                info = &fc.info;
                                depth += 1;
                                nest = n1;
                                fb += base as usize;
                                slots = &mut act.slots[fb..];
                                ops = &*vc.ops;
                                consts = &*vc.consts;
                                pc = 0;
                                if ($jit || !vc.small) && vc.jit.called(self.jit_calls) {
                                    native!();
                                }
                                continue;
                            }
                            _ => {
                                let val = tri!(self.vm_call(fc, &mut sub!(), base as usize, n1));
                                put(&mut slots[dst as usize], val);
                            }
                        }
                    }};
                }
                match ops[pc] {
                    Op::Load { dst, src } => {
                        if let Some(val) = peek(&self.script, slots, consts, src).and_then(plain_of)
                        {
                            release_plain(slots, src);
                            put_plain(&mut slots[dst as usize], val);
                            pc += 1;
                            continue;
                        }
                        let val = tri!(self.take(slots, consts, src));
                        put(&mut slots[dst as usize], val);
                    }
                    Op::Bin { op, dst, a, b } => {
                        // Two numbers, read where they are.
                        if let (Some(l), Some(r)) = (
                            peek(&self.script, slots, consts, a),
                            peek(&self.script, slots, consts, b),
                        ) {
                            if let Some(val) = number_plain(op, l, r) {
                                release_plain(slots, a);
                                release_plain(slots, b);
                                put_plain(&mut slots[dst as usize], val);
                                pc += 1;
                                continue;
                            }
                        }
                        let val = tri!(self.vm_bin(op, a, b, slots, consts));
                        put(&mut slots[dst as usize], val);
                    }
                    Op::BinK { op, dst, a, b, k } => {
                        if let Value::Int(l) = slots[a.at()] {
                            if let Some(val) = int_plain(op, l, k as i64) {
                                release_plain(slots, a);
                                put_plain(&mut slots[dst as usize], val);
                                pc += 1;
                                continue;
                            }
                        }
                        if let (Some(l), Some(r)) = (
                            peek(&self.script, slots, consts, a),
                            peek(&self.script, slots, consts, b),
                        ) {
                            if let Some(val) = number_plain(op, l, r) {
                                release_plain(slots, a);
                                release_plain(slots, b);
                                put_plain(&mut slots[dst as usize], val);
                                pc += 1;
                                continue;
                            }
                        }
                        let val = tri!(self.vm_bin(op, a, b, slots, consts));
                        put(&mut slots[dst as usize], val);
                    }
                    Op::ModK { dst, a, k } => {
                        if let Some(l) = int_of(&self.script, slots, consts, a) {
                            release_plain(slots, a);
                            // `k` is from 1 to 2^30, so the remainder made non-negative
                            // is `rem_euclid`'s, written out so that it stays in the loop.
                            let r = l % k as i64;
                            let r = if r < 0 { r + k as i64 } else { r };
                            put_plain(&mut slots[dst as usize], crate::value::Plain::I(r));
                            pc += 1;
                            continue;
                        }
                        // Anything else takes the three steps the text says.
                        let l = tri!(self.take(slots, consts, a));
                        let val = tri!(floored_rem_general(l, k as i64));
                        put(&mut slots[dst as usize], val);
                    }
                    Op::ModFix { dst, a, b } => {
                        if let (Some(r), Some(d)) = (
                            int_of(&self.script, slots, consts, a),
                            int_of(&self.script, slots, consts, b),
                        ) {
                            release_plain(slots, a);
                            release_plain(slots, b);
                            let v = if r != 0 && (r ^ d) < 0 { r + d } else { r };
                            put_plain(&mut slots[dst as usize], crate::value::Plain::I(v));
                            pc += 1;
                            continue;
                        }
                        let r = tri!(self.take(slots, consts, a));
                        let d = tri!(self.take(slots, consts, b));
                        let val = tri!(mod_fix_general(r, d));
                        put(&mut slots[dst as usize], val);
                    }
                    Op::DivK { dst, a, k } => {
                        if let Some(l) = int_of(&self.script, slots, consts, a) {
                            release_plain(slots, a);
                            let q = l.div_euclid(i64::from(k));
                            put_plain(&mut slots[dst as usize], crate::value::Plain::I(q));
                            pc += 1;
                            continue;
                        }
                        let l = tri!(self.take(slots, consts, a));
                        let val = tri!(floored_div_general(l, i64::from(k)));
                        put(&mut slots[dst as usize], val);
                    }
                    Op::JmpCmpK { op, k, a, b, to } => {
                        let holds = 'holds: {
                            if let Value::Int(l) = slots[a.at()] {
                                if let Some(holds) = int_cmp(op, l, k as i64) {
                                    release_plain(slots, a);
                                    break 'holds holds;
                                }
                            }
                            if let (Some(l), Some(r)) = (
                                peek(&self.script, slots, consts, a),
                                peek(&self.script, slots, consts, b),
                            ) {
                                if let Some(holds) = number_cmp(op, l, r) {
                                    release_plain(slots, a);
                                    release_plain(slots, b);
                                    break 'holds holds;
                                }
                            }
                            let val = tri!(self.vm_bin(op, a, b, slots, consts));
                            tri!(truth(val))
                        };
                        if holds {
                            pc = to as usize;
                            continue;
                        }
                    }
                    Op::JmpCmpNotK { op, k, a, b, to } => {
                        let holds = 'holds: {
                            if let Value::Int(l) = slots[a.at()] {
                                if let Some(holds) = int_cmp(op, l, k as i64) {
                                    release_plain(slots, a);
                                    break 'holds holds;
                                }
                            }
                            if let (Some(l), Some(r)) = (
                                peek(&self.script, slots, consts, a),
                                peek(&self.script, slots, consts, b),
                            ) {
                                if let Some(holds) = number_cmp(op, l, r) {
                                    release_plain(slots, a);
                                    release_plain(slots, b);
                                    break 'holds holds;
                                }
                            }
                            let val = tri!(self.vm_bin(op, a, b, slots, consts));
                            tri!(truth(val))
                        };
                        if !holds {
                            pc = to as usize;
                            continue;
                        }
                    }
                    Op::JmpCmpNot { op, a, b, to } => {
                        let holds = 'holds: {
                            if let (Some(l), Some(r)) = (
                                peek(&self.script, slots, consts, a),
                                peek(&self.script, slots, consts, b),
                            ) {
                                if let Some(holds) = number_cmp(op, l, r) {
                                    release_plain(slots, a);
                                    release_plain(slots, b);
                                    break 'holds holds;
                                }
                            }
                            let val = tri!(self.vm_bin(op, a, b, slots, consts));
                            tri!(truth(val))
                        };
                        if !holds {
                            pc = to as usize;
                            continue;
                        }
                    }
                    Op::JmpCmp { op, a, b, to } => {
                        let holds = 'holds: {
                            if let (Some(l), Some(r)) = (
                                peek(&self.script, slots, consts, a),
                                peek(&self.script, slots, consts, b),
                            ) {
                                if let Some(holds) = number_cmp(op, l, r) {
                                    release_plain(slots, a);
                                    release_plain(slots, b);
                                    break 'holds holds;
                                }
                            }
                            let val = tri!(self.vm_bin(op, a, b, slots, consts));
                            tri!(truth(val))
                        };
                        if holds {
                            pc = to as usize;
                            continue;
                        }
                    }
                    Op::LoopCmp { op, t, a, b, to } => {
                        let holds = 'holds: {
                            if let (Some(l), Some(r)) = (
                                peek(&self.script, slots, consts, a),
                                peek(&self.script, slots, consts, b),
                            ) {
                                if let Some(holds) = number_cmp(op, l, r) {
                                    release_plain(slots, a);
                                    release_plain(slots, b);
                                    break 'holds holds;
                                }
                            }
                            let val = tri!(self.vm_bin(op, a, b, slots, consts));
                            tri!(truth(val))
                        };
                        if holds {
                            let passes = int_at(slots, t as usize);
                            if passes as usize >= MAX_LOOP_ITERATIONS {
                                tri!(Err(loop_limit()));
                            }
                            set_int(&mut slots[t as usize], passes + 1);
                            pc = to as usize;
                            if passes as usize & self.jit_tick == self.jit_tick
                                && vc.jit.heated(self.jit_heat, self.jit_calls)
                            {
                                native!();
                            }
                            continue;
                        }
                    }
                    Op::Jmp { to } => {
                        pc = to as usize;
                        continue;
                    }
                    Op::JmpIf { a, to } => {
                        let holds = match peek(&self.script, slots, consts, a) {
                            Some(Value::Bool(holds)) => {
                                let holds = *holds;
                                release_plain(slots, a);
                                holds
                            }
                            _ => {
                                let val = tri!(self.take(slots, consts, a));
                                tri!(truth(val))
                            }
                        };
                        if holds {
                            pc = to as usize;
                            continue;
                        }
                    }
                    Op::JmpIfNot { a, to } => {
                        let holds = match peek(&self.script, slots, consts, a) {
                            Some(Value::Bool(holds)) => {
                                let holds = *holds;
                                release_plain(slots, a);
                                holds
                            }
                            _ => {
                                let val = tri!(self.take(slots, consts, a));
                                tri!(truth(val))
                            }
                        };
                        if !holds {
                            pc = to as usize;
                            continue;
                        }
                    }
                    Op::CallVal { x, base, dst } => {
                        let cv = &vc.vals[x as usize];
                        let named = match &slots[base as usize] {
                            Value::Str(name) => cv
                                .names
                                .iter()
                                .find(|(n, _)| **n == *name.as_str())
                                .map(|(_, f)| *f),
                            Value::List(_) => call_val_carry(cv, slots, base as usize),
                            _ => None,
                        };
                        let (rel, f, base) = match named {
                            Some(f) => {
                                put(&mut slots[base as usize], Value::Unit);
                                (cv.rel, f, base + 1)
                            }
                            None => (cv.rel, cv.f, base),
                        };
                        call_op!(rel, f, base, dst, true);
                    }
                    Op::OCall {
                        op,
                        rel,
                        f,
                        base,
                        dst,
                    } => {
                        let (a, b) = (Src::temp(base), Src::temp(base + 1));
                        if let (Some(l), Some(r)) = (
                            peek(&self.script, slots, consts, a),
                            peek(&self.script, slots, consts, b),
                        ) {
                            if let Some(val) = number_plain(op, l, r) {
                                release_plain(slots, a);
                                release_plain(slots, b);
                                put_plain(&mut slots[dst as usize], val);
                                pc += 1;
                                continue;
                            }
                        }
                        // An object of a class with its own method for the operator: the
                        // method, without the operator's function (docs/DESIGN_V188.md).
                        let f = match &slots[base as usize] {
                            Value::Model(r) => {
                                let at = std::ptr::from_ref(code) as usize;
                                ocall_method(&mut self.ocall_cache, at, &code.fns, f, op, r)
                                    .unwrap_or(f)
                            }
                            _ => f,
                        };
                        call_op!(rel, f, base, dst, true);
                    }
                    Op::Call { rel, f, base, dst } => {
                        call_op!(rel, f, base, dst, true);
                    }
                    Op::SdPush { x, to } => {
                        if self.sd_push(slots, &vc.groups[x as usize]) {
                            pc = to as usize;
                            continue;
                        }
                    }
                    Op::MapBump { x, to } => {
                        let bump = &vc.bumps[x as usize];
                        let at = bump.root.at();
                        let place = if depth + 1 >= MAX_CALL_DEPTH {
                            None
                        } else if bump.root.kind() == GLOBAL {
                            self.script.get_mut(at).and_then(|slot| slot.as_mut())
                        } else {
                            slots.get_mut(at)
                        };
                        if let Some(place @ Value::Map(_)) = place {
                            // The map leaves its place while the key is read from another.
                            let mut target = std::mem::replace(place, Value::Unit);
                            let done = match &mut target {
                                Value::Map(map) => {
                                    bump_any(bump, map, &self.script, slots, consts)
                                }
                                _ => false,
                            };
                            if bump.root.kind() == GLOBAL {
                                if let Some(Some(place)) = self.script.get_mut(at) {
                                    *place = target;
                                }
                            } else {
                                slots[at] = target;
                            }
                            if done {
                                pc = to as usize;
                                continue;
                            }
                        }
                    }
                    Op::StrNew { dst, lit, cap } => {
                        // Made where it stays, then written into: see `StrAdd`.
                        put(
                            &mut slots[dst as usize],
                            Value::Str(crate::Text::with_capacity(cap as usize)),
                        );
                        if let Value::Str(out) = &mut slots[dst as usize] {
                            out.push_str(&vc.lits[lit as usize]);
                        }
                    }
                    Op::StrAdd { t, src, lit, py } => {
                        // A whole number or a text joins the text where it lies: moving a
                        // text kept inside its value right after its bytes were written makes
                        // the processor wait for the writes.
                        if str_add_in_place(&self.script, slots, consts, t as usize, src) {
                            release(slots, src);
                            if let Value::Str(out) = &mut slots[t as usize] {
                                out.push_str(&vc.lits[lit as usize]);
                            }
                            pc += 1;
                            continue;
                        }
                        let mut out = match std::mem::replace(&mut slots[t as usize], Value::Unit) {
                            Value::Str(out) => out,
                            _ => crate::Text::new(),
                        };
                        match peek(&self.script, slots, consts, src) {
                            Some(Value::Int(n)) => out.push_int(*n),
                            Some(Value::Str(text)) => out.push_str(text),
                            Some(val) if py => out.push_str(&tri!(python_shown(val))),
                            Some(val) => out
                                .push_str(&tri!(val.to_observable_string("string interpolation"))),
                            None if py => {
                                let val = tri!(self.take(slots, consts, src));
                                out.push_str(&tri!(python_shown(&val)));
                            }
                            None => {
                                let val = tri!(self.take(slots, consts, src));
                                out.push_str(&tri!(
                                    val.to_observable_string("string interpolation")
                                ));
                            }
                        }
                        release(slots, src);
                        out.push_str(&vc.lits[lit as usize]);
                        slots[t as usize] = Value::Str(out);
                    }
                    Op::CallMove { x, base, dst } => {
                        let lend = &vc.lends[x as usize];
                        let fc = &code.fns[lend.f as usize];
                        let n1 = nest + lend.rel as usize;
                        let b = base as usize;
                        let last = b + lend.argc as usize - 1;
                        // The plain case, an item of a list by a position it has, goes on in
                        // this loop; `eval.rs` makes every other call.
                        let list = match &fc.vm {
                            Some(list)
                                if self.trace_events.is_none()
                                    && depth + 1 < MAX_CALL_DEPTH
                                    && n1 + list.dmax < MAX_EVAL_DEPTH
                                    && slots.len() - b >= list.frame
                                    && (info.fn_name.is_none()
                                        || fc.info.caps.missing_from(info.caps).is_pure()) =>
                            {
                                Some(list)
                            }
                            _ => None,
                        };
                        let item = match (list, int_of(&self.script, slots, consts, lend.idx)) {
                            (Some(_), _) if lend.whole => {
                                let target = match lend.root {
                                    VarRef::Local(slot) => Some(&mut slots[slot as usize]),
                                    VarRef::Global(id) => self.global_mut(id).ok(),
                                    VarRef::Ovr(_) => None,
                                };
                                match target {
                                    Some(
                                        held @ (Value::Model(_) | Value::List(_) | Value::Map(_)),
                                    ) => Some(std::mem::replace(held, Value::Unit)),
                                    _ => None,
                                }
                            }
                            (Some(_), Some(i)) if i >= 0 => {
                                let target = match lend.root {
                                    VarRef::Local(slot) => Some(&mut slots[slot as usize]),
                                    VarRef::Global(id) => self.global_mut(id).ok(),
                                    VarRef::Ovr(_) => None,
                                };
                                match target {
                                    Some(Value::List(items)) => {
                                        position(i, items.len()).map(|at| {
                                            std::mem::replace(
                                                &mut items.values_mut()[at],
                                                Value::Unit,
                                            )
                                        })
                                    }
                                    _ => None,
                                }
                            }
                            _ => None,
                        };
                        match (list, item) {
                            (Some(list), Some(item)) => {
                                put(&mut slots[b + lend.pos as usize], item);
                                self.vm_frames.push(VmFrame {
                                    caller: cur,
                                    pc: pc as u32,
                                    dst,
                                    fb: fb as u32,
                                    nest: nest as u32,
                                    lend: x,
                                });
                                cur = lend.f;
                                vc = list;
                                info = &fc.info;
                                depth += 1;
                                nest = n1;
                                fb += b;
                                slots = &mut act.slots[fb..];
                                ops = &*vc.ops;
                                consts = &*vc.consts;
                                pc = 0;
                                if vc.jit.called(self.jit_calls) {
                                    native!();
                                }
                                continue;
                            }
                            _ if lend.whole => {
                                let mut args: Vec<Value> = slots[b..=last]
                                    .iter_mut()
                                    .map(|slot| std::mem::replace(slot, Value::Unit))
                                    .collect();
                                let val = tri!(self.lend_moved_name(
                                    fc,
                                    lend.root,
                                    &lend.name,
                                    lend.pos as usize,
                                    &mut args,
                                    &mut sub!(),
                                    n1
                                ));
                                put(&mut slots[dst as usize], val);
                            }
                            _ => {
                                let index = tri!(self.take(slots, consts, lend.idx));
                                let mut args: Vec<Value> = slots[b..=last]
                                    .iter_mut()
                                    .map(|slot| std::mem::replace(slot, Value::Unit))
                                    .collect();
                                let val = tri!(self.lend_moved_index(
                                    fc,
                                    lend.root,
                                    &lend.name,
                                    index,
                                    &mut args,
                                    &mut sub!(),
                                    n1
                                ));
                                put(&mut slots[dst as usize], val);
                            }
                        }
                    }
                    Op::Ret { src, hi } => {
                        leave_plain!(src, hi);
                        let val = tri!(self.take(slots, consts, src));
                        clear(slots, vc.nslots, hi);
                        leave!(val, Flow::Ret);
                    }
                    Op::RetVal { src, hi } => {
                        leave_plain!(src, hi);
                        let val = tri!(self.take(slots, consts, src));
                        clear(slots, vc.nslots, hi);
                        leave!(val, Flow::Val);
                    }
                    Op::ForLoop { base, var, exit } => {
                        let b = base as usize;
                        let (curr, end) = (int_at(slots, b), int_at(slots, b + 1));
                        if curr >= end {
                            pc = exit as usize;
                            continue;
                        }
                        if MAX_LOOP_ITERATIONS == 0 {
                            tri!(Err(loop_limit()));
                        }
                        put(&mut slots[b + 2], Value::Int(1));
                        put(&mut slots[var as usize], Value::Int(curr));
                        if vc.jit.called(self.jit_calls) {
                            pc += 1;
                            native!();
                            continue;
                        }
                    }
                    Op::ForNext { base, var, body } => {
                        let b = base as usize;
                        let next = int_at(slots, b) + 1;
                        if next < int_at(slots, b + 1) {
                            let passes = int_at(slots, b + 2);
                            if passes as usize >= MAX_LOOP_ITERATIONS {
                                tri!(Err(loop_limit()));
                            }
                            set_int(&mut slots[b], next);
                            set_int(&mut slots[b + 2], passes + 1);
                            put(&mut slots[var as usize], Value::Int(next));
                            pc = body as usize;
                            if passes as usize & self.jit_tick == self.jit_tick
                                && vc.jit.heated(self.jit_heat, self.jit_calls)
                            {
                                native!();
                            }
                            continue;
                        }
                    }
                    Op::LoopPass { t } => {
                        let passes = int_at(slots, t as usize);
                        if passes as usize >= MAX_LOOP_ITERATIONS {
                            tri!(Err(loop_limit()));
                        }
                        set_int(&mut slots[t as usize], passes + 1);
                        // The first pass of a loop, and every so many after it.
                        if (passes == 0 && vc.jit.called(self.jit_calls))
                            || (passes as usize & self.jit_tick == self.jit_tick
                                && vc.jit.heated(self.jit_heat, self.jit_calls))
                        {
                            pc += 1;
                            native!();
                            continue;
                        }
                    }
                    Op::ForInPrep { base } => {
                        let b = base as usize;
                        slots[b] = match std::mem::replace(&mut slots[b], Value::Unit) {
                            Value::List(items) => Value::List(items),
                            // A text is walked where it lies (see `text_next`).
                            Value::Str(t) if t.len() < MAX_LOOP_ITERATIONS => Value::Str(t),
                            other => Value::List(List::new(tri!(stdlib::iteration_items(other)))),
                        };
                        put(&mut slots[b + 1], Value::Int(0));
                    }
                    Op::ForInNext { base, var, exit } => {
                        let b = base as usize;
                        let at = int_at(slots, b + 1) as usize;
                        let found = match &slots[b] {
                            Value::List(items) => items.items().item(at),
                            Value::Str(_) => {
                                if !text_next(slots, b, var as usize, at) {
                                    pc = exit as usize;
                                    continue;
                                }
                                pc += 1;
                                continue;
                            }
                            _ => None,
                        };
                        let Some(found) = found else {
                            pc = exit as usize;
                            continue;
                        };
                        if at >= MAX_LOOP_ITERATIONS {
                            break 'run loop_limit();
                        }
                        match found {
                            ItemRef::Plain(item) => put_plain(&mut slots[var as usize], item),
                            ItemRef::Value(_) => {
                                let item = loop_item(&mut slots[b], at);
                                put(&mut slots[var as usize], item);
                            }
                        }
                        set_int(&mut slots[b + 1], at as i64 + 1);
                    }
                    Op::ForInMore { base, var, body } => {
                        let b = base as usize;
                        let at = int_at(slots, b + 1) as usize;
                        let found = match &slots[b] {
                            Value::List(items) => items.items().item(at),
                            Value::Str(_) => {
                                if text_next(slots, b, var as usize, at) {
                                    pc = body as usize;
                                    if at & self.jit_tick == self.jit_tick
                                        && vc.jit.heated(self.jit_heat, self.jit_calls)
                                    {
                                        native!();
                                    }
                                    continue;
                                }
                                None
                            }
                            _ => None,
                        };
                        if let Some(found) = found {
                            if at >= MAX_LOOP_ITERATIONS {
                                break 'run loop_limit();
                            }
                            match found {
                                ItemRef::Plain(item) => put_plain(&mut slots[var as usize], item),
                                ItemRef::Value(_) => {
                                    let item = loop_item(&mut slots[b], at);
                                    put(&mut slots[var as usize], item);
                                }
                            }
                            set_int(&mut slots[b + 1], at as i64 + 1);
                            pc = body as usize;
                            if at & self.jit_tick == self.jit_tick
                                && vc.jit.heated(self.jit_heat, self.jit_calls)
                            {
                                native!();
                            }
                            continue;
                        }
                    }
                    op @ Op::CompPrep { base, .. } => {
                        tri!(comp_prep(slots, base as usize, op));
                    }
                    Op::CompPut { base, t } => tri!(comp_put(slots, base as usize, t as usize)),
                    Op::CompSplit { t, a, b } => {
                        tri!(comp_split(slots, t as usize, a as usize, b as usize));
                    }
                    Op::CompKey { base, t, x } => {
                        comp_key(slots, base as usize, t as usize, x as usize);
                    }
                    Op::Show { t } => tri!(show(slots, t as usize)),
                    Op::Rec { dst, base, x } => {
                        let val = rec_make(slots, base as usize, &vc.recs[x as usize]);
                        put(&mut slots[dst as usize], val);
                    }
                    Op::PrintLine { base, n, dst } => {
                        self.print_line(slots, base as usize, n as usize);
                        put(&mut slots[dst as usize], Value::Unit);
                    }
                    Op::CompByEnd { base, dst, x, by } => {
                        let val = tri!(comp_by_end(slots, base as usize, x as usize, by));
                        put(&mut slots[dst as usize], val);
                    }
                    Op::CompNext { base, var, exit } => {
                        if !comp_step(slots, base as usize, var as usize) {
                            pc = exit as usize;
                            continue;
                        }
                    }
                    // A comprehension asks for machine code as a loop does, every so many
                    // passes: the list is compiled on the compiling thread while the
                    // passes go on (docs/DESIGN_V116.md).
                    Op::CompMore { base, var, body } => {
                        if comp_step(slots, base as usize, var as usize) {
                            pc = body as usize;
                            if comp_pass(slots, base as usize) & self.jit_tick == self.jit_tick
                                && vc.jit.heated(self.jit_heat, self.jit_calls)
                            {
                                native!();
                            }
                            continue;
                        }
                    }
                    Op::CompPush { base, t } => comp_push(slots, base as usize, t as usize),
                    Op::CompEnd { base, dst } => {
                        let b = base as usize;
                        let out = std::mem::replace(&mut slots[b + 2], Value::Unit);
                        clear(slots, base, base + 4);
                        put(&mut slots[dst as usize], out);
                    }
                    Op::ListNew {
                        dst,
                        base,
                        n,
                        tuple,
                    } => {
                        let val = list_new(slots, base as usize, n as usize, tuple);
                        put(&mut slots[dst as usize], val);
                    }
                    Op::MapNew { dst, base, x } => {
                        let val = map_new(slots, base as usize, &vc.keys[x as usize]);
                        put(&mut slots[dst as usize], val);
                    }
                    Op::MutM { dst, root, x } => {
                        let val = tri!(self.vm_mutm(vc, pc, slots, root, x));
                        put(&mut slots[dst as usize], val);
                    }
                    Op::MutMField { dst, x, p } => {
                        let [root, field, _] = vc.pairs[p as usize];
                        let Value::Str(field) = &consts[field.at()] else {
                            unreachable!("a field's name is a text constant");
                        };
                        let (name, temps) = &vc.muts[x as usize];
                        let args: Vec<Value> = temps
                            .iter()
                            .map(|t| std::mem::replace(&mut slots[*t as usize], Value::Unit))
                            .collect();
                        let steps = [PlaceStep::Field(field.as_str())];
                        let val = tri!(self.mutate_place(
                            var_of(root),
                            &steps,
                            &mut sub!(),
                            false,
                            |slot| stdlib::mutate_list(slot, name, args)
                        ));
                        put(&mut slots[dst as usize], val);
                    }
                    Op::Index2 { dst, x, to } => {
                        let [a, i, k] = vc.pairs[x as usize];
                        let found = match (
                            peek(&self.script, slots, consts, a),
                            int_of(&self.script, slots, consts, i),
                            int_of(&self.script, slots, consts, k),
                        ) {
                            (Some(Value::List(rows)), Some(i), Some(k)) => match rows.items() {
                                Items::Any(rows) => {
                                    match position(i, rows.len()).map(|at| &rows[at]) {
                                        Some(Value::List(row)) => match usize::try_from(k) {
                                            Ok(at) => row.items().item(at),
                                            Err(_) => None,
                                        },
                                        _ => None,
                                    }
                                }
                                _ => None,
                            },
                            _ => None,
                        };
                        if let Some(found) = found {
                            match found {
                                ItemRef::Plain(val) => put_plain(&mut slots[dst as usize], val),
                                ItemRef::Value(found) => {
                                    let val = found.clone();
                                    put(&mut slots[dst as usize], val);
                                }
                            }
                            release_plain(slots, i);
                            release_plain(slots, k);
                            pc = to as usize;
                            continue;
                        }
                    }
                    Op::RowChk { a, i, to } => {
                        let row = match (
                            peek(&self.script, slots, consts, a),
                            int_of(&self.script, slots, consts, i),
                        ) {
                            (Some(Value::List(rows)), Some(i)) => match rows.items() {
                                Items::Any(rows) => matches!(
                                    position(i, rows.len()).map(|at| &rows[at]),
                                    Some(Value::List(_))
                                ),
                                _ => false,
                            },
                            _ => false,
                        };
                        if !row {
                            pc = to as usize;
                            continue;
                        }
                    }
                    Op::Index { dst, a, i } => {
                        // A number or a Bool of a list, by a position the list has.
                        let item = match (
                            peek(&self.script, slots, consts, a),
                            int_of(&self.script, slots, consts, i),
                        ) {
                            (Some(Value::List(items)), Some(n)) => match usize::try_from(n) {
                                Ok(at) => items.items().plain(at),
                                Err(_) => None,
                            },
                            _ => None,
                        };
                        if let Some(item) = item {
                            release(slots, a);
                            release_plain(slots, i);
                            put_plain(&mut slots[dst as usize], item);
                            pc += 1;
                            continue;
                        }
                        let val = tri!(self.vm_index(a, i, slots, consts));
                        put(&mut slots[dst as usize], val);
                    }
                    Op::FieldAt { dst, x, name } => {
                        let [a, i, _] = vc.pairs[x as usize];
                        let field = &vc.fields[name as usize];
                        let at = int_of(&self.script, slots, consts, i)
                            .and_then(|n| usize::try_from(n).ok());
                        let found = match (peek(&self.script, slots, consts, a), at) {
                            (Some(Value::List(list)), Some(k)) => match list.items() {
                                Items::Any(items) => match items.get(k) {
                                    Some(Value::Model(record)) => record.get(field),
                                    _ => None,
                                },
                                _ => None,
                            },
                            _ => None,
                        };
                        if let Some(val) = found {
                            let val = match plain_of(val) {
                                Some(plain) => Err(plain),
                                None => Ok(val.clone()),
                            };
                            release(slots, a);
                            release_plain(slots, i);
                            match val {
                                Err(plain) => put_plain(&mut slots[dst as usize], plain),
                                Ok(val) => put(&mut slots[dst as usize], val),
                            }
                            pc += 1;
                            continue;
                        }
                        let item = tri!(self.vm_index(a, i, slots, consts));
                        let val = tri!(field_of(&item, field));
                        put(&mut slots[dst as usize], val);
                    }
                    Op::Field { dst, a, name } => {
                        let field = &vc.fields[name as usize];
                        if a.kind() == LOCAL {
                            if let Value::Model(record) = &slots[a.at()] {
                                if let Some(val) = record.get(field) {
                                    match plain_of(val) {
                                        Some(val) => put_plain(&mut slots[dst as usize], val),
                                        None => {
                                            let val = val.clone();
                                            put(&mut slots[dst as usize], val);
                                        }
                                    }
                                    pc += 1;
                                    continue;
                                }
                            }
                        }
                        let val = tri!(self.vm_field(a, field, slots, consts));
                        put(&mut slots[dst as usize], val);
                    }
                    Op::AddTo { dst, src } => {
                        // A number added to a number, where it stands.
                        if let Some(r) = peek(&self.script, slots, consts, src).and_then(plain_of) {
                            if number_to(&mut slots[dst as usize], BinOp::Add, r) {
                                release_plain(slots, src);
                                pc += 1;
                                continue;
                            }
                        }
                        let rhs = tri!(self.take(slots, consts, src));
                        tri!(add_to(&mut slots[dst as usize], rhs));
                    }
                    Op::AddToK { dst, src, k } => {
                        if let Value::Int(n) = &mut slots[dst as usize] {
                            if let Some(sum) = n.checked_add(k as i64) {
                                *n = sum;
                                pc += 1;
                                continue;
                            }
                        }
                        if let Some(r) = peek(&self.script, slots, consts, src).and_then(plain_of) {
                            if number_to(&mut slots[dst as usize], BinOp::Add, r) {
                                pc += 1;
                                continue;
                            }
                        }
                        let rhs = tri!(self.take(slots, consts, src));
                        tri!(add_to(&mut slots[dst as usize], rhs));
                    }
                    Op::AddGK { id, src, k } => {
                        if let Some(Some(Value::Int(n))) = self.script.get_mut(id as usize) {
                            if let Some(sum) = n.checked_add(k as i64) {
                                *n = sum;
                                pc += 1;
                                continue;
                            }
                        }
                        if let Some(r) = peek(&self.script, slots, consts, src).and_then(plain_of) {
                            if let Some(Some(x)) = self.script.get_mut(id as usize) {
                                if number_to(x, BinOp::Add, r) {
                                    pc += 1;
                                    continue;
                                }
                            }
                        }
                        let rhs = tri!(self.take(slots, consts, src));
                        tri!(add_to(tri!(self.global_mut(id)), rhs));
                    }
                    Op::ArithTo { op, dst, src } => {
                        if let Some(r) = peek(&self.script, slots, consts, src).and_then(plain_of) {
                            if number_to(&mut slots[dst as usize], op, r) {
                                release_plain(slots, src);
                                pc += 1;
                                continue;
                            }
                        }
                        let rhs = tri!(self.take(slots, consts, src));
                        tri!(op_to(&mut slots[dst as usize], op, rhs));
                    }
                    Op::AddG { id, src } => {
                        // A number added to a number the script holds.
                        if let Some(r) = peek(&self.script, slots, consts, src).and_then(plain_of) {
                            if let Some(Some(x)) = self.script.get_mut(id as usize) {
                                if number_to(x, BinOp::Add, r) {
                                    release_plain(slots, src);
                                    pc += 1;
                                    continue;
                                }
                            }
                        }
                        let rhs = tri!(self.take(slots, consts, src));
                        tri!(add_to(tri!(self.global_mut(id)), rhs));
                    }
                    Op::ArithG { op, id, src } => {
                        if let Some(r) = peek(&self.script, slots, consts, src).and_then(plain_of) {
                            if let Some(Some(x)) = self.script.get_mut(id as usize) {
                                if number_to(x, op, r) {
                                    release_plain(slots, src);
                                    pc += 1;
                                    continue;
                                }
                            }
                        }
                        let rhs = tri!(self.take(slots, consts, src));
                        tri!(op_to(tri!(self.global_mut(id)), op, rhs));
                    }
                    Op::SetG { id, src } => {
                        if let Some(val) = peek(&self.script, slots, consts, src).and_then(plain_of)
                        {
                            if let Some(Some(slot)) = self.script.get_mut(id as usize) {
                                put_plain(slot, val);
                                release_plain(slots, src);
                                pc += 1;
                                continue;
                            }
                        }
                        let val = tri!(self.take(slots, consts, src));
                        *tri!(self.global_mut(id)) = val;
                    }
                    Op::LetG { id, src } => {
                        if let Some(val) = peek(&self.script, slots, consts, src).and_then(plain_of)
                        {
                            if let Some(Some(slot)) = self.script.get_mut(id as usize) {
                                put_plain(slot, val);
                                release_plain(slots, src);
                                pc += 1;
                                continue;
                            }
                        }
                        let val = tri!(self.take(slots, consts, src));
                        if let Some(slot) = self.script.get_mut(id as usize) {
                            *slot = Some(val);
                        }
                    }
                    Op::ChkG { id } => {
                        if self.var_ref(VarRef::Global(id), slots).is_none() {
                            tri!(Err(self.unknown(VarRef::Global(id))));
                        }
                    }
                    Op::JmpHasG { id, to } => {
                        if self.global_mut(id).is_ok() {
                            pc = to as usize;
                            continue;
                        }
                    }
                    Op::IndexSet { root, val, idx, op } => {
                        // A number or a Bool for an item of a list, by a position it has.
                        let found = match (
                            peek(&self.script, slots, consts, val).and_then(plain_of),
                            int_of(&self.script, slots, consts, idx),
                        ) {
                            (Some(rhs), Some(n)) => usize::try_from(n).ok().map(|at| (rhs, at)),
                            _ => None,
                        };
                        if let Some((rhs, at)) = found {
                            let target = if root.kind() == GLOBAL {
                                match self.script.get_mut(root.at()) {
                                    Some(Some(target)) => Some(target),
                                    _ => None,
                                }
                            } else {
                                slots.get_mut(root.at())
                            };
                            if let Some(Value::List(items)) = target {
                                if at < items.len() {
                                    let stored = match op {
                                        None => {
                                            items.items_mut().set_plain(at, rhs);
                                            true
                                        }
                                        // `xs[i] += n` on two numbers of the item's kind.
                                        Some(cop) => {
                                            items.items_mut().update_plain(at, cop.bin_op(), rhs)
                                        }
                                    };
                                    if stored {
                                        release_plain(slots, val);
                                        release_plain(slots, idx);
                                        pc += 1;
                                        continue;
                                    }
                                }
                            }
                        }
                        tri!(self.vm_index_set(root, val, idx, op, &mut sub!(), consts));
                    }
                    Op::FieldSet {
                        root,
                        val,
                        name,
                        op,
                    } => {
                        let field = &vc.fields[name as usize];
                        // A number or a Bool for a field of a record in a place of the body.
                        if root.kind() == LOCAL {
                            if let Some(rhs) =
                                peek(&self.script, slots, consts, val).and_then(plain_of)
                            {
                                if let Value::Model(record) = &mut slots[root.at()] {
                                    if let Some(at) = record.shape().find(field) {
                                        let slot = &mut record.values_mut()[at];
                                        let stored = match op {
                                            None => {
                                                put_plain(slot, rhs);
                                                true
                                            }
                                            Some(cop) => number_to(slot, cop.bin_op(), rhs),
                                        };
                                        if stored {
                                            release_plain(slots, val);
                                            pc += 1;
                                            continue;
                                        }
                                    }
                                }
                            }
                        }
                        let rhs = tri!(self.take(slots, consts, val));
                        if root.kind() == LOCAL {
                            if let Value::Model(record) = &mut slots[root.at()] {
                                if let Some(at) = record.shape().find(field) {
                                    tri!(store_in_slot(&mut record.values_mut()[at], op, rhs));
                                    pc += 1;
                                    continue;
                                }
                            }
                        }
                        let steps = [PlaceStep::Field(field)];
                        tri!(
                            self.mutate_place(var_of(root), &steps, &mut sub!(), false, |slot| {
                                store_in_slot(slot, op, rhs)
                            })
                        );
                    }
                    Op::Neg { dst, a } => {
                        let val = tri!(self.take(slots, consts, a));
                        let val = tri!(eval_neg(val));
                        put(&mut slots[dst as usize], val);
                    }
                    Op::Not { dst, a } => {
                        let val = tri!(self.take(slots, consts, a));
                        let val = tri!(eval_not(val));
                        put(&mut slots[dst as usize], val);
                    }
                    Op::Truth { dst, a } => {
                        let val = tri!(self.take(slots, consts, a));
                        let val = Value::Bool(tri!(truth(val)));
                        put(&mut slots[dst as usize], val);
                    }
                    Op::RangeChk { t } => {
                        tri!(extract_range_bound(&slots[t as usize]));
                    }
                    Op::Clear { lo, hi } => clear(slots, lo, hi),
                    Op::CallB { x, base, dst } => {
                        let (name, argc, quick) = &vc.bcalls[x as usize];
                        let val = match quick_call(*quick, slots, base as usize) {
                            Some(val) => val,
                            None if *quick == QUICK_PY => {
                                let (b, n) = (base as usize, *argc as usize);
                                let res = crate::pyrt::call_with_arity(
                                    name,
                                    n,
                                    &slots[b..b + n],
                                    &mut self.logs,
                                );
                                clear(slots, base, (b + n) as Slot);
                                tri!(res)
                            }
                            None => tri!(self.vm_builtin(
                                name,
                                base as usize,
                                *argc as usize,
                                slots,
                                info,
                                (depth, nest)
                            )),
                        };
                        put(&mut slots[dst as usize], val);
                    }
                    Op::DepthChk { f } => {
                        if depth + 1 >= MAX_CALL_DEPTH {
                            tri!(Err(depth_error(&code.fns[f as usize].name)));
                        }
                    }
                    Op::FieldSetAt { val, x, name, op } => {
                        let [root, i, _] = vc.pairs[x as usize];
                        let field = &vc.fields[name as usize];
                        let rhs = tri!(self.take(slots, consts, val));
                        let at = int_of(&self.script, slots, consts, i)
                            .and_then(|n| usize::try_from(n).ok());
                        let mut rhs = Some(rhs);
                        if let Some(k) = at {
                            let target = if root.kind() == GLOBAL {
                                match self.script.get_mut(root.at()) {
                                    Some(Some(target)) => Some(target),
                                    _ => None,
                                }
                            } else {
                                slots.get_mut(root.at())
                            };
                            // The record at a position `k` the list has, with the field.
                            let place = match target {
                                Some(Value::List(list)) if !list.is_plain() && k < list.len() => {
                                    match list.items_mut() {
                                        Items::Any(items) => match &mut items[k] {
                                            Value::Model(record) => record
                                                .shape()
                                                .find(field)
                                                .map(|at| &mut record.values_mut()[at]),
                                            _ => None,
                                        },
                                        _ => None,
                                    }
                                }
                                _ => None,
                            };
                            if let (Some(place), Some(value)) = (place, rhs.take()) {
                                tri!(store_in_slot(place, op, value));
                                release_plain(slots, i);
                                pc += 1;
                                continue;
                            }
                        }
                        let index = tri!(self.take(slots, consts, i));
                        let rhs = rhs.unwrap_or(Value::Unit);
                        let steps = [PlaceStep::Index(index), PlaceStep::Field(field)];
                        tri!(
                            self.mutate_place(var_of(root), &steps, &mut sub!(), false, |slot| {
                                store_in_slot(slot, op, rhs)
                            })
                        );
                    }
                    Op::IndexSet2 { val, x, op } => {
                        let [root, i, k] = vc.pairs[x as usize];
                        // A number or a Bool is stored as it is; anything else as a value.
                        let plain = peek(&self.script, slots, consts, val).and_then(plain_of);
                        let at = match (
                            int_of(&self.script, slots, consts, i),
                            int_of(&self.script, slots, consts, k),
                        ) {
                            (Some(i), Some(k)) => {
                                usize::try_from(i).ok().zip(usize::try_from(k).ok())
                            }
                            _ => None,
                        };
                        let mut item = match plain {
                            Some(_) => None,
                            None => Some(tri!(self.take(slots, consts, val))),
                        };
                        let mut stored = false;
                        if let Some((i, k)) = at {
                            let target = if root.kind() == GLOBAL {
                                match self.script.get_mut(root.at()) {
                                    Some(Some(target)) => Some(target),
                                    _ => None,
                                }
                            } else {
                                slots.get_mut(root.at())
                            };
                            // The row `i` of a list of lists, and a position `k` it has.
                            let row = match target {
                                Some(Value::List(rows)) if !rows.is_plain() && i < rows.len() => {
                                    match rows.items_mut() {
                                        Items::Any(rows) => match &mut rows[i] {
                                            Value::List(row) if k < row.len() => Some(row),
                                            _ => None,
                                        },
                                        _ => None,
                                    }
                                }
                                _ => None,
                            };
                            if let Some(row) = row {
                                stored = match (op, plain) {
                                    (None, Some(plain)) => {
                                        row.items_mut().set_plain(k, plain);
                                        true
                                    }
                                    (Some(cop), Some(plain)) => {
                                        row.items_mut().update_plain(k, cop.bin_op(), plain)
                                    }
                                    (None, None) => match item.take() {
                                        Some(item) => {
                                            row.items_mut().set(k, item);
                                            true
                                        }
                                        None => false,
                                    },
                                    (Some(_), None) => false,
                                };
                            }
                        }
                        if stored {
                            if plain.is_some() {
                                release_plain(slots, val);
                            }
                            release_plain(slots, i);
                            release_plain(slots, k);
                        } else {
                            let rhs = match (plain, item) {
                                (Some(plain), _) => {
                                    release_plain(slots, val);
                                    crate::value::value_of(plain)
                                }
                                (None, Some(item)) => item,
                                (None, None) => Value::Unit,
                            };
                            tri!(self.vm_index_set2(root, i, k, rhs, op, &mut sub!(), consts));
                        }
                    }
                    Op::Push { root, val, x } => {
                        // A number or a Bool goes in as it is; anything else as a value.
                        let plain = peek(&self.script, slots, consts, val).and_then(plain_of);
                        let item = match plain {
                            Some(_) => None,
                            None => Some(tri!(self.take(slots, consts, val))),
                        };
                        let target = if root.kind() == GLOBAL {
                            match self.script.get_mut(root.at()) {
                                Some(Some(target)) => Some(target),
                                _ => None,
                            }
                        } else {
                            slots.get_mut(root.at())
                        };
                        match target {
                            Some(Value::List(items)) if items.len() < stdlib::MAX_BUILT_LEN => {
                                match (plain, item) {
                                    (Some(plain), _) => items.items_mut().push_plain(plain),
                                    (None, Some(item)) => items.items_mut().push(item),
                                    (None, None) => {}
                                }
                                if plain.is_some() {
                                    release_plain(slots, val);
                                }
                            }
                            _ => {
                                let item = match (plain, item) {
                                    (Some(plain), _) => {
                                        release_plain(slots, val);
                                        crate::value::value_of(plain)
                                    }
                                    (None, Some(item)) => item,
                                    (None, None) => Value::Unit,
                                };
                                let (ex, _) = &vc.exs[x as usize];
                                tri!(self.vm_push(root, item, ex, &mut sub!()));
                            }
                        }
                    }
                    Op::IndexSetField { p, name, op } => {
                        let [root, idx, val] = vc.pairs[p as usize];
                        let rhs = tri!(self.take(slots, consts, val));
                        let key = tri!(self.take(slots, consts, idx));
                        let field = &vc.fields[name as usize];
                        let steps = [PlaceStep::Field(field), PlaceStep::Index(key)];
                        // As the tree walker: `=` adds a key the map lacks, `op=` does not.
                        let insert = op.is_none();
                        tri!(
                            self.mutate_place(var_of(root), &steps, &mut sub!(), insert, |slot| {
                                store_in_slot(slot, op, rhs)
                            })
                        );
                    }
                    Op::PushField { p, x, name } => {
                        let [root, val, _] = vc.pairs[p as usize];
                        let item = tri!(self.take(slots, consts, val));
                        let field = &vc.fields[name as usize];
                        let target = if root.kind() == GLOBAL {
                            match self.script.get_mut(root.at()) {
                                Some(Some(target)) => Some(target),
                                _ => None,
                            }
                        } else {
                            slots.get_mut(root.at())
                        };
                        // A list in a field of an object: added to where it is.
                        let held = match target {
                            Some(Value::Model(record)) => match record.shape().find(field) {
                                Some(at) => match &mut record.values_mut()[at] {
                                    Value::List(items) if items.len() < stdlib::MAX_BUILT_LEN => {
                                        Some(items)
                                    }
                                    _ => None,
                                },
                                None => None,
                            },
                            _ => None,
                        };
                        match held {
                            Some(items) => items.items_mut().push(item),
                            None => {
                                let (ex, _) = &vc.exs[x as usize];
                                tri!(self.vm_push_field(root, field, item, ex, &mut sub!()));
                            }
                        }
                    }
                    Op::PushAt { p, x } => {
                        let [root, key, val] = vc.pairs[p as usize];
                        let item = tri!(self.take(slots, consts, val));
                        let key = tri!(self.take(slots, consts, key));
                        let target = if root.kind() == GLOBAL {
                            match self.script.get_mut(root.at()) {
                                Some(Some(target)) => Some(target),
                                _ => None,
                            }
                        } else {
                            slots.get_mut(root.at())
                        };
                        // A list kept in a map under a text or whole-number key: added to
                        // where it is.
                        let held = match (target, &key) {
                            (Some(Value::Map(map)), Value::Str(k))
                                if !k.starts_with(crate::map_keys::MARK) =>
                            {
                                crate::value::to_change(map).get_mut(k.as_str())
                            }
                            (Some(Value::Map(map)), Value::Int(n)) => {
                                crate::value::to_change(map).get_int_mut(*n)
                            }
                            _ => None,
                        };
                        let held = match held {
                            Some(Value::List(items)) if items.len() < stdlib::MAX_BUILT_LEN => {
                                Some(items)
                            }
                            _ => None,
                        };
                        match held {
                            Some(items) => items.items_mut().push(item),
                            None => {
                                let (ex, _) = &vc.exs[x as usize];
                                tri!(self.vm_push_at(root, key, item, ex, &mut sub!()));
                            }
                        }
                    }
                    Op::Len { dst, a, x } => {
                        let (ex, rel) = &vc.exs[x as usize];
                        let val = tri!(self.vm_len(a, ex, &mut sub!(), nest + *rel as usize));
                        put(&mut slots[dst as usize], val);
                    }
                    Op::Tree { dst, x } => {
                        let (ex, rel) = &vc.exs[x as usize];
                        let val = tri!(self.eval(ex, &mut sub!(), nest + *rel as usize));
                        put(&mut slots[dst as usize], val);
                    }
                    Op::Meth { dst, a, x } => {
                        let val = tri!(self.vm_meth(vc, pc, slots, consts, a, x));
                        put(&mut slots[dst as usize], val);
                    }
                    Op::InTuple { dst, a, base, n } => {
                        let val = tri!(self.vm_in_tuple(slots, consts, a, base, n));
                        put(&mut slots[dst as usize], val);
                    }
                    Op::TreeSt { x } => {
                        let (st, rel) = &vc.sts[x as usize];
                        match tri!(self.exec_stmt(st, &mut sub!(), nest + *rel as usize)) {
                            Flow::Go => {}
                            flow => {
                                clear(slots, vc.nslots, vc.frame as Slot);
                                flow_out!(flow);
                            }
                        }
                    }
                    Op::Out { kind } => {
                        if self.vm_frames.len() == entry {
                            return Ok(match kind {
                                OUT_BREAK => Flow::Break,
                                OUT_NEXT => Flow::Next,
                                _ => Flow::Go,
                            });
                        }
                        let (fr, stored) = pop!();
                        if let Err(err) = stored {
                            pc = fr.pc as usize;
                            break 'run err;
                        }
                        put(&mut slots[fr.dst as usize], Value::Unit);
                        pc = fr.pc as usize + 1;
                        continue;
                    }
                }
                pc += 1;
            };
            // The instruction at `pc` failed: a `try` of the running body goes on, or the
            // error goes to the calling body, at its call.
            loop {
                // Machine code that hands an error back has done this for the running body.
                if !std::mem::take(&mut noted) {
                    if let Some(target) = self.vm_handler(vc, slots, pc, &err) {
                        pc = target;
                        break;
                    }
                    clear(slots, vc.nslots, vc.frame as Slot);
                    // The innermost statement is the first to see the error.
                    self.note_frame(vc.lines[pc], depth as u32, vc.unit, slots);
                }
                if self.vm_frames.len() == entry {
                    return Err(err);
                }
                let (fr, _) = pop!();
                pc = fr.pc as usize;
            }
        }
    }

    /// The item a lending call took is stored where it was taken from; `slots` is the
    /// calling frame.
    pub(crate) fn vm_give_back(
        &mut self,
        lend: &Lend,
        back: Value,
        slots: &mut [Value],
        consts: &[Value],
    ) -> Result<(), LangError> {
        if lend.whole {
            match lend.root {
                VarRef::Local(slot) => slots[slot as usize] = back,
                VarRef::Global(id) | VarRef::Ovr(id) => *self.global_mut(id)? = back,
            }
            return Ok(());
        }
        let i = int_of(&self.script, slots, consts, lend.idx).unwrap_or(0);
        release_plain(slots, lend.idx);
        let target = match lend.root {
            VarRef::Local(slot) => &mut slots[slot as usize],
            VarRef::Global(id) | VarRef::Ovr(id) => self.global_mut(id)?,
        };
        let at = match &*target {
            Value::List(items) => position(i, items.len()),
            _ => None,
        };
        match (target, at) {
            (Value::List(items), Some(at)) => {
                items.items_mut().set(at, back);
                Ok(())
            }
            // The call changed what the name holds: the store fails as it does in `eval.rs`.
            (target, _) => {
                let steps = [PlaceStep::Index(Value::Int(i))];
                *crate::eval::walk_place(target, &steps, false)? = back;
                Ok(())
            }
        }
    }

    /// The `try` of the body `vc` that catches the error the instruction at `pc` raised:
    /// where the body goes on.
    #[inline(never)]
    pub(crate) fn vm_handler(
        &mut self,
        vc: &VmCode,
        slots: &mut [Value],
        pc: usize,
        err: &LangError,
    ) -> Option<usize> {
        for h in vc.handlers.iter() {
            if (h.start as usize) > pc || pc >= h.end as usize {
                continue;
            }
            // Whatever the block and the blocks inside it bound is gone, however it ended.
            clear(slots, h.tmp, vc.frame as Slot);
            clear(slots, h.lo, h.hi);
            let message = match catchable_message(err) {
                Some(m) if !h.recover_only || err.is_recoverable() => m,
                _ => continue,
            };
            crate::fault::caught(err, h.recover_only);
            crate::error::clear_fault();
            if let Some(slot) = h.err {
                slots[slot as usize] = Value::Str(crate::Text::from(message));
            }
            return Some(h.target as usize);
        }
        None
    }

    /// `a op b` when the operands are not two Ints the operator has an answer for.
    #[inline(never)]
    fn vm_bin(
        &mut self,
        op: BinOp,
        a: Src,
        b: Src,
        slots: &mut [Value],
        consts: &[Value],
    ) -> Result<Value, LangError> {
        // Two texts are compared where they are, not copied first.
        if let (Some(Value::Str(x)), Some(Value::Str(y))) = (
            peek(&self.script, slots, consts, a),
            peek(&self.script, slots, consts, b),
        ) {
            let order = x.as_str().cmp(y.as_str());
            let holds = match op {
                BinOp::Eq => Some(order.is_eq()),
                BinOp::Ne => Some(order.is_ne()),
                BinOp::Lt => Some(order.is_lt()),
                BinOp::Le => Some(order.is_le()),
                BinOp::Gt => Some(order.is_gt()),
                BinOp::Ge => Some(order.is_ge()),
                _ => None,
            };
            if let Some(holds) = holds {
                release(slots, a);
                release(slots, b);
                return Ok(Value::Bool(holds));
            }
            // `"item" + str(i)`: one text made of the two, read where they are.
            if op == BinOp::Add {
                let mut joined = x.clone();
                joined.push_str(y);
                release(slots, a);
                release(slots, b);
                return Ok(Value::Str(joined));
            }
        }
        // `[x] + rest`, `xs[:i] + xs[i + 1:]`: the right list read where it is, the left one
        // grown in place when it is a list just made.
        if op == BinOp::Add && lists_join(&self.script, slots, consts, a, b) {
            let l = self.take(slots, consts, a)?;
            if let (Value::List(x), Some(Value::List(y))) =
                (l, peek(&self.script, slots, consts, b))
            {
                let sum = x.join(y);
                release(slots, b);
                return Ok(Value::List(sum));
            }
        }
        let l = self.take(slots, consts, a)?;
        let r = self.take(slots, consts, b)?;
        if let (Value::Int(x), Value::Int(y)) = (&l, &r) {
            if let Some(val) = int_op(op, *x, *y) {
                return Ok(val);
            }
        }
        match number_op(op, &l, &r) {
            Some(val) => {
                // Two numbers own nothing.
                std::mem::forget(l);
                std::mem::forget(r);
                Ok(val)
            }
            None => bin_general(op, l, r),
        }
    }

    /// Calls `fc`, whose arguments stand at `base..` of the frame `act` holds, the way
    /// `eval.rs` does: for a call the loop cannot go on with itself. The body's statements
    /// stand at nesting level `n1`.
    #[inline(never)]
    fn vm_call(
        &mut self,
        fc: &FnCode,
        act: &mut Act<'_>,
        base: usize,
        n1: usize,
    ) -> Result<Value, LangError> {
        if self.trace_events.is_some() || act.slots.len() - base < fc.nslots {
            let mut args: Vec<Value> = act.slots[base..base + fc.nparams]
                .iter_mut()
                .map(|slot| std::mem::replace(slot, Value::Unit))
                .collect();
            let top = act.top;
            act.top = base;
            let res = self.run_fn(fc, &mut args, act.depth + 1, act, n1);
            act.top = top;
            return res;
        }
        let depth = act.depth + 1;
        let res = if depth >= MAX_CALL_DEPTH {
            Err(depth_error(&fc.name))
        } else {
            let mut callee = Act {
                slots: &mut act.slots[base..],
                top: fc.nslots,
                code: act.code,
                info: &fc.info,
                depth,
            };
            match self.run_body(fc, &mut callee, n1) {
                Ok(Flow::Ret(val) | Flow::Val(val)) => Ok(val),
                Ok(_) => Ok(Value::Unit),
                Err(e) => Err(e),
            }
        };
        clear(&mut act.slots[base..], 0, fc.nslots as Slot);
        res
    }

    #[inline(never)]
    fn vm_builtin(
        &mut self,
        name: &str,
        base: usize,
        argc: usize,
        slots: &mut [Value],
        info: &UnitInfo,
        (depth, nest): (usize, usize),
    ) -> Result<Value, LangError> {
        if name == crate::par::PAR_OK {
            let r = crate::interpreter::par_ok(&slots[base..base + argc]);
            clear(slots, base as Slot, (base + argc) as Slot);
            return Ok(r);
        }
        if name == crate::par::PAR_INTS {
            let r = slots[base..base + argc].iter().all(|a| matches!(a, Value::Int(_)));
            clear(slots, base as Slot, (base + argc) as Slot);
            return Ok(Value::Bool(r));
        }
        if name == crate::par::PAR_FORK_TRY {
            clear(slots, base as Slot, (base + argc) as Slot);
            return Ok(self.par_fork_try((depth, nest)));
        }
        if name == crate::par::PAR_FORK {
            let args: Vec<Value> = slots[base..base + argc].to_vec();
            clear(slots, base as Slot, (base + argc) as Slot);
            return self.par_fork(&args, (depth, nest));
        }
        if name == crate::par::PAR_MAP || name == crate::par::PAR_PRE {
            let args: Vec<Value> = slots[base..base + argc].to_vec();
            clear(slots, base as Slot, (base + argc) as Slot);
            if name == crate::par::PAR_PRE {
                return self.par_pre(&args, (depth, nest));
            }
            return self.par_map(&args, (depth, nest), false);
        }
        // The internal helpers of `a, b = pair` and `for a, b in xs`, the most frequent calls
        // of all, answered before the tables of named functions: a list of the right length,
        // and a list walked as it is, are moved out of their places, not copied.
        if argc >= 1 {
            let quick = match (name, &slots[base]) {
                (stdlib::UNPACK_FN, Value::List(items)) if argc == 2 => {
                    matches!(&slots[base + 1], Value::Int(want) if items.len() as i64 == *want)
                }
                (stdlib::PAIRS_FN, Value::List(_)) => argc == 1,
                _ => false,
            };
            if quick {
                let v = std::mem::replace(&mut slots[base], Value::Unit);
                clear(slots, base as Slot, (base + argc) as Slot);
                return Ok(v);
            }
        }
        let res = self.try_eval_builtin(name, &slots[base..base + argc], info);
        clear(slots, base as Slot, (base + argc) as Slot);
        if let Some(val) = res? {
            return Ok(val);
        }
        if depth + 1 >= MAX_CALL_DEPTH {
            return Err(depth_error(name));
        }
        Err(LangError::UnknownSymbol(name.to_string()))
    }

    /// [`Op::PrintLine`]: the texts from `base` joined by spaces as one line of output, as
    /// `eval.rs` writes it; their places are emptied.
    #[inline(never)]
    fn print_line(&mut self, slots: &mut [Value], base: usize, n: usize) {
        let mut line = String::new();
        for (i, slot) in slots[base..base + n].iter_mut().enumerate() {
            if i > 0 {
                line.push(' ');
            }
            if let Value::Str(text) = std::mem::replace(slot, Value::Unit) {
                line.push_str(&text);
            }
        }
        // A line left open by `print(.., end="")` or `sys.stdout.write` is ended by this one.
        if !(crate::pyrt::line_open() && crate::pyrt::close_line(&mut self.logs, &line)) {
            self.logs.push(line);
        }
    }

    #[inline(never)]
    fn vm_len(
        &mut self,
        a: Src,
        general: &Ex,
        act: &mut Act<'_>,
        nest: usize,
    ) -> Result<Value, LangError> {
        if !self.secrets_seen {
            match self.var_ref(var_of(a), act.slots) {
                Some(Value::List(items)) => return Ok(Value::Int(items.len() as i64)),
                Some(Value::Map(map)) => return Ok(Value::Int(map.len() as i64)),
                Some(Value::Str(s)) => return Ok(Value::Int(s.char_len() as i64)),
                _ => {}
            }
        }
        self.eval(general, act, nest)
    }

    /// `a[i]`: an element of a stored list or map is copied from where it is.
    #[cfg_attr(debug_assertions, inline)]
    #[cfg_attr(not(debug_assertions), inline(always))]
    fn vm_index(
        &mut self,
        a: Src,
        i: Src,
        slots: &mut [Value],
        consts: &[Value],
    ) -> Result<Value, LangError> {
        let found = match (
            peek(&self.script, slots, consts, a),
            peek(&self.script, slots, consts, i),
        ) {
            (Some(Value::List(items)), Some(Value::Int(n))) => {
                usize::try_from(*n).ok().and_then(|n| items.get(n))
            }
            (Some(Value::Map(map)), Some(Value::Str(key)))
                if !key.starts_with(crate::map_keys::MARK) =>
            {
                map.get(key.as_str()).map(copy_of)
            }
            _ => None,
        };
        if let Some(val) = found {
            release(slots, a);
            release(slots, i);
            return Ok(val);
        }
        self.vm_index_slow(a, i, slots, consts)
    }

    #[inline(never)]
    fn vm_index_slow(
        &mut self,
        a: Src,
        i: Src,
        slots: &mut [Value],
        consts: &[Value],
    ) -> Result<Value, LangError> {
        match a.kind() {
            GLOBAL => {
                let var = VarRef::Global(a.at() as u32);
                if self.var_ref(var, slots).is_none() {
                    return Err(self.unknown(var));
                }
                let idx = self.take(slots, consts, i)?;
                match self.var_ref(var, slots) {
                    Some(target) => eval_index(target, idx),
                    None => Err(self.unknown(var)),
                }
            }
            TEMP => {
                let target = std::mem::replace(&mut slots[a.at()], Value::Unit);
                let idx = self.take(slots, consts, i)?;
                eval_index(&target, idx)
            }
            _ => {
                let idx = self.take(slots, consts, i)?;
                eval_index(held(slots, consts, a), idx)
            }
        }
    }

    #[inline(never)]
    fn vm_field(
        &mut self,
        a: Src,
        field: &str,
        slots: &mut [Value],
        consts: &[Value],
    ) -> Result<Value, LangError> {
        match a.kind() {
            GLOBAL => {
                let var = VarRef::Global(a.at() as u32);
                match self.var_ref(var, slots) {
                    Some(target) => field_of(target, field),
                    None => Err(self.unknown(var)),
                }
            }
            TEMP => {
                let target = std::mem::replace(&mut slots[a.at()], Value::Unit);
                field_of(&target, field)
            }
            _ => field_of(held(slots, consts, a), field),
        }
    }

    /// `name[i][k] = rhs` (or `op= rhs`) in every case the instruction itself does not
    /// finish: `k` is read, then `i`, and the place is walked as the tree walker walks it.
    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn vm_index_set2(
        &mut self,
        root: Src,
        i: Src,
        k: Src,
        rhs: Value,
        op: Option<CompoundOp>,
        act: &mut Act<'_>,
        consts: &[Value],
    ) -> Result<(), LangError> {
        let k = self.take(act.slots, consts, k)?;
        let var = if root.kind() == GLOBAL {
            VarRef::Global(root.at() as u32)
        } else {
            VarRef::Local(root.at() as Slot)
        };
        let i = self.take(act.slots, consts, i)?;
        let steps = [PlaceStep::Index(i), PlaceStep::Index(k)];
        self.mutate_place(var, &steps, act, op.is_none(), |slot| {
            store_in_slot(slot, op, rhs)
        })
    }

    /// `name.push(item)` where the name holds no list, or a list that is full: the method's
    /// own code says what is wrong, as it does for the tree walker.
    #[inline(never)]
    fn vm_push(
        &mut self,
        root: Src,
        item: Value,
        ex: &Ex,
        act: &mut Act<'_>,
    ) -> Result<(), LangError> {
        let method: &str = match ex {
            Ex::MutMethod(m) => &m.method,
            _ => "push",
        };
        let var = if root.kind() == GLOBAL {
            VarRef::Global(root.at() as u32)
        } else {
            VarRef::Local(root.at() as Slot)
        };
        self.mutate_place(var, &[], act, false, |slot| {
            stdlib::mutate_list(slot, method, vec![item])
        })
        .map(|_| ())
    }

    /// `root.field.push(item)` by the general path, with the value already worked out.
    #[inline(never)]
    fn vm_push_field(
        &mut self,
        root: Src,
        field: &Arc<str>,
        item: Value,
        ex: &Ex,
        act: &mut Act<'_>,
    ) -> Result<(), LangError> {
        let method: &str = match ex {
            Ex::MutMethod(m) => &m.method,
            _ => "push",
        };
        let var = var_of(root);
        self.mutate_place(var, &[PlaceStep::Field(field)], act, false, |slot| {
            stdlib::mutate_list(slot, method, vec![item])
        })
        .map(|_| ())
    }

    /// `root[key].push(item)` by the general path, with the value and key already worked out.
    #[inline(never)]
    fn vm_push_at(
        &mut self,
        root: Src,
        key: Value,
        item: Value,
        ex: &Ex,
        act: &mut Act<'_>,
    ) -> Result<(), LangError> {
        let method: &str = match ex {
            Ex::MutMethod(m) => &m.method,
            _ => "push",
        };
        let var = var_of(root);
        self.mutate_place(var, &[PlaceStep::Index(key)], act, false, |slot| {
            stdlib::mutate_list(slot, method, vec![item])
        })
        .map(|_| ())
    }

    /// `root[idx] = val`, or `root[idx] op= val`.
    #[inline(never)]
    fn vm_index_set(
        &mut self,
        root: Src,
        val: Src,
        idx: Src,
        op: Option<CompoundOp>,
        act: &mut Act<'_>,
        consts: &[Value],
    ) -> Result<(), LangError> {
        let mut rhs = self.take(act.slots, consts, val)?;
        if op.is_none() && idx.kind() != GLOBAL {
            // A position inside a list, or a key of a map: stored without a copy of the
            // index. A key the map has keeps its place; a new one is added.
            if root.kind() == GLOBAL {
                if let Some(Some(target)) = self.script.get_mut(root.at()) {
                    match (target, held(act.slots, consts, idx)) {
                        (Value::List(items), Value::Int(i)) => {
                            if let Some(i) = usize::try_from(*i).ok().filter(|i| *i < items.len()) {
                                items.items_mut().set(i, rhs);
                                release(act.slots, idx);
                                return Ok(());
                            }
                        }
                        (Value::Map(map), Value::Str(key))
                            if !key.starts_with(crate::map_keys::MARK) =>
                        {
                            crate::value::to_change(map).put(key, rhs);
                            release(act.slots, idx);
                            return Ok(());
                        }
                        (Value::Map(map), Value::Int(n)) => {
                            crate::value::to_change(map).put_int(*n, rhs);
                            release(act.slots, idx);
                            return Ok(());
                        }
                        _ => {}
                    }
                }
            } else {
                let at = root.at();
                let i = match held(act.slots, consts, idx) {
                    Value::Int(i) => usize::try_from(*i).ok(),
                    _ => None,
                };
                // A text that begins with the mark byte is kept under a key of its own
                // (`map_keys.rs`): the general store below writes that.
                let is_key = matches!(held(act.slots, consts, idx), Value::Str(k) if !k.starts_with(crate::map_keys::MARK));
                let int_key = match held(act.slots, consts, idx) {
                    Value::Int(n) => Some(*n),
                    _ => None,
                };
                match &mut act.slots[at] {
                    Value::List(items) => {
                        if let Some(i) = i.filter(|i| *i < items.len()) {
                            items.items_mut().set(i, rhs);
                            release(act.slots, idx);
                            return Ok(());
                        }
                    }
                    Value::Map(map) if int_key.is_some() => {
                        let n = int_key.unwrap_or_default();
                        crate::value::to_change(map).put_int(n, rhs);
                        release(act.slots, idx);
                        return Ok(());
                    }
                    Value::Map(_) if is_key => {
                        // The map leaves its place while the key is read from another.
                        let mut target = std::mem::replace(&mut act.slots[at], Value::Unit);
                        if let (Value::Map(map), Value::Str(key)) =
                            (&mut target, held(act.slots, consts, idx))
                        {
                            let map = crate::value::to_change(map);
                            let rhs = std::mem::replace(&mut rhs, Value::Unit);
                            match map.get_mut(key.as_str()) {
                                Some(slot) => *slot = rhs,
                                None => {
                                    map.insert(key.clone(), rhs);
                                }
                            }
                        }
                        act.slots[at] = target;
                        release(act.slots, idx);
                        return Ok(());
                    }
                    _ => {}
                }
            }
        }
        let idx_val = self.take(act.slots, consts, idx)?;
        self.index_store(var_of(root), op, rhs, idx_val, act)
    }
}

/// Whether `a + b` is of two lists that join: alike (a list with a list, a tuple with a
/// tuple) and within the length limit. Their sum keeps the left list's items, grown in place
/// when nothing else holds that list ([`crate::list::List::join`]).
#[inline(never)]
fn lists_join(script: &[Option<Value>], slots: &[Value], consts: &[Value], a: Src, b: Src) -> bool {
    matches!(
        (peek(script, slots, consts, a), peek(script, slots, consts, b)),
        (Some(Value::List(x)), Some(Value::List(y)))
            if x.alike(y) && x.len().saturating_add(y.len()) <= stdlib::MAX_BUILT_LEN
    )
}
