//! Lists, and how their items are kept.
//!
//! A list whose items are all Ints, all Floats or all Bools keeps only the numbers: 8 bytes
//! per Int or Float and 1 byte per Bool, where a whole [`Value`] takes 40. Every other list
//! keeps whole values. A program cannot tell the difference: the kind is chosen when a list
//! is built, an empty list takes the kind of the first item it is given, and a list that is
//! given an item of another kind turns into a list of whole values, once, and stays one.
//!
//! Code that needs the items as `Value`s where they are (a place inside the list that is
//! changed through a `&mut Value`) asks for [`List::values_mut`], which turns the list into
//! whole values first. The paths that loop programs spend their time on (reading and storing
//! an item by position, walking the list, `push`, building a list) work on the numbers.

use crate::value::{copy_of, Plain, Value};
use std::borrow::Cow;
use std::sync::Arc;

/// The items of a list, by kind. The layout is fixed (`repr(C, u8)`: the kind in the first
/// byte, the `Vec` at byte 8), because the machine code of `vmjit_cg.rs` reads the kind and
/// the items in place.
#[derive(Clone, Debug)]
#[repr(C, u8)]
pub(crate) enum Items {
    /// Whole values.
    Any(Vec<Value>) = 0,
    Int(Vec<i64>) = 1,
    Float(Vec<f64>) = 2,
    Bool(Vec<bool>) = 3,
}

/// A list: its items, shared. Cloning a list copies a pointer, and the items are copied only
/// when a shared list is changed. Programs still see value semantics.
#[derive(Clone, Debug)]
pub struct List(Arc<Block>);

/// What a list is to a program read by Python's rules.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Shape {
    #[default]
    List,
    /// A tuple (docs/DESIGN_V71.md).
    Tuple,
    /// `bytes` and `bytearray`: whole numbers from 0 to 255 (docs/DESIGN_V90.md).
    Bytes,
    ByteArray,
    /// The lines of a file opened with "rb", still to be read.
    Lines,
}

impl Shape {
    #[inline]
    pub(crate) fn is_bytes(self) -> bool {
        matches!(self, Shape::Bytes | Shape::ByteArray)
    }
}

/// What a list shares: its items first (the machine code reads them there), and what it
/// is by Python's rules.
#[derive(Clone, Debug)]
#[repr(C)]
pub(crate) struct Block {
    items: Items,
    shape: Shape,
}

fn block(items: Items) -> Arc<Block> {
    Arc::new(Block {
        items,
        shape: Shape::List,
    })
}

impl Items {
    /// The kind that fits `values`: plain numbers when they are all of one plain kind.
    pub(crate) fn of(values: Vec<Value>) -> Items {
        match values.first() {
            Some(Value::Int(_)) if values.iter().all(|v| matches!(v, Value::Int(_))) => Items::Int(
                values
                    .iter()
                    .map(|v| match v {
                        Value::Int(n) => *n,
                        _ => 0,
                    })
                    .collect(),
            ),
            Some(Value::Float(_)) if values.iter().all(|v| matches!(v, Value::Float(_))) => {
                Items::Float(
                    values
                        .iter()
                        .map(|v| match v {
                            Value::Float(f) => *f,
                            _ => 0.0,
                        })
                        .collect(),
                )
            }
            Some(Value::Bool(_)) if values.iter().all(|v| matches!(v, Value::Bool(_))) => {
                Items::Bool(
                    values
                        .iter()
                        .map(|v| matches!(v, Value::Bool(true)))
                        .collect(),
                )
            }
            _ => Items::Any(values),
        }
    }

    /// A list of the one item `value`, with room for `room` items of its kind.
    pub(crate) fn first(value: Value, room: usize) -> Items {
        let room = room.max(1);
        match value {
            Value::Int(n) => {
                let mut v = Vec::with_capacity(room);
                v.push(n);
                Items::Int(v)
            }
            Value::Float(f) => {
                let mut v = Vec::with_capacity(room);
                v.push(f);
                Items::Float(v)
            }
            Value::Bool(b) => {
                let mut v = Vec::with_capacity(room);
                v.push(b);
                Items::Bool(v)
            }
            other => {
                let mut v = Vec::with_capacity(room);
                v.push(other);
                Items::Any(v)
            }
        }
    }

    /// `n` copies of `item`.
    pub(crate) fn repeat(item: &Value, n: usize) -> Items {
        match item {
            Value::Int(v) if n > 0 => Items::Int(vec![*v; n]),
            Value::Float(v) if n > 0 => Items::Float(vec![*v; n]),
            Value::Bool(v) if n > 0 => Items::Bool(vec![*v; n]),
            other => Items::Any(vec![other.clone(); n]),
        }
    }

    #[inline]
    pub(crate) fn len(&self) -> usize {
        match self {
            Items::Any(v) => v.len(),
            Items::Int(v) => v.len(),
            Items::Float(v) => v.len(),
            Items::Bool(v) => v.len(),
        }
    }

    /// A copy of the item at `at`.
    #[inline]
    pub(crate) fn get(&self, at: usize) -> Option<Value> {
        match self {
            Items::Any(v) => v.get(at).map(copy_of),
            Items::Int(v) => v.get(at).map(|n| Value::Int(*n)),
            Items::Float(v) => v.get(at).map(|f| Value::Float(*f)),
            Items::Bool(v) => v.get(at).map(|b| Value::Bool(*b)),
        }
    }

    /// The item at `at` when it is a number or a Bool.
    #[inline(always)]
    pub(crate) fn plain(&self, at: usize) -> Option<Plain> {
        match self {
            Items::Any(v) => v.get(at).and_then(crate::value::plain_of),
            Items::Int(v) => v.get(at).map(|n| Plain::I(*n)),
            Items::Float(v) => v.get(at).map(|f| Plain::F(*f)),
            Items::Bool(v) => v.get(at).map(|b| Plain::B(*b)),
        }
    }

    /// The item at `at` where it is: a number or a Bool by value, anything else by reference.
    #[inline(always)]
    pub(crate) fn item(&self, at: usize) -> Option<ItemRef<'_>> {
        match self {
            Items::Any(v) => v.get(at).map(|value| match crate::value::plain_of(value) {
                Some(plain) => ItemRef::Plain(plain),
                None => ItemRef::Value(value),
            }),
            Items::Int(v) => v.get(at).map(|n| ItemRef::Plain(Plain::I(*n))),
            Items::Float(v) => v.get(at).map(|f| ItemRef::Plain(Plain::F(*f))),
            Items::Bool(v) => v.get(at).map(|b| ItemRef::Plain(Plain::B(*b))),
        }
    }

    /// The items as whole values.
    pub(crate) fn to_vec(&self) -> Vec<Value> {
        match self {
            Items::Any(v) => v.clone(),
            Items::Int(v) => v.iter().map(|n| Value::Int(*n)).collect(),
            Items::Float(v) => v.iter().map(|f| Value::Float(*f)).collect(),
            Items::Bool(v) => v.iter().map(|b| Value::Bool(*b)).collect(),
        }
    }

    fn into_vec(self) -> Vec<Value> {
        match self {
            Items::Any(v) => v,
            other => other.to_vec(),
        }
    }

    /// Makes this a list of whole values, with room for `extra` more.
    fn generalize(&mut self, extra: usize) {
        if matches!(self, Items::Any(_)) {
            return;
        }
        let mut values = Vec::with_capacity(self.len() + extra);
        match self {
            Items::Any(_) => {}
            Items::Int(v) => values.extend(v.iter().map(|n| Value::Int(*n))),
            Items::Float(v) => values.extend(v.iter().map(|f| Value::Float(*f))),
            Items::Bool(v) => values.extend(v.iter().map(|b| Value::Bool(*b))),
        }
        *self = Items::Any(values);
    }

    /// Adds `value` at the end. An empty list takes the kind of `value`.
    #[inline]
    pub(crate) fn push(&mut self, value: Value) {
        match (&mut *self, &value) {
            (Items::Int(v), Value::Int(n)) => v.push(*n),
            (Items::Float(v), Value::Float(f)) => v.push(*f),
            (Items::Bool(v), Value::Bool(b)) => v.push(*b),
            (Items::Any(v), _) if !v.is_empty() => v.push(value),
            _ => self.push_other(value),
        }
    }

    /// [`Self::push`] for a number or a Bool.
    #[inline(always)]
    pub(crate) fn push_plain(&mut self, value: Plain) {
        match (&mut *self, value) {
            (Items::Int(v), Plain::I(n)) => v.push(n),
            (Items::Float(v), Plain::F(f)) => v.push(f),
            (Items::Bool(v), Plain::B(b)) => v.push(b),
            (_, value) => self.push(crate::value::value_of(value)),
        }
    }

    /// [`Self::push`] for a list that is empty or of another kind than `value`.
    #[cold]
    fn push_other(&mut self, value: Value) {
        if self.len() == 0 {
            match (&mut *self, value) {
                (Items::Any(v), value) if !crate::value::is_plain(&value) => v.push(value),
                (_, value) => *self = Items::first(value, 4),
            }
            return;
        }
        self.generalize(1);
        if let Items::Any(v) = self {
            v.push(value);
        }
    }

    /// Stores `value` at the position `at`, which the list has.
    #[inline]
    pub(crate) fn set(&mut self, at: usize, value: Value) {
        match (&mut *self, &value) {
            (Items::Int(v), Value::Int(n)) => v[at] = *n,
            (Items::Float(v), Value::Float(f)) => v[at] = *f,
            (Items::Bool(v), Value::Bool(b)) => v[at] = *b,
            (Items::Any(v), _) => v[at] = value,
            _ => {
                self.generalize(0);
                if let Items::Any(v) = self {
                    v[at] = value;
                }
            }
        }
    }

    /// Stores the number or Bool `value` at the position `at`, which the list has.
    #[inline(always)]
    pub(crate) fn set_plain(&mut self, at: usize, value: Plain) {
        match (&mut *self, value) {
            (Items::Int(v), Plain::I(n)) => v[at] = n,
            (Items::Float(v), Plain::F(f)) => v[at] = f,
            (Items::Bool(v), Plain::B(b)) => v[at] = b,
            (Items::Any(v), value) => crate::value::put_plain(&mut v[at], value),
            (_, value) => self.set(
                at,
                match value {
                    Plain::I(n) => Value::Int(n),
                    Plain::F(f) => Value::Float(f),
                    Plain::B(b) => Value::Bool(b),
                },
            ),
        }
    }

    /// `items[at] op= rhs` for two numbers, where the item stands, when the plain rules
    /// have an answer of the item's own kind (see `number_to`); `false` leaves the list as
    /// it was.
    #[inline(always)]
    pub(crate) fn update_plain(&mut self, at: usize, op: crate::ast::BinOp, rhs: Plain) -> bool {
        match self {
            Items::Any(v) => crate::value::number_to(&mut v[at], op, rhs),
            Items::Int(v) => match rhs {
                Plain::I(y) => match crate::value::int_plain(op, v[at], y) {
                    Some(Plain::I(n)) => {
                        v[at] = n;
                        true
                    }
                    _ => false,
                },
                _ => false,
            },
            Items::Float(v) => {
                let mut item = Value::Float(v[at]);
                if !crate::value::number_to(&mut item, op, rhs) {
                    return false;
                }
                if let Value::Float(f) = item {
                    v[at] = f;
                }
                true
            }
            Items::Bool(_) => false,
        }
    }

    pub(crate) fn pop(&mut self) -> Option<Value> {
        match self {
            Items::Any(v) => v.pop(),
            Items::Int(v) => v.pop().map(Value::Int),
            Items::Float(v) => v.pop().map(Value::Float),
            Items::Bool(v) => v.pop().map(Value::Bool),
        }
    }

    /// Takes out the item at the position `at`, which the list has.
    pub(crate) fn remove(&mut self, at: usize) -> Value {
        match self {
            Items::Any(v) => v.remove(at),
            Items::Int(v) => Value::Int(v.remove(at)),
            Items::Float(v) => Value::Float(v.remove(at)),
            Items::Bool(v) => Value::Bool(v.remove(at)),
        }
    }

    /// Puts `value` before the position `at` (at most the length).
    pub(crate) fn insert(&mut self, at: usize, value: Value) {
        match (&mut *self, &value) {
            (Items::Int(v), Value::Int(n)) => v.insert(at, *n),
            (Items::Float(v), Value::Float(f)) => v.insert(at, *f),
            (Items::Bool(v), Value::Bool(b)) => v.insert(at, *b),
            (Items::Any(v), _) if !v.is_empty() => v.insert(at, value),
            (items, _) => {
                if items.len() == 0 {
                    items.push(value);
                    return;
                }
                items.generalize(1);
                if let Items::Any(v) = items {
                    v.insert(at, value);
                }
            }
        }
    }

    pub(crate) fn reverse(&mut self) {
        match self {
            Items::Any(v) => v.reverse(),
            Items::Int(v) => v.reverse(),
            Items::Float(v) => v.reverse(),
            Items::Bool(v) => v.reverse(),
        }
    }

    /// The items `from..to` (inside the list) as a list of the same kind.
    pub(crate) fn slice(&self, from: usize, to: usize) -> Items {
        match self {
            Items::Any(v) => Items::Any(v[from..to].to_vec()),
            Items::Int(v) => Items::Int(v[from..to].to_vec()),
            Items::Float(v) => Items::Float(v[from..to].to_vec()),
            Items::Bool(v) => Items::Bool(v[from..to].to_vec()),
        }
    }

    /// The items `count` times over, as a list of the same kind.
    pub(crate) fn times(&self, count: usize) -> Items {
        if self.len() == 0 {
            // Nothing to repeat, however often.
            return self.slice(0, 0);
        }
        match self {
            Items::Any(v) => {
                let mut out = Vec::with_capacity(v.len() * count);
                for _ in 0..count {
                    out.extend(v.iter().cloned());
                }
                Items::Any(out)
            }
            Items::Int(v) => Items::Int(v.repeat(count)),
            Items::Float(v) => Items::Float(v.repeat(count)),
            Items::Bool(v) => Items::Bool(v.repeat(count)),
        }
    }

    /// Adds the items of `other` at the end.
    /// These items followed by `other`'s, made at their full length at once (`a + b`).
    pub(crate) fn joined(&self, other: &Items) -> Items {
        fn both<T: Clone>(a: &[T], b: &[T]) -> Vec<T> {
            let mut v = Vec::with_capacity(a.len() + b.len());
            v.extend_from_slice(a);
            v.extend_from_slice(b);
            v
        }
        match (self, other) {
            (Items::Int(a), Items::Int(b)) => Items::Int(both(a, b)),
            (Items::Float(a), Items::Float(b)) => Items::Float(both(a, b)),
            (Items::Bool(a), Items::Bool(b)) => Items::Bool(both(a, b)),
            (Items::Any(a), Items::Any(b)) if !a.is_empty() => Items::Any(both(a, b)),
            _ => {
                let mut out = self.clone();
                out.extend_from(other);
                out
            }
        }
    }
    pub(crate) fn extend_from(&mut self, other: &Items) {
        match (&mut *self, other) {
            (Items::Int(v), Items::Int(o)) => v.extend_from_slice(o),
            (Items::Float(v), Items::Float(o)) => v.extend_from_slice(o),
            (Items::Bool(v), Items::Bool(o)) => v.extend_from_slice(o),
            (Items::Any(v), Items::Any(o)) if !v.is_empty() => v.extend(o.iter().cloned()),
            _ => {
                for at in 0..other.len() {
                    if let Some(value) = other.get(at) {
                        self.push(value);
                    }
                }
            }
        }
    }
}

impl PartialEq for Items {
    /// Item by item, as lists of whole values compare: an Int and a Float are never equal.
    fn eq(&self, other: &Items) -> bool {
        match (self, other) {
            (Items::Any(a), Items::Any(b)) => a == b,
            (Items::Int(a), Items::Int(b)) => a == b,
            (Items::Float(a), Items::Float(b)) => a == b,
            (Items::Bool(a), Items::Bool(b)) => a == b,
            (Items::Any(a), b) | (b, Items::Any(a)) => {
                a.len() == b.len()
                    && a.iter().enumerate().all(|(at, value)| match (value, b) {
                        (Value::Int(x), Items::Int(v)) => *x == v[at],
                        (Value::Float(x), Items::Float(v)) => *x == v[at],
                        (Value::Bool(x), Items::Bool(v)) => *x == v[at],
                        _ => false,
                    })
            }
            // Two plain kinds: equal only when both are empty.
            (a, b) => a.len() == 0 && b.len() == 0,
        }
    }
}

/// An item of a list, read where it is.
pub(crate) enum ItemRef<'a> {
    Plain(Plain),
    Value(&'a Value),
}

/// The items of a list in the form a caller can work on without copying them.
pub enum ListView<'a> {
    /// Whole values.
    Any(&'a [Value]),
    /// Ints only.
    Int(&'a [i64]),
    /// Floats only.
    Float(&'a [f64]),
    /// Bools only.
    Bool(&'a [bool]),
}

impl List {
    /// A list of `values`.
    pub fn new(values: Vec<Value>) -> List {
        List(block(Items::of(values)))
    }

    /// A list of whole numbers, kept as plain numbers.
    pub(crate) fn of_ints(values: Vec<i64>) -> List {
        List(block(Items::Int(values)))
    }

    /// Whether the list is one of Python's tuples.
    #[inline]
    pub(crate) fn is_tuple(&self) -> bool {
        self.0.shape == Shape::Tuple
    }

    #[inline]
    pub(crate) fn shape(&self) -> Shape {
        self.0.shape
    }

    /// Whether Python compares and joins the two: a tuple with a tuple, bytes with bytes.
    #[inline]
    pub(crate) fn alike(&self, other: &List) -> bool {
        let (a, b) = (self.0.shape, other.0.shape);
        a == b
            || a.is_bytes() && b.is_bytes()
            || matches!(
                (a, b),
                (Shape::List, Shape::Lines) | (Shape::Lines, Shape::List)
            )
    }

    /// `self + other` for two lists that join (the caller checked [`List::alike`] and the
    /// length limit): the items grow where they are when nothing else holds this list, as a
    /// list just made for the sum is held by nothing else; otherwise a new list is made at
    /// its full length at once.
    pub(crate) fn join(mut self, other: &List) -> List {
        match Arc::get_mut(&mut self.0) {
            Some(own) => {
                own.items.extend_from(&other.0.items);
                self
            }
            None => List::from_items(self.0.items.joined(&other.0.items)).shaped(self.0.shape),
        }
    }

    /// The list as a tuple, or as a list: another block when a name may still hold this one.
    pub(crate) fn into_tuple(self, tuple: bool) -> List {
        self.shaped(if tuple { Shape::Tuple } else { Shape::List })
    }

    /// The list as another kind of it.
    pub(crate) fn shaped(mut self, shape: Shape) -> List {
        if self.0.shape == shape {
            return self;
        }
        match Arc::get_mut(&mut self.0) {
            Some(own) => {
                own.shape = shape;
                self
            }
            None => List(Arc::new(Block {
                items: self.0.items.clone(),
                shape,
            })),
        }
    }

    pub(crate) fn from_items(items: Items) -> List {
        List(block(items))
    }

    /// How many items the list has.
    #[inline]
    pub fn len(&self) -> usize {
        self.0.items.len()
    }

    /// `true` for a list without items.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.0.items.len() == 0
    }

    /// A copy of the item at `at`.
    #[inline]
    pub fn get(&self, at: usize) -> Option<Value> {
        self.0.items.get(at)
    }

    /// A copy of the first item.
    pub fn first(&self) -> Option<Value> {
        self.0.items.get(0)
    }

    /// The items, without copying them.
    pub fn view(&self) -> ListView<'_> {
        match &self.0.items {
            Items::Any(v) => ListView::Any(v),
            Items::Int(v) => ListView::Int(v),
            Items::Float(v) => ListView::Float(v),
            Items::Bool(v) => ListView::Bool(v),
        }
    }

    /// The items as whole values: borrowed when the list keeps whole values, built for the
    /// call when it keeps plain numbers.
    pub fn values(&self) -> Cow<'_, [Value]> {
        match &self.0.items {
            Items::Any(v) => Cow::Borrowed(v.as_slice()),
            other => Cow::Owned(other.to_vec()),
        }
    }

    /// The items as whole values.
    pub fn to_vec(&self) -> Vec<Value> {
        self.0.items.to_vec()
    }

    /// The items as whole values; they are copied only when another value still shares
    /// them.
    pub fn into_vec(self) -> Vec<Value> {
        match Arc::try_unwrap(self.0) {
            Ok(whole) => whole.items.into_vec(),
            Err(shared) => shared.items.to_vec(),
        }
    }

    /// Copies of the items, in order.
    pub fn iter(&self) -> ListIter<'_> {
        ListIter {
            items: &self.0.items,
            at: 0,
        }
    }

    /// `true` when the list holds only plain numbers or Bools, which hold no secret.
    #[inline]
    pub(crate) fn is_plain(&self) -> bool {
        !matches!(&self.0.items, Items::Any(_))
    }

    #[inline(always)]
    pub(crate) fn items(&self) -> &Items {
        &self.0.items
    }

    /// The items, unshared, to change them.
    #[inline(always)]
    pub(crate) fn items_mut(&mut self) -> &mut Items {
        &mut crate::value::to_change(&mut self.0).items
    }

    /// The items as whole values, unshared, to change them in place. A list of plain
    /// numbers becomes a list of whole values.
    pub(crate) fn values_mut(&mut self) -> &mut Vec<Value> {
        if self.is_plain() {
            if crate::dict::python_rules_running() {
                // The one list every name of it holds becomes a list of whole values.
                crate::value::to_change(&mut self.0).items.generalize(0);
            } else {
                self.0 = block(Items::Any(self.0.items.to_vec()));
            }
        }
        match &mut crate::value::to_change(&mut self.0).items {
            Items::Any(v) => v,
            // Made a list of whole values just above.
            _ => unreachable!("the list keeps whole values"),
        }
    }

    /// The whole value at `at`, moved out and replaced by `()`, when nothing else holds the
    /// list: a `for` loop over a list only it holds (the pieces `split` gave) takes each
    /// item instead of copying it, as the items it passed are read no more.
    #[inline]
    pub(crate) fn take_sole(&mut self, at: usize) -> Option<Value> {
        match &mut Arc::get_mut(&mut self.0)?.items {
            Items::Any(values) => values
                .get_mut(at)
                .map(|v| std::mem::replace(v, Value::Unit)),
            _ => None,
        }
    }

    /// Adds `value` at the end.
    pub fn push(&mut self, value: Value) {
        self.items_mut().push(value);
    }

    pub(crate) fn address(&self) -> usize {
        Arc::as_ptr(&self.0) as usize
    }

    /// `true` when both are the very same list, not merely equal ones.
    pub(crate) fn same(&self, other: &List) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    /// For `vmjit_cg.rs`: the address of the shared block.
    pub(crate) fn block(&self) -> *const Items {
        // The items are the first thing in the block (`repr(C)`).
        Arc::as_ptr(&self.0).cast()
    }
}

impl PartialEq for List {
    fn eq(&self, other: &List) -> bool {
        self.0.items == other.0.items && self.alike(other)
    }
}

impl From<Vec<Value>> for List {
    fn from(values: Vec<Value>) -> List {
        List::new(values)
    }
}

impl FromIterator<Value> for List {
    fn from_iter<I: IntoIterator<Item = Value>>(iter: I) -> List {
        let iter = iter.into_iter();
        let mut out = Builder::new(iter.size_hint().0);
        for value in iter {
            out.push(value);
        }
        out.finish()
    }
}

/// Builds a list item by item, in the kind its first item asks for.
pub(crate) struct Builder {
    items: Items,
    room: usize,
}

impl Builder {
    /// For a list that will have about `room` items.
    pub(crate) fn new(room: usize) -> Builder {
        Builder {
            items: Items::Any(Vec::new()),
            room,
        }
    }

    #[inline]
    pub(crate) fn push(&mut self, value: Value) {
        if self.items.len() == 0 {
            self.items = Items::first(value, self.room);
        } else {
            self.items.push(value);
        }
    }

    pub(crate) fn finish(self) -> List {
        List(block(self.items))
    }

    /// The items of `more` after these.
    pub(crate) fn append(&mut self, more: Builder) {
        if more.items.len() == 0 {
            return;
        }
        if self.items.len() == 0 {
            self.items = more.items;
            return;
        }
        match (&mut self.items, more.items) {
            (Items::Any(v), Items::Any(o)) => v.extend(o),
            (_, o) => self.items.extend_from(&o),
        }
    }
}

/// The items of a list, one after another, as whole values. Whole values are moved out
/// when nobody else shares the list.
pub enum IntoIter {
    /// Whole values.
    Values(std::vec::IntoIter<Value>),
    /// Plain numbers, read by position.
    Plain(List, usize),
}

impl IntoIterator for List {
    type Item = Value;
    type IntoIter = IntoIter;

    fn into_iter(self) -> IntoIter {
        if self.is_plain() {
            IntoIter::Plain(self, 0)
        } else {
            IntoIter::Values(self.into_vec().into_iter())
        }
    }
}

impl Iterator for IntoIter {
    type Item = Value;

    #[inline]
    fn next(&mut self) -> Option<Value> {
        match self {
            IntoIter::Values(values) => values.next(),
            IntoIter::Plain(list, at) => {
                let value = list.get(*at)?;
                *at += 1;
                Some(value)
            }
        }
    }
}

/// Copies of the items of a list, in order.
pub struct ListIter<'a> {
    items: &'a Items,
    at: usize,
}

impl Iterator for ListIter<'_> {
    type Item = Value;

    #[inline]
    fn next(&mut self) -> Option<Value> {
        let value = self.items.get(self.at)?;
        self.at += 1;
        Some(value)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let left = self.items.len().saturating_sub(self.at);
        (left, Some(left))
    }
}

impl ExactSizeIterator for ListIter<'_> {}

#[cfg(test)]
mod tests {
    use super::{Items, List};
    use crate::value::{Plain, Value};

    fn ints(values: &[i64]) -> Vec<Value> {
        values.iter().map(|n| Value::Int(*n)).collect()
    }

    #[test]
    fn a_list_of_one_plain_kind_keeps_the_numbers() {
        assert!(List::new(ints(&[1, 2, 3])).is_plain());
        assert!(List::new(vec![Value::Float(0.5), Value::Float(1.0)]).is_plain());
        assert!(List::new(vec![Value::Bool(true)]).is_plain());
        assert!(!List::new(vec![Value::Int(1), Value::Float(1.0)]).is_plain());
        assert!(!List::new(vec![Value::Str("a".into())]).is_plain());
        assert!(!List::new(Vec::new()).is_plain());
    }

    #[test]
    fn an_empty_list_takes_the_kind_of_its_first_item() {
        let mut list = List::new(Vec::new());
        list.push(Value::Int(7));
        assert!(list.is_plain());
        list.push(Value::Int(8));
        assert_eq!(list.to_vec(), ints(&[7, 8]));
        // Another kind: whole values from here on, with the same items.
        list.push(Value::Str("x".into()));
        assert!(!list.is_plain());
        assert_eq!(
            list.to_vec(),
            vec![Value::Int(7), Value::Int(8), Value::Str("x".into())]
        );
        // Emptied and filled again, a list of plain numbers takes the new kind.
        let mut list = List::new(ints(&[1]));
        list.items_mut().pop();
        list.push(Value::Float(2.5));
        assert!(list.is_plain());
        assert_eq!(list.to_vec(), vec![Value::Float(2.5)]);
    }

    #[test]
    fn lists_compare_item_by_item_whatever_they_keep() {
        let plain = List::new(ints(&[1, 2]));
        let mut whole = List::new(vec![Value::Int(1), Value::Str("x".into())]);
        whole.items_mut().set(1, Value::Int(2));
        assert!(plain.is_plain() && !whole.is_plain());
        assert_eq!(plain, whole);
        assert_eq!(whole, plain);
        // An Int and a Float are different items, as in a list of whole values.
        let floats = List::new(vec![Value::Float(1.0), Value::Float(2.0)]);
        assert_ne!(plain, floats);
        assert_ne!(
            List::new(vec![Value::Float(f64::NAN)]),
            List::new(vec![Value::Float(f64::NAN)])
        );
        // Empty lists are equal whatever they kept before.
        let mut a = List::new(ints(&[1]));
        let mut b = List::new(vec![Value::Bool(true)]);
        a.items_mut().pop();
        b.items_mut().pop();
        assert_eq!(a, b);
        assert_eq!(a, List::new(Vec::new()));
    }

    #[test]
    fn a_shared_list_is_copied_before_it_changes() {
        let mut a = List::new(ints(&[1, 2, 3]));
        let b = a.clone();
        assert!(a.same(&b));
        a.items_mut().set_plain(0, Plain::I(9));
        assert_eq!(a.to_vec(), ints(&[9, 2, 3]));
        assert_eq!(b.to_vec(), ints(&[1, 2, 3]));
        let mut c = b.clone();
        c.values_mut()[1] = Value::Unit;
        assert_eq!(b.to_vec(), ints(&[1, 2, 3]));
        assert_eq!(c.to_vec(), vec![Value::Int(1), Value::Unit, Value::Int(3)]);
    }

    /// Every operation, in a random order, on lists of every kind: the items must be what
    /// the same operations leave in a plain `Vec<Value>`.
    #[test]
    fn the_items_are_what_a_vec_of_values_would_hold() {
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut next = move |below: usize| -> usize {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % below as u64) as usize
        };
        let pick = |kind: usize, n: usize| -> Value {
            match kind {
                0 => Value::Int(n as i64 - 3),
                1 => Value::Float(n as f64 * 0.5),
                2 => Value::Bool(n.is_multiple_of(2)),
                3 => Value::Str(format!("s{n}").into()),
                _ => Value::Unit,
            }
        };
        for _ in 0..400 {
            // Mostly one kind, now and then another.
            let home = next(4);
            let mut model: Vec<Value> = (0..next(6)).map(|n| pick(home, n)).collect();
            let mut items = Items::of(model.clone());
            for _ in 0..40 {
                let kind = if next(8) == 0 { next(5) } else { home };
                let value = pick(kind, next(9));
                match next(11) {
                    0 | 1 => {
                        items.push(value.clone());
                        model.push(value);
                    }
                    2 if !model.is_empty() => {
                        let at = next(model.len());
                        items.set(at, value.clone());
                        model[at] = value;
                    }
                    3 if !model.is_empty() => {
                        let at = next(model.len());
                        if let Some(plain) = crate::value::plain_of(&value) {
                            items.set_plain(at, plain);
                            model[at] = value;
                        }
                    }
                    4 => assert_eq!(items.pop(), model.pop()),
                    5 if !model.is_empty() => {
                        let at = next(model.len());
                        assert_eq!(items.remove(at), model.remove(at));
                    }
                    6 => {
                        let at = next(model.len() + 1);
                        items.insert(at, value.clone());
                        model.insert(at, value);
                    }
                    7 => {
                        items.reverse();
                        model.reverse();
                    }
                    8 => {
                        let to = next(model.len() + 1);
                        let from = next(to + 1);
                        items = items.slice(from, to);
                        model = model[from..to].to_vec();
                    }
                    9 => {
                        let other: Vec<Value> = (0..next(4)).map(|n| pick(kind, n)).collect();
                        items.extend_from(&Items::of(other.clone()));
                        model.extend(other);
                    }
                    _ => {
                        let count = next(3);
                        items = items.times(count);
                        model = (0..count).flat_map(|_| model.clone()).collect();
                    }
                }
                assert_eq!(items.to_vec(), model);
                assert_eq!(items.len(), model.len());
                assert!(items == Items::Any(model.clone()));
                for (at, value) in model.iter().enumerate() {
                    assert_eq!(items.get(at).as_ref(), Some(value));
                }
            }
        }
    }
}
