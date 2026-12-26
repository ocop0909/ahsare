//! Runs a resolved program (`resolve.rs`).
//!
//! Local names are places in an array. All frames of one evaluation share one array, the
//! value stack: a frame is the first `nslots` values of the slice its [`Act`] holds, and the
//! rest of the slice is free for the frames of the calls it makes. A call therefore
//! allocates nothing: the arguments are evaluated straight into the new frame, and the frame
//! is emptied when the call ends. Everything beyond the running frames is `Unit`.
//!
//! What a program can observe is the same as with the evaluator this one replaces, which
//! walked the parser's tree: the order in which things are evaluated, the texts of errors,
//! and where the limits on call depth, loop passes and evaluation nesting stop a program.
//! The nesting level is counted per node of the parser's tree, as before: a node at level
//! `n` needs `n` below the limit and evaluates its parts at `n + 1`. The comments below
//! name the cases where the old evaluator's order of checks was not the obvious one.

use crate::ast::BinOp;
use crate::interpreter::{
    append_in_place, catchable_message, eval_index, eval_method_call, extract_list_index,
    extract_map_key, extract_map_key_str, extract_range_bound, field_of, nesting_error, no_field,
    read_step, same_collection, store_in_slot, stored_step, AhsareInterpreter, ArgBuf, PlaceStep,
};
use crate::limits::{MAX_CALL_DEPTH, MAX_EVAL_DEPTH, MAX_LOOP_ITERATIONS};
use crate::resolve::*;
use crate::stdlib;
use crate::tracer::{format_trace_value, TraceEvent, MAX_TRACE_EVENTS};
use crate::ui::UiNode;
use crate::value::{
    copy_of, eval_arith, eval_cmp, eval_neg, eval_not, int_cmp, int_op, number_op, put, truth,
    List, Record, Value,
};
use crate::LangError;
use std::sync::Arc;
use std::time::Instant;

/// How many values the value stack of an interpreter holds. A call whose frame does not fit
/// gets a piece of its own.
pub(crate) const STACK_SLOTS: usize = 8192;

/// Room for further calls in a piece made for a call the stack had no room for.
const FAR_SLOTS: usize = 128;

/// One running function body, script, route, view or action.
pub(crate) struct Act<'a> {
    /// The frame, then the free part of the value stack.
    pub(crate) slots: &'a mut [Value],
    /// The first free value: the end of the frame, or of the arguments already evaluated for
    /// a call that is being prepared.
    pub(crate) top: usize,
    pub(crate) code: &'a Compiled,
    pub(crate) info: &'a UnitInfo,
    /// How many calls deep the body runs.
    pub(crate) depth: usize,
}

pub(crate) enum Flow {
    /// Carry on with the next statement.
    Go,
    /// The value of the expression that ends a body.
    Val(Value),
    Ret(Value),
    Break,
    Next,
}

// The small helpers of the hot path are always inlined in an optimised build. A build without
// optimisation would give every inlined copy its own space in the caller's frame, and a deep
// program would use many times the native stack, so there they stay ordinary functions.

macro_rules! check_stack {
    ($interp:expr) => {
        #[cfg(not(target_arch = "wasm32"))]
        {
            if crate::stack::here_inline() < $interp.stack_floor {
                return Err(crate::interpreter::stack_error());
            }
        }
    };
}

#[cfg_attr(debug_assertions, inline)]
#[cfg_attr(not(debug_assertions), inline(always))]
pub(crate) fn clear(slots: &mut [Value], lo: Slot, hi: Slot) {
    for slot in &mut slots[lo as usize..hi as usize] {
        put(slot, Value::Unit);
    }
}

#[cold]
#[inline(never)]
pub(crate) fn loop_limit() -> LangError {
    LangError::RuntimeError(format!(
        "Loop iteration limit ({MAX_LOOP_ITERATIONS}) exceeded"
    ))
}

#[cold]
#[inline(never)]
pub(crate) fn depth_error(name: &str) -> LangError {
    LangError::RuntimeError(format!(
        "Maximum call depth ({MAX_CALL_DEPTH}) exceeded calling `{name}`"
    ))
}

#[cold]
fn not_a_place() -> LangError {
    LangError::RuntimeError("Target expression is not a mutable place".into())
}

#[inline(never)]
pub(crate) fn bin_general(op: BinOp, l: Value, r: Value) -> Result<Value, LangError> {
    match op {
        BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Rem => {
            eval_arith(op.as_str(), l, r)
        }
        _ => eval_cmp(op.as_str(), l, r),
    }
}

/// `slot += rhs`: a String or List grows in place; anything else is `slot = slot + rhs`.
#[cfg_attr(debug_assertions, inline)]
#[cfg_attr(not(debug_assertions), inline(always))]
pub(crate) fn add_to(slot: &mut Value, rhs: Value) -> Result<(), LangError> {
    if let (Value::Int(a), Value::Int(b)) = (&*slot, &rhs) {
        if let Some(sum) = a.checked_add(*b) {
            std::mem::forget(rhs);
            put(slot, Value::Int(sum));
            return Ok(());
        }
    }
    add_to_general(slot, rhs)
}

#[inline(never)]
fn add_to_general(slot: &mut Value, rhs: Value) -> Result<(), LangError> {
    if let Some(sum) = number_op(BinOp::Add, slot, &rhs) {
        *slot = sum;
    } else if !append_in_place(slot, &rhs) {
        *slot = eval_arith("+", slot.clone(), rhs)?;
    }
    Ok(())
}

/// `slot op= rhs` for the other operators.
#[inline]
pub(crate) fn op_to(slot: &mut Value, op: BinOp, rhs: Value) -> Result<(), LangError> {
    // Python's `s -= t` of two sets changes `s` itself (CPython's
    // `set_difference_update`; docs/DESIGN_V136.md).
    if let (BinOp::Sub, Value::Map(m), Value::Map(o)) = (op, &mut *slot, &rhs) {
        if m.is_set() && o.is_set() && crate::dict::python_rules_running() {
            let same = std::sync::Arc::ptr_eq(m, o);
            crate::value::to_change(m).difference_update(o, same);
            return Ok(());
        }
    }
    match number_op(op, slot, &rhs) {
        Some(updated) => *slot = updated,
        None => *slot = eval_arith(op.as_str(), slot.clone(), rhs)?,
    }
    Ok(())
}

/// What an index error calls a list: Python says "list assignment index" for `xs[i] = v`.
fn list_label(stored: bool) -> &'static str {
    if stored && crate::dict::python_rules_running() {
        "List assignment"
    } else {
        "List"
    }
}

/// The place `steps` lead to from `curr`. A collection another value still shares is copied
/// on the way, so the change stays with this holder.
pub(crate) fn walk_place<'v>(
    mut curr: &'v mut Value,
    steps: &[PlaceStep<'_>],
    insert_last_map_key: bool,
) -> Result<&'v mut Value, LangError> {
    for (idx, step) in steps.iter().enumerate() {
        let is_last = idx + 1 == steps.len();
        match step {
            PlaceStep::Index(idx_val) => match curr {
                Value::List(items) => {
                    let i = extract_list_index(idx_val)?;
                    let pos = stdlib::resolve_index(
                        i,
                        items.len(),
                        list_label(is_last && insert_last_map_key),
                    )?;
                    curr = &mut items.values_mut()[pos];
                }
                Value::Map(map) => {
                    // A whole number key, and a tuple of whole numbers, is searched for with no
                    // text made; the key's text is made only for a new entry.
                    let mut text_key = None;
                    let found = match idx_val {
                        Value::Int(n) => map.find_int(*n),
                        Value::List(t)
                            if matches!(t.items(), crate::list::Items::Int(_))
                                && !t.shape().is_bytes() =>
                        {
                            let crate::list::Items::Int(ns) = t.items() else {
                                unreachable!("checked just above")
                            };
                            if is_last && insert_last_map_key {
                                // Found or added in one search: the key's text is written
                                // once, and copied only for a new entry.
                                let map = crate::value::to_change(map);
                                let at = crate::map_keys::with_int_tuple_key(
                                    ns.iter().copied(),
                                    |k| map.place_formless(k),
                                );
                                curr = map.value_at_mut(at).expect("a position the map gave");
                                continue;
                            }
                            crate::map_keys::with_int_tuple_key(ns.iter().copied(), |k| {
                                map.find_formless(k)
                            })
                        }
                        other => {
                            let key = extract_map_key_str(other)?;
                            let at = map.position(&key);
                            text_key = Some(key);
                            at
                        }
                    };
                    let (map, at) = match found {
                        Some(at) => (crate::value::to_change(map), at),
                        // The key is not there (the search just said so): it is added with
                        // no second search.
                        None if is_last && insert_last_map_key => {
                            let key = match text_key {
                                Some(key) => key,
                                None => extract_map_key_str(idx_val)?,
                            }
                            .into_owned();
                            let map = crate::value::to_change(map);
                            let at = map.push_known_absent(key.into(), Value::Unit);
                            (map, at)
                        }
                        None => {
                            let key = match text_key {
                                Some(key) => key,
                                None => extract_map_key_str(idx_val)?,
                            };
                            let Some(made) = map.made() else {
                                return Err(LangError::RuntimeError(format!(
                                    "Key {} not found in map",
                                    crate::map_keys::shown(&key)
                                )));
                            };
                            let key = key.into_owned();
                            let map = crate::value::to_change(map);
                            let at = map.push_known_absent(key.into(), made);
                            (map, at)
                        }
                    };
                    curr = map.value_at_mut(at).expect("a position the map gave");
                }
                Value::Secret(_) => {
                    return Err(LangError::SecretLeak(
                        "Cannot mutate inside a secret value".into(),
                    ))
                }
                other => {
                    return Err(LangError::RuntimeError(format!(
                        "Cannot index into {}",
                        stdlib::type_name(other)
                    )))
                }
            },
            PlaceStep::Field(field_name) => match curr {
                Value::Model(record) => {
                    let Some(at) = record.shape().find(field_name) else {
                        return Err(no_field(record.name(), field_name));
                    };
                    curr = &mut record.values_mut()[at];
                }
                Value::Secret(_) => {
                    return Err(LangError::SecretLeak(
                        "Cannot mutate field on a secret value".into(),
                    ))
                }
                other => {
                    return Err(LangError::RuntimeError(format!(
                        "Cannot access field `{field_name}` on {}",
                        stdlib::type_name(other)
                    )))
                }
            },
        }
    }
    Ok(curr)
}

/// A place lent to a call: the argument's position, where the place starts, the name it
/// starts from, and whether its value moves into the call.
type LentPlace<'p> = (usize, VarRef, &'p str, bool, Steps<'p>);

/// The steps of a lent place. A place of one step, like `items[i]`, needs no allocation.
enum Steps<'p> {
    One([PlaceStep<'p>; 1]),
    Many(Vec<PlaceStep<'p>>),
}

impl<'p> std::ops::Deref for Steps<'p> {
    type Target = [PlaceStep<'p>];

    #[inline]
    fn deref(&self) -> &[PlaceStep<'p>] {
        match self {
            Steps::One(step) => step,
            Steps::Many(steps) => steps,
        }
    }
}

/// A list that is nearly always empty or one item long: the first item needs no allocation.
struct Few<T> {
    first: Option<T>,
    rest: Vec<T>,
}

impl<T> Few<T> {
    fn new() -> Self {
        Self {
            first: None,
            rest: Vec::new(),
        }
    }

    fn push(&mut self, item: T) {
        if self.first.is_none() && self.rest.is_empty() {
            self.first = Some(item);
        } else {
            self.rest.push(item);
        }
    }

    /// The items in the order they were added.
    fn into_iter(self) -> impl Iterator<Item = T> {
        self.first.into_iter().chain(self.rest)
    }
}

/// Runs `f` on the place `steps` lead to from `curr` ([`walk_place`]). An item of a list
/// of plain numbers is no `Value` of its own: `f` gets a copy, and what it leaves there is
/// stored back, so the list stays a list of plain numbers when the kind is kept.
pub(crate) fn with_place<F, R>(
    curr: &mut Value,
    steps: &[PlaceStep<'_>],
    insert_last_map_key: bool,
    f: F,
) -> Result<R, LangError>
where
    F: FnOnce(&mut Value) -> Result<R, LangError>,
{
    let Some((last @ PlaceStep::Index(idx_val), head)) = steps.split_last() else {
        return f(walk_place(curr, steps, insert_last_map_key)?);
    };
    let parent = walk_place(curr, head, false)?;
    if let Value::List(items) = parent {
        if items.is_plain() {
            let i = extract_list_index(idx_val)?;
            let pos = stdlib::resolve_index(i, items.len(), list_label(insert_last_map_key))?;
            let mut item = items.get(pos).unwrap_or(Value::Unit);
            let res = f(&mut item);
            items.items_mut().set(pos, item);
            return res;
        }
    }
    f(walk_place(
        parent,
        std::slice::from_ref(last),
        insert_last_map_key,
    )?)
}

/// What a comprehension walks: the numbers of a range, or the items of a list.
enum CompSource {
    Range(std::ops::Range<i64>),
    Items(crate::list::IntoIter),
}

impl Iterator for CompSource {
    type Item = Value;

    #[inline]
    fn next(&mut self) -> Option<Value> {
        match self {
            CompSource::Range(range) => range.next().map(Value::Int),
            CompSource::Items(items) => items.next(),
        }
    }
}

/// The value of the place `steps` lead to from `root`, as an argument reads it.
fn read_place(root: &Value, steps: &[PlaceStep<'_>]) -> Result<Value, LangError> {
    // Walked where it is stored: only the value at the end is copied.
    let (at, done) = stored_place(root, steps);
    if done == steps.len() {
        return Ok(at.clone());
    }
    // A step that makes a value of its own (a character of a String, a field of every item
    // of a list) or fails.
    let mut value = read_step(at, &steps[done])?;
    for step in &steps[done + 1..] {
        value = read_step(&value, step)?;
    }
    Ok(value)
}

/// As far as `steps` lead from `root` through stored values, and how many steps that is.
#[inline]
fn stored_place<'v>(root: &'v Value, steps: &[PlaceStep<'_>]) -> (&'v Value, usize) {
    let mut at = root;
    let mut done = 0;
    while let Some(next) = steps.get(done).and_then(|step| stored_step(at, step)) {
        at = next;
        done += 1;
    }
    (at, done)
}

impl AhsareInterpreter {
    // ----- variables ---------------------------------------------------------------------

    /// A script-level name the script has bound, else the declared global of that name.
    #[cfg_attr(debug_assertions, inline)]
    #[cfg_attr(not(debug_assertions), inline(always))]
    pub(crate) fn read_global(&self, id: u32) -> Result<Value, LangError> {
        if let Some(Some(val)) = self.script.get(id as usize) {
            return Ok(copy_of(val));
        }
        self.read_declared(id)
    }

    #[inline(never)]
    fn read_declared(&self, id: u32) -> Result<Value, LangError> {
        let name = self.names.name(id);
        match self.vars.get(name) {
            Some(val) => Ok(val.clone()),
            None => Err(LangError::UnknownSymbol(name.to_string())),
        }
    }

    /// The stored value of a variable.
    #[inline]
    pub(crate) fn var_ref<'v>(&'v self, var: VarRef, slots: &'v [Value]) -> Option<&'v Value> {
        match var {
            VarRef::Local(slot) => Some(&slots[slot as usize]),
            VarRef::Global(id) => match self.script.get(id as usize) {
                Some(Some(val)) => Some(val),
                _ => self.vars.get(self.names.name(id)),
            },
            VarRef::Ovr(id) => self.ovr.as_ref()?.get(self.names.name(id)),
        }
    }

    /// The stored value of a literal, a local or a script-level name the script has bound,
    /// read where it is; `None` for every other expression.
    #[cfg_attr(debug_assertions, inline)]
    #[cfg_attr(not(debug_assertions), inline(always))]
    fn peek<'v>(&'v self, e: &'v Ex, slots: &'v [Value]) -> Option<&'v Value> {
        match e {
            Ex::Const(val) => Some(val),
            Ex::Local(slot) => Some(&slots[*slot as usize]),
            Ex::Global(id) => match self.script.get(*id as usize) {
                Some(Some(val)) => Some(val),
                _ => None,
            },
            _ => None,
        }
    }

    /// The stored value of a local or of a script-level name the script has bound.
    #[cfg_attr(debug_assertions, inline)]
    #[cfg_attr(not(debug_assertions), inline(always))]
    fn var_stored<'v>(&'v self, var: VarRef, slots: &'v [Value]) -> Option<&'v Value> {
        match var {
            VarRef::Local(slot) => Some(&slots[slot as usize]),
            VarRef::Global(id) => match self.script.get(id as usize) {
                Some(Some(val)) => Some(val),
                _ => None,
            },
            VarRef::Ovr(_) => None,
        }
    }

    /// Whether the condition `e`, a node at nesting level `nest`, holds.
    #[cfg_attr(debug_assertions, inline)]
    #[cfg_attr(not(debug_assertions), inline(always))]
    fn cond(&mut self, e: &Ex, act: &mut Act<'_>, nest: usize) -> Result<bool, LangError> {
        // A comparison of two stored Ints is answered without building its Bool. Its
        // operands stand one level below it.
        if let Ex::Bin(op, pair) = e {
            if nest + 1 < MAX_EVAL_DEPTH {
                if let (Some(Value::Int(a)), Some(Value::Int(b))) = (
                    self.peek(&pair[0], act.slots),
                    self.peek(&pair[1], act.slots),
                ) {
                    if let Some(holds) = int_cmp(*op, *a, *b) {
                        return Ok(holds);
                    }
                }
            }
        }
        truth(self.eval(e, act, nest)?)
    }

    /// A copy of a variable's value.
    pub(crate) fn read_var(&self, var: VarRef, slots: &[Value]) -> Result<Value, LangError> {
        match var {
            VarRef::Local(slot) => Ok(copy_of(&slots[slot as usize])),
            VarRef::Global(id) => self.read_global(id),
            VarRef::Ovr(_) => self
                .var_ref(var, slots)
                .cloned()
                .ok_or_else(|| self.unknown(var)),
        }
    }

    #[cold]
    #[inline(never)]
    pub(crate) fn unknown(&self, var: VarRef) -> LangError {
        match var {
            VarRef::Global(id) | VarRef::Ovr(id) => {
                LangError::UnknownSymbol(self.names.name(id).to_string())
            }
            VarRef::Local(_) => LangError::UnknownSymbol("<local>".into()),
        }
    }

    /// Where a store into a script-level name or declared global goes.
    #[inline]
    pub(crate) fn global_mut(&mut self, id: u32) -> Result<&mut Value, LangError> {
        let Self {
            script,
            vars,
            names,
            ..
        } = self;
        match script.get_mut(id as usize) {
            Some(Some(slot)) => Ok(slot),
            _ => {
                let name = names.name(id);
                vars.get_mut(name)
                    .ok_or_else(|| LangError::UnknownSymbol(name.to_string()))
            }
        }
    }

    /// Runs `f` on the place `steps` lead to from `root`.
    pub(crate) fn mutate_place<F, R>(
        &mut self,
        root: VarRef,
        steps: &[PlaceStep<'_>],
        act: &mut Act<'_>,
        insert_last_map_key: bool,
        f: F,
    ) -> Result<R, LangError>
    where
        F: FnOnce(&mut Value) -> Result<R, LangError>,
    {
        let curr = match root {
            VarRef::Local(slot) => &mut act.slots[slot as usize],
            VarRef::Global(id) | VarRef::Ovr(id) => self.global_mut(id)?,
        };
        with_place(curr, steps, insert_last_map_key, f)
    }

    /// Evaluates the index expressions of a place, in order.
    fn place_steps<'p>(
        &mut self,
        place: &'p Place,
        extra: usize,
        act: &mut Act<'_>,
        n1: usize,
    ) -> Result<Vec<PlaceStep<'p>>, LangError> {
        let mut steps = Vec::with_capacity(place.steps.len() + extra);
        for step in place.steps.iter() {
            steps.push(match step {
                StepEx::Index(index) => PlaceStep::Index(self.eval(index, act, n1)?),
                StepEx::Field(field) => PlaceStep::Field(field),
            });
        }
        Ok(steps)
    }

    // ----- statements --------------------------------------------------------------------

    /// Runs statements at nesting level `nest`. The flow says how they ended; only the
    /// expression that ends a body gives a value.
    #[cfg_attr(debug_assertions, inline)]
    #[cfg_attr(not(debug_assertions), inline(always))]
    pub(crate) fn exec_stmts(
        &mut self,
        stmts: &[St],
        act: &mut Act<'_>,
        nest: usize,
    ) -> Result<Flow, LangError> {
        for st in stmts {
            match self.exec_stmt(st, act, nest) {
                Ok(Flow::Go) => {}
                Ok(flow) => return Ok(flow),
                Err(e) => {
                    // The innermost statement is the first to see the error.
                    self.note_stmt(st.line, act);
                    return Err(e);
                }
            }
        }
        Ok(Flow::Go)
    }

    #[cfg_attr(debug_assertions, inline)]
    #[cfg_attr(not(debug_assertions), inline(always))]
    fn exec_block(
        &mut self,
        block: &Block,
        act: &mut Act<'_>,
        nest: usize,
    ) -> Result<Flow, LangError> {
        let flow = self.exec_stmts(&block.stmts, act, nest)?;
        clear(act.slots, block.lo, block.hi);
        Ok(flow)
    }

    pub(crate) fn exec_stmt(
        &mut self,
        st: &St,
        act: &mut Act<'_>,
        nest: usize,
    ) -> Result<Flow, LangError> {
        if nest >= MAX_EVAL_DEPTH {
            return Err(nesting_error());
        }
        check_stack!(self);
        let n1 = nest + 1;
        match &st.kind {
            StKind::Set(slot, value) => {
                let val = self.eval_quick(value, act, n1)?;
                put(&mut act.slots[*slot as usize], val);
                Ok(Flow::Go)
            }
            StKind::AddLocal(slot, value) => {
                let rhs = self.eval(value, act, n1)?;
                add_to(&mut act.slots[*slot as usize], rhs)?;
                Ok(Flow::Go)
            }
            StKind::OpLocal(slot, op, value) => {
                let rhs = self.eval(value, act, n1)?;
                op_to(&mut act.slots[*slot as usize], *op, rhs)?;
                Ok(Flow::Go)
            }
            StKind::If(cond, then_body, else_body) => {
                let c = self.cond(cond, act, n1)?;
                self.exec_block(if c { then_body } else { else_body }, act, n1)
            }
            StKind::Expr(expr) => {
                self.eval(expr, act, n1)?;
                Ok(Flow::Go)
            }
            StKind::ExprTail(expr) => Ok(Flow::Val(self.eval_quick(expr, act, n1)?)),
            StKind::Return(value) => Ok(Flow::Ret(match value {
                Some(expr) => self.eval_quick(expr, act, n1)?,
                None => Value::Unit,
            })),
            StKind::Break => Ok(Flow::Break),
            StKind::Continue => Ok(Flow::Next),
            StKind::While(cond, body) => self.exec_while(cond, body, act, n1),
            StKind::ForRange(f) => self.exec_for_range(f, act, n1),
            StKind::ForIn(f) => self.exec_for_in(f, act, n1),
            StKind::IndexSet(s) => self.exec_index_set(s, act, n1),
            StKind::FieldSet(s) => self.exec_field_set(s, act, n1),
            StKind::Try(t) => self.exec_try(t, act, n1),
            StKind::Raise(value) => {
                let val = self.eval(value, act, n1)?;
                Err(LangError::Raised(format!("{val}")))
            }
            StKind::LentStore(s) => self.exec_lent_store(s, act, n1),
            StKind::LetScript(id, value) => {
                let val = self.eval_quick(value, act, n1)?;
                if let Some(slot) = self.script.get_mut(*id as usize) {
                    *slot = Some(val);
                }
                Ok(Flow::Go)
            }
            StKind::AssignGlobal(id, value) => {
                let val = self.eval_quick(value, act, n1)?;
                *self.global_mut(*id)? = val;
                Ok(Flow::Go)
            }
            StKind::AddGlobal(a) => {
                // An Int that is a stored name or a literal, added to an Int the script holds.
                if n1 < MAX_EVAL_DEPTH {
                    if let Some(Value::Int(b)) = self.peek(&a.rhs, act.slots) {
                        let b = *b;
                        if let Some(Some(Value::Int(x))) = self.script.get_mut(a.id as usize) {
                            if let Some(sum) = x.checked_add(b) {
                                *x = sum;
                                return Ok(Flow::Go);
                            }
                        }
                    }
                }
                self.exec_add_global(a, act, n1)
            }
            StKind::OpGlobal(id, op, value) => {
                let rhs = self.eval(value, act, n1)?;
                op_to(self.global_mut(*id)?, *op, rhs)?;
                Ok(Flow::Go)
            }
        }
    }

    #[inline(never)]
    fn exec_add_global(
        &mut self,
        a: &AddGlobal,
        act: &mut Act<'_>,
        n1: usize,
    ) -> Result<Flow, LangError> {
        if let Some(general) = &a.general {
            // `name = name + more` on a name that does not exist fails as the plain
            // assignment does: while the right-hand side is read.
            if self.global_mut(a.id).is_err() {
                let val = self.eval(general, act, n1)?;
                *self.global_mut(a.id)? = val;
                return Ok(Flow::Go);
            }
        }
        let rhs = self.eval(&a.rhs, act, n1)?;
        add_to(self.global_mut(a.id)?, rhs)?;
        Ok(Flow::Go)
    }

    /// A store into a lent parameter: the caller keeps the value the parameter held before
    /// the function first gave it one of its own.
    #[inline(never)]
    fn exec_lent_store(
        &mut self,
        s: &LentStore,
        act: &mut Act<'_>,
        n1: usize,
    ) -> Result<Flow, LangError> {
        let val = self.eval(&s.value, act, n1)?;
        if !matches!(act.slots[s.flag as usize], Value::Bool(true)) {
            act.slots[s.kept as usize] = act.slots[s.slot as usize].clone();
            act.slots[s.flag as usize] = Value::Bool(true);
        }
        let slot = &mut act.slots[s.slot as usize];
        match s.mode {
            StoreMode::Set => *slot = val,
            StoreMode::Add => add_to(slot, val)?,
            StoreMode::Op(op) => op_to(slot, op, val)?,
        }
        Ok(Flow::Go)
    }

    #[inline(never)]
    fn exec_index_set(
        &mut self,
        s: &IndexSet,
        act: &mut Act<'_>,
        n1: usize,
    ) -> Result<Flow, LangError> {
        let rhs = self.eval(&s.value, act, n1)?;
        let idx_val = self.eval(&s.index, act, n1)?;
        let op = s.op;
        let insert_if_missing = op.is_none();
        let root = s.place.root.ok_or_else(not_a_place)?;
        if s.place.steps.is_empty() {
            self.index_store(root, op, rhs, idx_val, act)?;
            return Ok(Flow::Go);
        }
        let mut steps = self.place_steps(&s.place, 1, act, n1)?;
        steps.push(PlaceStep::Index(idx_val));
        self.mutate_place(root, &steps, act, insert_if_missing, |slot| {
            store_in_slot(slot, op, rhs)
        })?;
        Ok(Flow::Go)
    }

    /// `name[index] = value`, or `name[index] op= value` when `op` is given.
    pub(crate) fn index_store(
        &mut self,
        root: VarRef,
        op: Option<crate::ast::CompoundOp>,
        rhs: Value,
        idx_val: Value,
        act: &mut Act<'_>,
    ) -> Result<(), LangError> {
        let insert_if_missing = op.is_none();
        {
            if op.is_none() {
                // `name[index] = value` on a list, at a position inside it.
                let target = match root {
                    VarRef::Local(slot) => Some(&mut act.slots[slot as usize]),
                    VarRef::Global(id) => match self.script.get_mut(id as usize) {
                        Some(Some(val)) => Some(val),
                        _ => None,
                    },
                    VarRef::Ovr(_) => None,
                };
                match (target, &idx_val) {
                    (Some(Value::List(items)), Value::Int(i)) => {
                        if let Ok(i) = usize::try_from(*i) {
                            if i < items.len() {
                                items.items_mut().set(i, rhs);
                                // An Int owns nothing.
                                std::mem::forget(idx_val);
                                return Ok(());
                            }
                        }
                    }
                    (Some(Value::Map(map)), Value::Str(k))
                        if !k.starts_with(crate::map_keys::MARK) =>
                    {
                        // A key the map has keeps its place; a new one is added.
                        let Value::Str(key) = idx_val else {
                            unreachable!("matched as a String");
                        };
                        let map = crate::value::to_change(map);
                        match map.get_mut(key.as_str()) {
                            Some(slot) => *slot = rhs,
                            None => {
                                map.insert(key, rhs);
                            }
                        }
                        return Ok(());
                    }
                    _ => {}
                }
            }
            // `name[index] = value`: the one step needs no list of its own.
            let steps = [PlaceStep::Index(idx_val)];
            self.mutate_place(root, &steps, act, insert_if_missing, |slot| {
                store_in_slot(slot, op, rhs)
            })
        }
    }

    #[inline(never)]
    fn exec_field_set(
        &mut self,
        s: &FieldSet,
        act: &mut Act<'_>,
        n1: usize,
    ) -> Result<Flow, LangError> {
        let rhs = self.eval(&s.value, act, n1)?;
        let op = s.op;
        let root = s.place.root.ok_or_else(not_a_place)?;
        if s.place.steps.is_empty() {
            let steps = [PlaceStep::Field(&s.field)];
            self.mutate_place(root, &steps, act, false, |slot| {
                store_in_slot(slot, op, rhs)
            })?;
            return Ok(Flow::Go);
        }
        let mut steps = self.place_steps(&s.place, 1, act, n1)?;
        steps.push(PlaceStep::Field(&s.field));
        self.mutate_place(root, &steps, act, false, |slot| {
            store_in_slot(slot, op, rhs)
        })?;
        Ok(Flow::Go)
    }

    #[inline(never)]
    fn exec_try(&mut self, t: &TrySt, act: &mut Act<'_>, n1: usize) -> Result<Flow, LangError> {
        let res = self.exec_stmts(&t.body.stmts, act, n1);
        // Whatever the block and the blocks inside it bound is gone, however it ended.
        clear(act.slots, t.body.lo, t.body_hi);
        let err = match res {
            Ok(flow) => return Ok(flow),
            Err(err) => err,
        };
        let message = match catchable_message(&err) {
            Some(m) if !t.recover_only || err.is_recoverable() => m,
            _ => return Err(err),
        };
        crate::fault::caught(&err, t.recover_only);
        crate::error::clear_fault();
        // Output printed by the failed block before the error stays, as in Python.
        if let Some(slot) = t.err {
            act.slots[slot as usize] = Value::Str(crate::Text::from(message));
        }
        let res = self.exec_stmts(&t.handler.stmts, act, n1);
        clear(act.slots, t.handler.lo, t.handler.hi);
        res
    }

    #[inline(never)]
    fn exec_while(
        &mut self,
        cond: &Ex,
        body: &Block,
        act: &mut Act<'_>,
        n1: usize,
    ) -> Result<Flow, LangError> {
        let mut iterations = 0usize;
        loop {
            if !self.cond(cond, act, n1)? {
                break;
            }
            // Like `for`: the body runs at most MAX_LOOP_ITERATIONS times, and only a pass
            // beyond that fails.
            if iterations >= MAX_LOOP_ITERATIONS {
                return Err(loop_limit());
            }
            iterations += 1;
            let flow = self.exec_stmts(&body.stmts, act, n1)?;
            clear(act.slots, body.lo, body.hi);
            match flow {
                Flow::Ret(v) => return Ok(Flow::Ret(v)),
                Flow::Break => break,
                Flow::Go | Flow::Val(_) | Flow::Next => {}
            }
        }
        Ok(Flow::Go)
    }

    #[inline(never)]
    fn exec_for_range(
        &mut self,
        f: &ForRange,
        act: &mut Act<'_>,
        n1: usize,
    ) -> Result<Flow, LangError> {
        let start = extract_range_bound(&self.eval(&f.start, act, n1)?)?;
        let end = extract_range_bound(&self.eval(&f.end, act, n1)?)?;
        let mut curr = start;
        let mut iterations = 0usize;
        while curr < end {
            if iterations >= MAX_LOOP_ITERATIONS {
                return Err(loop_limit());
            }
            iterations += 1;
            put(&mut act.slots[f.var as usize], Value::Int(curr));
            let flow = self.exec_stmts(&f.body.stmts, act, n1)?;
            clear(act.slots, f.body.lo, f.body.hi);
            match flow {
                Flow::Ret(v) => return Ok(Flow::Ret(v)),
                Flow::Break => break,
                Flow::Go | Flow::Val(_) | Flow::Next => {}
            }
            curr += 1;
        }
        Ok(Flow::Go)
    }

    #[inline(never)]
    fn exec_for_in(&mut self, f: &ForIn, act: &mut Act<'_>, n1: usize) -> Result<Flow, LangError> {
        let iter_val = self.eval(&f.iter, act, n1)?;
        // A list is walked in place: the loop holds the items as they were when it started,
        // and a body that changes the list gets its own copy (so the loop still visits the
        // original items).
        let items = match iter_val {
            Value::List(items) => items,
            other => List::new(stdlib::iteration_items(other)?),
        };
        for (iterations, item) in items.iter().enumerate() {
            if iterations >= MAX_LOOP_ITERATIONS {
                return Err(loop_limit());
            }
            put(&mut act.slots[f.var as usize], item);
            let flow = self.exec_stmts(&f.body.stmts, act, n1)?;
            clear(act.slots, f.body.lo, f.body.hi);
            match flow {
                Flow::Ret(v) => return Ok(Flow::Ret(v)),
                Flow::Break => break,
                Flow::Go | Flow::Val(_) | Flow::Next => {}
            }
        }
        Ok(Flow::Go)
    }

    // ----- expressions -------------------------------------------------------------------

    /// Evaluates the node `e`, which stands at nesting level `nest`.
    #[cfg_attr(debug_assertions, inline)]
    #[cfg_attr(not(debug_assertions), inline(always))]
    pub(crate) fn eval(
        &mut self,
        e: &Ex,
        act: &mut Act<'_>,
        nest: usize,
    ) -> Result<Value, LangError> {
        if nest >= MAX_EVAL_DEPTH {
            return Err(nesting_error());
        }
        // A literal or a name is read on the spot and needs no stack check of its own.
        match e {
            Ex::Const(val) => return Ok(copy_of(val)),
            Ex::Local(slot) => return Ok(copy_of(&act.slots[*slot as usize])),
            Ex::Global(id) => return self.read_global(*id),
            // The called function's statements check the native stack themselves.
            Ex::CallFn(c) => return self.call_fn(c, act, nest + 1),
            _ => {}
        }
        self.eval_node(e, act, nest + 1)
    }

    /// [`Self::eval`] with one more case answered on the spot: an operation on two Ints that
    /// are stored names or literals.
    #[cfg_attr(debug_assertions, inline)]
    #[cfg_attr(not(debug_assertions), inline(always))]
    fn eval_quick(&mut self, e: &Ex, act: &mut Act<'_>, nest: usize) -> Result<Value, LangError> {
        if let Ex::Bin(op, pair) = e {
            // The operands stand one level below the operation.
            if nest + 1 < MAX_EVAL_DEPTH {
                if let (Some(Value::Int(a)), Some(Value::Int(b))) = (
                    self.peek(&pair[0], act.slots),
                    self.peek(&pair[1], act.slots),
                ) {
                    if let Some(val) = int_op(*op, *a, *b) {
                        return Ok(val);
                    }
                }
            }
        }
        self.eval(e, act, nest)
    }

    /// Evaluates a node whose parts stand at nesting level `n1`.
    #[inline(never)]
    fn eval_node(&mut self, e: &Ex, act: &mut Act<'_>, n1: usize) -> Result<Value, LangError> {
        check_stack!(self);
        match e {
            Ex::Bin(op, pair) => {
                // Two Ints that are stored names or literals are read where they are. Both
                // operands stand at level `n1`, so the limit on nesting is asked first.
                if n1 < MAX_EVAL_DEPTH {
                    if let (Some(Value::Int(a)), Some(Value::Int(b))) = (
                        self.peek(&pair[0], act.slots),
                        self.peek(&pair[1], act.slots),
                    ) {
                        if let Some(val) = int_op(*op, *a, *b) {
                            return Ok(val);
                        }
                    }
                }
                // `((a % k) + k) % k` and `(a - that) / k`, as the instruction list reads
                // them: one step each.
                if *op == BinOp::Div {
                    if let Some((inner, k)) = crate::vm::floored_div(pair) {
                        let l = self.eval(inner, act, n1)?;
                        if let Value::Int(a) = l {
                            return Ok(Value::Int(a.div_euclid(i64::from(k))));
                        }
                        return crate::vm::floored_div_general(l, i64::from(k));
                    }
                }
                if *op == BinOp::Rem {
                    if let Some((inner, k)) = crate::vm::floored_rem(pair) {
                        let l = self.eval(inner, act, n1)?;
                        if let Value::Int(a) = l {
                            return Ok(Value::Int(a.rem_euclid(i64::from(k))));
                        }
                        return crate::vm::floored_rem_general(l, i64::from(k));
                    }
                    if let Some((rem, b)) = crate::vm::floored_rem_any(pair) {
                        let r = self.eval(rem, act, n1)?;
                        let d = self.eval(b, act, n1)?;
                        if let (Value::Int(r), Value::Int(d)) = (&r, &d) {
                            let (r, d) = (*r, *d);
                            return Ok(Value::Int(if r != 0 && (r ^ d) < 0 { r + d } else { r }));
                        }
                        return crate::vm::mod_fix_general(r, d);
                    }
                }
                let l = self.eval(&pair[0], act, n1)?;
                let r = self.eval(&pair[1], act, n1)?;
                if let (Value::Int(a), Value::Int(b)) = (&l, &r) {
                    if let Some(val) = int_op(*op, *a, *b) {
                        // Two numbers own nothing.
                        std::mem::forget(l);
                        std::mem::forget(r);
                        return Ok(val);
                    }
                }
                match number_op(*op, &l, &r) {
                    Some(val) => {
                        std::mem::forget(l);
                        std::mem::forget(r);
                        Ok(val)
                    }
                    None => bin_general(*op, l, r),
                }
            }
            Ex::CallFn(c) => self.call_fn(c, act, n1),
            Ex::IndexVar(var, index) => {
                // `name[index]` reads the element where it is stored: evaluating the index
                // calls nothing, so it cannot change `name`.
                if n1 < MAX_EVAL_DEPTH {
                    // An element of a list at a position a stored name or literal gives.
                    match (
                        self.var_stored(*var, act.slots),
                        self.peek(index, act.slots),
                    ) {
                        (Some(Value::List(items)), Some(Value::Int(i))) => {
                            if let Some(item) = usize::try_from(*i).ok().and_then(|i| items.get(i))
                            {
                                return Ok(item);
                            }
                        }
                        (Some(Value::Map(map)), Some(Value::Str(key)))
                            if !key.starts_with(crate::map_keys::MARK) =>
                        {
                            if let Some(item) = map.get(key.as_str()) {
                                return Ok(copy_of(item));
                            }
                        }
                        _ => {}
                    }
                }
                if let VarRef::Local(slot) = *var {
                    let idx = self.eval(index, act, n1)?;
                    return eval_index(&act.slots[slot as usize], idx);
                }
                self.index_named(*var, index, act, n1)
            }
            Ex::FieldVar(var, field) => {
                // `name.field` is read where `name` is stored. The name itself is a node one
                // level down, so the limit on nesting is asked first.
                if n1 >= MAX_EVAL_DEPTH {
                    return Err(nesting_error());
                }
                match self.var_ref(*var, act.slots) {
                    Some(target) => field_of(target, field),
                    None => Err(self.unknown(*var)),
                }
            }
            Ex::And(pair) => {
                if !truth(self.eval(&pair[0], act, n1)?)? {
                    return Ok(Value::Bool(false));
                }
                Ok(Value::Bool(truth(self.eval(&pair[1], act, n1)?)?))
            }
            Ex::Or(pair) => {
                if truth(self.eval(&pair[0], act, n1)?)? {
                    return Ok(Value::Bool(true));
                }
                Ok(Value::Bool(truth(self.eval(&pair[1], act, n1)?)?))
            }
            Ex::Neg(inner) => eval_neg(self.eval(inner, act, n1)?),
            Ex::Not(inner) => eval_not(self.eval(inner, act, n1)?),
            Ex::Cond(parts) => {
                let chosen = if truth(self.eval(&parts[0], act, n1)?)? {
                    &parts[1]
                } else {
                    &parts[2]
                };
                self.eval(chosen, act, n1)
            }
            Ex::Index(pair) => {
                let target = self.eval(&pair[0], act, n1)?;
                let idx = self.eval(&pair[1], act, n1)?;
                eval_index(&target, idx)
            }
            Ex::Field(target, field) => {
                let target = self.eval(target, act, n1)?;
                field_of(&target, field)
            }
            Ex::Const(val) => Ok(copy_of(val)),
            Ex::Local(slot) => Ok(copy_of(&act.slots[*slot as usize])),
            Ex::Global(id) => self.read_global(*id),
            Ex::Ovr(_) | Ex::Unknown(_) => self.eval_rare_name(e, act),
            Ex::Interp(parts) => self.eval_interp(parts, act, n1),
            Ex::Secret(inner) => self.eval_secret(inner, act, n1),
            Ex::Print(args) => self.eval_print(args, act, n1),
            Ex::List(items) => self.eval_list(items, act, n1, false),
            Ex::Tuple(items) => self.eval_list(items, act, n1, true),
            Ex::Comp(c) => self.eval_comp(c, act, n1),
            Ex::Map(entries) => self.eval_map(entries, act, n1),
            Ex::Range(pair) => self.eval_range(pair, act, n1),
            Ex::Method(m) => self.eval_method(m, act, n1),
            Ex::MutMethod(m) => self.eval_mut_method(m, act, n1),
            Ex::Model(m) => self.eval_model(m, act, n1),
            Ex::Len(var, general) => self.eval_len(*var, general, act, n1),
            Ex::CallLend(c) => self.call_lend(c, act, n1),
            Ex::CallAny(c) => self.call_any(c, act, n1),
        }
    }

    #[inline(never)]
    fn eval_rare_name(&mut self, e: &Ex, act: &mut Act<'_>) -> Result<Value, LangError> {
        match e {
            Ex::Ovr(id) => self.read_var(VarRef::Ovr(*id), act.slots),
            Ex::Unknown(name) => Err(LangError::UnknownSymbol(name.to_string())),
            _ => Ok(Value::Unit),
        }
    }

    /// `name[index]` on a name outside the frame, which may not exist.
    #[inline(never)]
    fn index_named(
        &mut self,
        var: VarRef,
        index: &Ex,
        act: &mut Act<'_>,
        n1: usize,
    ) -> Result<Value, LangError> {
        if self.var_ref(var, act.slots).is_none() {
            // The missing name is a node one level down: there the limit comes first.
            return Err(if n1 >= MAX_EVAL_DEPTH {
                nesting_error()
            } else {
                self.unknown(var)
            });
        }
        let idx = self.eval(index, act, n1)?;
        match self.var_ref(var, act.slots) {
            Some(target) => eval_index(target, idx),
            None => Err(self.unknown(var)),
        }
    }

    #[inline(never)]
    fn eval_interp(
        &mut self,
        parts: &[IPart],
        act: &mut Act<'_>,
        n1: usize,
    ) -> Result<Value, LangError> {
        let mut out = String::new();
        for part in parts {
            match part {
                IPart::Lit(s) => out.push_str(s),
                IPart::Ex(inner) => {
                    let val = self.eval(inner, act, n1)?;
                    match &val {
                        // Written straight into the text, as `Display` writes them.
                        Value::Int(n) => {
                            use std::fmt::Write;
                            let _ = write!(out, "{n}");
                        }
                        Value::Str(s) => out.push_str(s),
                        _ => out.push_str(&val.to_observable_string("string interpolation")?),
                    }
                }
            }
        }
        Ok(Value::Str(crate::Text::from(out)))
    }

    #[inline(never)]
    fn eval_secret(
        &mut self,
        inner: &Ex,
        act: &mut Act<'_>,
        n1: usize,
    ) -> Result<Value, LangError> {
        let inner = self.eval(inner, act, n1)?;
        self.secrets_seen = true;
        if inner.is_secret() {
            Ok(inner)
        } else {
            crate::value::note_secret(true);
            Ok(Value::Secret(Box::new(inner)))
        }
    }

    #[inline(never)]
    fn eval_print(
        &mut self,
        args: &[Ex],
        act: &mut Act<'_>,
        n1: usize,
    ) -> Result<Value, LangError> {
        let mut rendered = Vec::with_capacity(args.len());
        for arg in args {
            let val = self.eval(arg, act, n1)?;
            rendered.push(val.to_observable_string("print")?);
        }
        let line = rendered.join(" ");
        // A line left open by `print(.., end="")` or `sys.stdout.write` is ended by this one.
        if !(crate::pyrt::line_open() && crate::pyrt::close_line(&mut self.logs, &line)) {
            self.logs.push(line);
        }
        Ok(Value::Unit)
    }

    #[inline(never)]
    fn eval_list(
        &mut self,
        items: &[Ex],
        act: &mut Act<'_>,
        n1: usize,
        tuple: bool,
    ) -> Result<Value, LangError> {
        let mut out = crate::list::Builder::new(items.len());
        for item in items {
            out.push(self.eval(item, act, n1)?);
        }
        Ok(Value::List(out.finish().into_tuple(tuple)))
    }

    #[inline(never)]
    fn eval_comp(&mut self, c: &CompEx, act: &mut Act<'_>, n1: usize) -> Result<Value, LangError> {
        // The numbers of a range are counted, not built into a list first.
        let (count, elements) = if let Ex::Range(pair) = &c.iter {
            if n1 >= MAX_EVAL_DEPTH {
                return Err(nesting_error());
            }
            let (s, e) = self.range_bounds(pair, act, n1 + 1)?;
            // Checked against the limit on built lists: the difference fits.
            let count = if e > s { (e - s) as usize } else { 0 };
            (count, CompSource::Range(s..e))
        } else {
            let items = match self.eval(&c.iter, act, n1)? {
                Value::List(items) => items,
                other => List::new(stdlib::iteration_items(other)?),
            };
            (items.len(), CompSource::Items(items.into_iter()))
        };
        if count > MAX_LOOP_ITERATIONS {
            return Err(loop_limit());
        }
        // A literal for every element needs the count alone: reading a literal cannot fail
        // below the limit on nesting, and the places are empty after the last element.
        if let (Ex::Const(item), None, [_]) = (&c.item, &c.cond, c.vars.as_ref()) {
            if n1 < MAX_EVAL_DEPTH {
                if count != 0 {
                    clear(act.slots, c.lo, c.hi);
                }
                return Ok(Value::List(List::from_items(crate::list::Items::repeat(
                    item, count,
                ))));
            }
        }
        let mut out = crate::list::Builder::new(match c.cond {
            Some(_) => 0,
            None => count,
        });
        for element in elements {
            if let [var] = c.vars.as_ref() {
                put(&mut act.slots[*var as usize], element);
            } else {
                let width = Value::Int(c.vars.len() as i64);
                let unpacked = stdlib::call_function(stdlib::UNPACK_FN, &[element, width])?;
                if let Some(Value::List(values)) = unpacked {
                    for (var, value) in c.vars.iter().zip(values.into_vec()) {
                        act.slots[*var as usize] = value;
                    }
                }
            }
            let result = self.eval_comp_item(c, act, n1);
            if result.is_err() {
                // The element the error is about, before its places are emptied.
                crate::fault::keep(&c.vars, act.slots);
            }
            clear(act.slots, c.lo, c.hi);
            if let Some(value) = result? {
                out.push(value);
            }
        }
        Ok(Value::List(out.finish()))
    }

    fn eval_comp_item(
        &mut self,
        c: &CompEx,
        act: &mut Act<'_>,
        n1: usize,
    ) -> Result<Option<Value>, LangError> {
        if let Some(cond) = &c.cond {
            if !truth(self.eval(cond, act, n1)?)? {
                return Ok(None);
            }
        }
        self.eval(&c.item, act, n1).map(Some)
    }

    #[inline(never)]
    fn eval_map(
        &mut self,
        entries: &[(Ex, Ex)],
        act: &mut Act<'_>,
        n1: usize,
    ) -> Result<Value, LangError> {
        // In the order written: a program read by Python's rules walks it so.
        let mut map = crate::Dict::new();
        for (key, value) in entries {
            let key = extract_map_key(self.eval(key, act, n1)?)?;
            let value = self.eval(value, act, n1)?;
            map.insert(key, value);
        }
        Ok(Value::map(map))
    }

    #[inline(never)]
    fn eval_range(
        &mut self,
        pair: &[Ex; 2],
        act: &mut Act<'_>,
        n1: usize,
    ) -> Result<Value, LangError> {
        let (s, e) = self.range_bounds(pair, act, n1)?;
        Ok(Value::List(List::from_items(crate::list::Items::Int(
            (s..e).collect(),
        ))))
    }

    /// The two ends of the range `pair`, whose nodes stand at nesting level `n1`; a range
    /// of more numbers than a list may hold is an error.
    fn range_bounds(
        &mut self,
        pair: &[Ex; 2],
        act: &mut Act<'_>,
        n1: usize,
    ) -> Result<(i64, i64), LangError> {
        let s = extract_range_bound(&self.eval(&pair[0], act, n1)?)?;
        let e = extract_range_bound(&self.eval(&pair[1], act, n1)?)?;
        if e > s && (i128::from(e) - i128::from(s)) > stdlib::MAX_BUILT_LEN as i128 {
            return Err(LangError::RuntimeError(format!(
                "Range size exceeds limit ({})",
                stdlib::MAX_BUILT_LEN
            )));
        }
        Ok((s, e))
    }

    #[inline(never)]
    fn eval_method(
        &mut self,
        m: &MethodEx,
        act: &mut Act<'_>,
        n1: usize,
    ) -> Result<Value, LangError> {
        // A stored target, with no argument or one that is stored too, is read where it is:
        // nothing is copied for the call. Reading a stored value changes nothing, so the
        // order the two are read in cannot be told apart.
        if n1 < MAX_EVAL_DEPTH {
            if let Some(target) = self.peek(&m.target, act.slots) {
                match &*m.args {
                    [] => return eval_method_call(target, &m.method, &[]),
                    [arg] => {
                        if let Some(arg) = self.peek(arg, act.slots) {
                            return eval_method_call(target, &m.method, std::slice::from_ref(arg));
                        }
                    }
                    // `text[a..b]` is `text.slice(a, b)`: with stored arguments the text is
                    // read in place too, not copied for every slice.
                    many if many.len() <= 4 => {
                        let mut args = [Value::Unit, Value::Unit, Value::Unit, Value::Unit];
                        let mut all = true;
                        for (slot, arg) in args.iter_mut().zip(many.iter()) {
                            match self.peek(arg, act.slots) {
                                Some(val) => *slot = val.clone(),
                                None => {
                                    all = false;
                                    break;
                                }
                            }
                        }
                        if all {
                            return eval_method_call(target, &m.method, &args[..many.len()]);
                        }
                    }
                    _ => {}
                }
            }
        }
        let target = self.eval(&m.target, act, n1)?;
        let mut args = Vec::with_capacity(m.args.len());
        for arg in m.args.iter() {
            args.push(self.eval(arg, act, n1)?);
        }
        eval_method_call(&target, &m.method, &args)
    }

    #[inline(never)]
    fn eval_mut_method(
        &mut self,
        m: &MutMethodEx,
        act: &mut Act<'_>,
        n1: usize,
    ) -> Result<Value, LangError> {
        let mut args = Vec::with_capacity(m.args.len());
        for arg in m.args.iter() {
            args.push(self.eval(arg, act, n1)?);
        }
        if let Some(place) = &m.place {
            let root = place.root.ok_or_else(not_a_place)?;
            let steps = self.place_steps(place, 0, act, n1)?;
            return self.mutate_place(root, &steps, act, false, |slot| {
                stdlib::mutate_list(slot, &m.method, args)
            });
        }
        // A temporary (`sorted(xs).pop()`): apply the method to a copy and return its result.
        let Some(temp) = &m.temp else {
            return Err(not_a_place());
        };
        let mut temp = self.eval(temp, act, n1)?;
        stdlib::mutate_list(&mut temp, &m.method, args)
    }

    /// `len(name)` on a stored collection or String: no copy of the value, and no search for
    /// secrets inside it while none exists.
    #[inline(never)]
    fn eval_len(
        &mut self,
        var: VarRef,
        general: &CallAny,
        act: &mut Act<'_>,
        n1: usize,
    ) -> Result<Value, LangError> {
        if !self.secrets_seen {
            match self.var_ref(var, act.slots) {
                Some(Value::List(items)) => return Ok(Value::Int(items.len() as i64)),
                Some(Value::Map(map)) => return Ok(Value::Int(map.len() as i64)),
                Some(Value::Str(s)) => return Ok(Value::Int(s.char_len() as i64)),
                _ => {}
            }
        }
        self.call_any(general, act, n1)
    }

    /// Builds a record: the fields given, the rest from their defaults.
    #[inline(never)]
    fn eval_model(
        &mut self,
        m: &ModelEx,
        act: &mut Act<'_>,
        n1: usize,
    ) -> Result<Value, LangError> {
        let code = act.code;
        let model = &code.models[m.model as usize];
        let name = model.name.as_str();
        if let Some(given) = m.argc {
            crate::checker::check_positional_count(name, model.fields.len(), given)?;
        }
        let mut provided: Vec<Option<Value>> = Vec::new();
        provided.resize_with(model.fields.len(), || None);
        for (prov, value) in m.provided.iter() {
            match prov {
                Prov::At(pos) => provided[*pos as usize] = Some(self.eval(value, act, n1)?),
                Prov::Unknown(field) => {
                    return Err(LangError::RuntimeError(format!(
                        "Unknown field `{field}` on model `{name}`"
                    )))
                }
                Prov::Duplicate(field) => {
                    return Err(LangError::RuntimeError(format!(
                        "Duplicate field `{field}` in `{name}` instantiation"
                    )))
                }
            }
        }
        for (at, field) in model.fields.iter().enumerate() {
            if provided[at].is_some() {
                continue;
            }
            let default = if m.ovr {
                &field.default_ovr
            } else {
                &field.default
            };
            let Some(default) = default else {
                return Err(LangError::RuntimeError(format!(
                    "Missing required field `{}` for model `{name}`",
                    field.name
                )));
            };
            // Defaults are pure, and see no name of the code that builds the record.
            provided[at] = Some(self.eval_in_frame(default, &code.model_default, act, n1)?);
        }
        // The values in the order of the field names.
        let values: Arc<[Value]> = model
            .order
            .iter()
            .map(|at| provided[*at as usize].take().unwrap_or(Value::Unit))
            .collect();
        Ok(Value::Model(Record::from_parts(model.shape, values)))
    }

    /// Evaluates an expression that has a frame of its own, on top of the running frame.
    pub(crate) fn eval_in_frame(
        &mut self,
        unit: &ExUnit,
        info: &UnitInfo,
        act: &mut Act<'_>,
        nest: usize,
    ) -> Result<Value, LangError> {
        let (code, depth, base) = (act.code, act.depth, act.top);
        if act.slots.len() - base < unit.nslots {
            let mut piece = vec![Value::Unit; unit.nslots + FAR_SLOTS];
            let mut sub = Act {
                slots: &mut piece,
                top: unit.nslots,
                code,
                info,
                depth,
            };
            return self.eval(&unit.ex, &mut sub, nest);
        }
        let mut sub = Act {
            slots: &mut act.slots[base..],
            top: unit.nslots,
            code,
            info,
            depth,
        };
        let res = self.eval(&unit.ex, &mut sub, nest);
        clear(&mut act.slots[base..], 0, unit.nslots as Slot);
        res
    }

    // ----- calls -------------------------------------------------------------------------

    /// Calls a program function that needs no check but the call depth. The arguments are
    /// evaluated into the new frame, which starts where the running frame's values end.
    #[inline(never)]
    fn call_fn(&mut self, c: &CallFn, act: &mut Act<'_>, n1: usize) -> Result<Value, LangError> {
        let code = act.code;
        let fc = &code.fns[c.f as usize];
        let base = act.top;
        if self.trace_events.is_some() || act.slots.len() - base < fc.nslots {
            return self.call_fn_slow(c, act, n1);
        }
        for (i, arg) in c.args.iter().enumerate() {
            match self.eval_quick(arg, act, n1) {
                Ok(val) => {
                    put(&mut act.slots[base + i], val);
                    // A call inside a later argument builds its frame above this one.
                    act.top = base + i + 1;
                }
                Err(e) => {
                    clear(&mut act.slots[base..], 0, i as Slot);
                    act.top = base;
                    return Err(e);
                }
            }
        }
        let depth = act.depth + 1;
        let res = if depth >= MAX_CALL_DEPTH {
            Err(depth_error(&fc.name))
        } else {
            let mut callee = Act {
                slots: &mut act.slots[base..],
                top: fc.nslots,
                code,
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
        act.top = base;
        res
    }

    /// Runs the body of `fc` in the frame `callee` holds: as an instruction list when the
    /// body has one and nothing stands in its way, else statement by statement. The
    /// instruction list asks no question about nesting, so it runs only where no node it
    /// covers can reach the limit; it needs room for its working values after the frame;
    /// and traced calls go the long way.
    #[cfg_attr(debug_assertions, inline)]
    #[cfg_attr(not(debug_assertions), inline(always))]
    pub(crate) fn run_body(
        &mut self,
        fc: &FnCode,
        callee: &mut Act<'_>,
        nest: usize,
    ) -> Result<Flow, LangError> {
        if let Some(vc) = &fc.vm {
            if self.trace_events.is_none()
                && nest + vc.dmax < MAX_EVAL_DEPTH
                && callee.slots.len() >= vc.frame
            {
                return self.vm_run(vc, callee, nest);
            }
        }
        self.exec_stmts(&fc.body, callee, nest)
    }

    /// [`Self::call_fn`] when calls are traced or the value stack is full.
    #[cold]
    #[inline(never)]
    fn call_fn_slow(
        &mut self,
        c: &CallFn,
        act: &mut Act<'_>,
        n1: usize,
    ) -> Result<Value, LangError> {
        let fc = &act.code.fns[c.f as usize];
        let mut args = Vec::with_capacity(c.args.len());
        for arg in c.args.iter() {
            args.push(self.eval(arg, act, n1)?);
        }
        self.run_fn(fc, &mut args, act.depth + 1, act, n1)
    }

    /// A call of a built-in or library function, of a name that stands for nothing, or of a
    /// program function whose call needs a check.
    #[inline(never)]
    fn call_any(&mut self, c: &CallAny, act: &mut Act<'_>, n1: usize) -> Result<Value, LangError> {
        let mut args = ArgBuf::for_len(c.args.len());
        for arg in c.args.iter() {
            args.push(self.eval(arg, act, n1)?);
        }
        let args = args.as_mut_slice();
        let Some(f) = c.f else {
            if &*c.name == crate::par::PAR_MAP {
                return self.par_map(args, (act.depth, n1), false);
            }
            if &*c.name == crate::par::PAR_PRE {
                return self.par_pre(args, (act.depth, n1));
            }
            if &*c.name == crate::par::PAR_FORK {
                return self.par_fork(args, (act.depth, n1));
            }
            if &*c.name == crate::par::PAR_FORK_TRY {
                return Ok(self.par_fork_try((act.depth, n1)));
            }
            if &*c.name == crate::par::PAR_OK {
                return Ok(crate::interpreter::par_ok(args));
            }
            if &*c.name == crate::par::PAR_INTS {
                return Ok(Value::Bool(args.iter().all(|a| matches!(a, Value::Int(_)))));
            }
            if let Some(res) = self.try_eval_builtin(&c.name, args, act.info)? {
                return Ok(res);
            }
            if act.depth + 1 >= MAX_CALL_DEPTH {
                return Err(depth_error(&c.name));
            }
            return Err(LangError::UnknownSymbol(c.name.to_string()));
        };
        if c.builtin_first {
            if let Some(res) = self.try_eval_builtin(&c.name, args, act.info)? {
                return Ok(res);
            }
        }
        let fc = &act.code.fns[f as usize];
        self.run_fn(fc, args, act.depth + 1, act, n1)
    }

    /// Runs `fc` with `args`, checked as a call is: depth, capabilities, argument count. The
    /// values move into the call; when it ends, with a value or an error, `args[i]` of every
    /// lent parameter (`effects.rs`) holds what the caller's place gets back. The body's
    /// statements stand at nesting level `nest`.
    pub(crate) fn run_fn(
        &mut self,
        fc: &FnCode,
        args: &mut [Value],
        depth: usize,
        act: &mut Act<'_>,
        nest: usize,
    ) -> Result<Value, LangError> {
        let name = &*fc.name;
        if depth >= MAX_CALL_DEPTH {
            return Err(depth_error(name));
        }
        if let Some(caller) = act.info.fn_name.as_deref() {
            let missing = fc.info.caps.missing_from(act.info.caps);
            if !missing.is_pure() {
                return Err(LangError::CapabilityViolation {
                    fn_name: caller.to_string(),
                    missing: missing.to_string(),
                });
            }
        }
        if args.len() != fc.nparams {
            return Err(LangError::RuntimeError(format!(
                "Function `{name}` expects {} argument(s), got {}",
                fc.nparams,
                args.len()
            )));
        }
        let traced = self.trace_begin(fc, args, depth);
        let (code, base) = (act.code, act.top);
        let res = if act.slots.len() - base < fc.nslots {
            let mut piece = vec![Value::Unit; fc.nslots + FAR_SLOTS];
            self.run_in(fc, &mut piece, args, depth, code, nest)
        } else {
            self.run_in(fc, &mut act.slots[base..], args, depth, code, nest)
        };
        self.trace_end(traced, &res);
        res
    }

    /// Runs the body of `fc` in a frame at the start of `area`.
    fn run_in(
        &mut self,
        fc: &FnCode,
        area: &mut [Value],
        args: &mut [Value],
        depth: usize,
        code: &Compiled,
        nest: usize,
    ) -> Result<Value, LangError> {
        for (slot, arg) in area.iter_mut().zip(args.iter_mut()) {
            *slot = std::mem::replace(arg, Value::Unit);
        }
        let mut callee = Act {
            slots: &mut *area,
            top: fc.nslots,
            code,
            info: &fc.info,
            depth,
        };
        let res = match self.run_body(fc, &mut callee, nest) {
            Ok(Flow::Ret(val) | Flow::Val(val)) => Ok(val),
            Ok(_) => Ok(Value::Unit),
            Err(e) => Err(e),
        };
        if let Some(lent) = &fc.lent {
            for param in lent.iter() {
                // The value the parameter had when it was given a new one, else its last.
                let from = match param.det {
                    Some((flag, kept)) if matches!(area[flag as usize], Value::Bool(true)) => kept,
                    _ => param.index,
                };
                args[param.index as usize] =
                    std::mem::replace(&mut area[from as usize], Value::Unit);
            }
        }
        clear(area, 0, fc.nslots as Slot);
        res
    }

    fn trace_begin(
        &mut self,
        fc: &FnCode,
        args: &[Value],
        depth: usize,
    ) -> Option<(usize, Instant)> {
        let events = self.trace_events.as_mut()?;
        if events.len() >= MAX_TRACE_EVENTS {
            return None;
        }
        let idx = events.len();
        events.push(TraceEvent {
            depth,
            fn_name: fc.name.to_string(),
            args: args.iter().map(format_trace_value).collect(),
            result: String::new(),
            elapsed_us: 0,
        });
        Some((idx, Instant::now()))
    }

    fn trace_end(&mut self, traced: Option<(usize, Instant)>, res: &Result<Value, LangError>) {
        let Some((idx, started)) = traced else { return };
        let elapsed_us = started.elapsed().as_micros() as u64;
        if let Some(event) = self.trace_events.as_mut().and_then(|ev| ev.get_mut(idx)) {
            event.elapsed_us = elapsed_us;
            event.result = match res {
                Ok(val) => format_trace_value(val),
                Err(err) => format!("error: {err}"),
            };
        }
    }

    /// Calls a function that changes values it is given (`effects.rs`): its place arguments
    /// are lent to it.
    #[inline(never)]
    fn call_lend(
        &mut self,
        c: &CallLend,
        act: &mut Act<'_>,
        n1: usize,
    ) -> Result<Value, LangError> {
        let code = act.code;
        let fc = &code.fns[c.f as usize];
        // The caller's places lent to the function, by argument position.
        let mut places: Few<LentPlace<'_>> = Few::new();
        let mut args = ArgBuf::for_len(c.args.len());
        // The last argument, when it is a place moved into the call, is not copied first:
        // nothing runs between its reading and its move.
        let mut unread = false;
        for (i, arg) in c.args.iter().enumerate() {
            let (place, root_name, moved) = match arg {
                LendArg::Value(value) => {
                    args.push(self.eval(value, act, n1)?);
                    continue;
                }
                LendArg::Place { place, name, moved } => (place, &**name, *moved),
            };
            let root = place.root.ok_or_else(not_a_place)?;
            // The index expressions of the place run once; its value is read as usual.
            let steps = match &*place.steps {
                [StepEx::Index(index)] => {
                    Steps::One([PlaceStep::Index(self.eval(index, act, n1)?)])
                }
                [StepEx::Field(field)] => Steps::One([PlaceStep::Field(field)]),
                _ => Steps::Many(self.place_steps(place, 0, act, n1)?),
            };
            let value = {
                let at = self
                    .var_ref(root, act.slots)
                    .ok_or_else(|| LangError::UnknownSymbol(root_name.to_string()))?;
                let last = moved && !c.builtin_first && i + 1 == c.args.len();
                if last && stored_place(at, &steps).1 == steps.len() {
                    unread = true;
                    Value::Unit
                } else {
                    read_place(at, &steps)?
                }
            };
            args.push(value);
            places.push((i, root, root_name, moved, steps));
        }
        self.lend_finish(
            fc,
            c.builtin_first,
            places,
            args.as_mut_slice(),
            unread,
            act,
            n1,
        )
    }

    /// A lending call of `fc` whose arguments are evaluated: the last one, still empty, is
    /// the place `root[index]`, which moves into the call.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn lend_moved_index(
        &mut self,
        fc: &FnCode,
        root: VarRef,
        root_name: &str,
        index: Value,
        args: &mut [Value],
        act: &mut Act<'_>,
        n1: usize,
    ) -> Result<Value, LangError> {
        let steps = Steps::One([PlaceStep::Index(index)]);
        let at = self
            .var_ref(root, act.slots)
            .ok_or_else(|| LangError::UnknownSymbol(root_name.to_string()))?;
        let unread = stored_place(at, &steps).1 == steps.len();
        let last = args.len() - 1;
        if !unread {
            args[last] = read_place(at, &steps)?;
        }
        let mut places: Few<LentPlace<'_>> = Few::new();
        places.push((last, root, root_name, true, steps));
        self.lend_finish(fc, false, places, args, unread, act, n1)
    }

    /// `f(.., name, ..)` where the whole name is lent and its value moves into argument
    /// `pos`, with the other arguments evaluated: the general way of `lend_moved_index`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn lend_moved_name(
        &mut self,
        fc: &FnCode,
        root: VarRef,
        root_name: &str,
        pos: usize,
        args: &mut [Value],
        act: &mut Act<'_>,
        n1: usize,
    ) -> Result<Value, LangError> {
        if self.var_ref(root, act.slots).is_none() {
            return Err(LangError::UnknownSymbol(root_name.to_string()));
        }
        let mut places: Few<LentPlace<'_>> = Few::new();
        places.push((pos, root, root_name, true, Steps::Many(Vec::new())));
        self.lend_finish(fc, false, places, args, true, act, n1)
    }

    /// The call itself, once the arguments of a lending call are evaluated: the places
    /// give their values, the function runs, the places take the values back.
    #[allow(clippy::too_many_arguments)]
    fn lend_finish(
        &mut self,
        fc: &FnCode,
        builtin_first: bool,
        places: Few<LentPlace<'_>>,
        args: &mut [Value],
        unread: bool,
        act: &mut Act<'_>,
        n1: usize,
    ) -> Result<Value, LangError> {
        let name = &*fc.name;
        if builtin_first {
            if let Some(res) = self.try_eval_builtin(name, args, act.info)? {
                return Ok(res);
            }
        }

        let mut lent: Few<(LentPlace<'_>, Option<Value>)> = Few::new();
        for place in places.into_iter() {
            let moved = place.3;
            // The function gets what the place holds now, after every argument was evaluated.
            let held = self.mutate_place(place.1, &place.4, act, false, |slot| {
                Ok(if moved {
                    std::mem::replace(slot, Value::Unit)
                } else {
                    slot.clone()
                })
            });
            // A value that is not a place of its own (a character of a String) is only given.
            match held {
                Ok(held) => {
                    let kept = (!moved).then(|| held.clone());
                    args[place.0] = held;
                    lent.push((place, kept));
                }
                Err(_) if unread && place.0 + 1 == args.len() => {
                    let at = self
                        .var_ref(place.1, act.slots)
                        .ok_or_else(|| LangError::UnknownSymbol(place.2.to_string()))?;
                    args[place.0] = read_place(at, &place.4)?;
                }
                Err(_) => {}
            }
        }
        let res = self.run_fn(fc, args, act.depth + 1, act, n1);
        for ((i, root, root_name, _, steps), kept) in lent.into_iter() {
            let back = std::mem::replace(&mut args[i], Value::Unit);
            let Some(kept) = kept else {
                // Moved in: the place gets its value back whatever happened in the call.
                let stored = self.mutate_place(root, &steps, act, false, |slot| {
                    *slot = back;
                    Ok(())
                });
                if res.is_ok() {
                    stored?;
                }
                continue;
            };
            if res.is_err() || same_collection(&back, &kept) {
                continue;
            }
            // The function changed its copy. The place takes it unless the call also changed
            // the place itself, which would lose one of the two changes without a word.
            let now = self.mutate_place(root, &steps, act, false, |slot| Ok(slot.clone()));
            if !now.is_ok_and(|now| same_collection(&now, &kept)) {
                return Err(LangError::RuntimeError(format!(
                    "`{root_name}` was changed in two ways during the call of `{name}` (through a parameter and by its own name, or through two parameters); change it in one way only"
                )));
            }
            self.mutate_place(root, &steps, act, false, |slot| {
                *slot = back;
                Ok(())
            })?;
        }
        res
    }

    // ----- views -------------------------------------------------------------------------

    pub(crate) fn render_items(
        &mut self,
        items: &[UiIr],
        act: &mut Act<'_>,
    ) -> Result<Vec<UiNode>, LangError> {
        let mut nodes = Vec::new();
        for item in items {
            match item {
                UiIr::Title(expr) => {
                    let val = self.eval(expr, act, 0)?;
                    nodes.push(UiNode::Title(val.to_observable_string("Title")?));
                }
                UiIr::Text(expr) => {
                    let val = self.eval(expr, act, 0)?;
                    nodes.push(UiNode::Text(val.to_observable_string("Text")?));
                }
                UiIr::Badge(expr) => {
                    let val = self.eval(expr, act, 0)?;
                    nodes.push(UiNode::Badge(val.to_observable_string("Badge")?));
                }
                UiIr::Button { label, action } => {
                    let val = self.eval(label, act, 0)?;
                    let label = val.to_observable_string("Button label")?;
                    let id = self.ui_actions.len();
                    self.ui_actions.push(action.clone());
                    nodes.push(UiNode::Button { id, label });
                }
                UiIr::Slider {
                    label,
                    var,
                    var_name,
                    min,
                    max,
                } => {
                    let label = self
                        .eval(label, act, 0)?
                        .to_observable_string("Slider label")?;
                    let current = match self.var_ref(*var, act.slots) {
                        Some(val) => val.as_i64()?,
                        None => return Err(LangError::UnknownSymbol(var_name.clone())),
                    };
                    let min = self.eval(min, act, 0)?.as_i64()?;
                    let max = self.eval(max, act, 0)?.as_i64()?;
                    nodes.push(UiNode::Slider {
                        var_name: var_name.clone(),
                        label,
                        current,
                        min,
                        max,
                    });
                }
                UiIr::Progress { label, value, max } => {
                    let label = self
                        .eval(label, act, 0)?
                        .to_observable_string("Progress label")?;
                    let value = self.eval(value, act, 0)?.as_f64()?;
                    let max = self.eval(max, act, 0)?.as_f64()?;
                    nodes.push(UiNode::Progress { label, value, max });
                }
                UiIr::Container { kind, children } => {
                    let rendered = self.render_items(&children.items, act)?;
                    clear(act.slots, children.lo, children.hi);
                    nodes.push(UiNode::Container {
                        kind: kind.clone(),
                        children: rendered,
                    });
                }
                UiIr::If {
                    cond,
                    then_body,
                    else_body,
                } => {
                    let branch = if truth(self.eval(cond, act, 0)?)? {
                        then_body
                    } else {
                        else_body
                    };
                    let mut rendered = self.render_items(&branch.items, act)?;
                    clear(act.slots, branch.lo, branch.hi);
                    nodes.append(&mut rendered);
                }
                UiIr::State { name, value } => {
                    if !self.vars.contains_key(name) {
                        let val = self.eval(value, act, 0)?;
                        self.vars.insert(name.clone(), val);
                    }
                }
                UiIr::Stmt(st) => {
                    let _ = self.exec_stmt(st, act, 0)?;
                }
            }
        }
        Ok(nodes)
    }

    /// Collects a view's initial state into `self.ovr`. With `use_live`, a state variable
    /// that has a live value keeps it.
    pub(crate) fn init_items(
        &mut self,
        items: &[InitIr],
        act: &mut Act<'_>,
        use_live: bool,
    ) -> Result<(), LangError> {
        for item in items {
            match item {
                InitIr::Let(slot, value) => {
                    let val = self.eval(value, act, 0)?;
                    act.slots[*slot as usize] = val;
                }
                InitIr::State { name, value } => {
                    if self.ovr.as_ref().is_some_and(|t| t.contains_key(name)) {
                        continue;
                    }
                    let live = if use_live {
                        self.vars.get(name).cloned()
                    } else {
                        None
                    };
                    let val = match live {
                        Some(val) => val,
                        None => self.eval(value, act, 0)?,
                    };
                    if let Some(target) = self.ovr.as_mut() {
                        target.insert(name.clone(), val);
                    }
                }
                InitIr::Container(block) => {
                    let res = self.init_items(&block.items, act, use_live);
                    clear(act.slots, block.lo, block.hi);
                    res?;
                }
                InitIr::If {
                    cond,
                    then_body,
                    else_body,
                } => {
                    let branch = if truth(self.eval(cond, act, 0)?)? {
                        then_body
                    } else {
                        else_body
                    };
                    let res = self.init_items(&branch.items, act, use_live);
                    clear(act.slots, branch.lo, branch.hi);
                    res?;
                }
            }
        }
        Ok(())
    }
}
