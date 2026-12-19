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
pub struct List(Arc<Items>);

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

    /// Adds the items of `other` at the end.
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
        List(Arc::new(Items::of(values)))
    }

    pub(crate) fn from_items(items: Items) -> List {
        List(Arc::new(items))
    }

    /// How many items the list has.
    #[inline]
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// `true` for a list without items.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.0.len() == 0
    }

    /// A copy of the item at `at`.
    #[inline]
    pub fn get(&self, at: usize) -> Option<Value> {
        self.0.get(at)
    }

    /// A copy of the first item.
    pub fn first(&self) -> Option<Value> {
        self.0.get(0)
    }

    /// The items, without copying them.
    pub fn view(&self) -> ListView<'_> {
        match &*self.0 {
            Items::Any(v) => ListView::Any(v),
            Items::Int(v) => ListView::Int(v),
            Items::Float(v) => ListView::Float(v),
            Items::Bool(v) => ListView::Bool(v),
        }
    }

    /// The items as whole values: borrowed when the list keeps whole values, built for the
    /// call when it keeps plain numbers.
    pub fn values(&self) -> Cow<'_, [Value]> {
        match &*self.0 {
            Items::Any(v) => Cow::Borrowed(v.as_slice()),
            other => Cow::Owned(other.to_vec()),
        }
    }

    /// The items as whole values.
    pub fn to_vec(&self) -> Vec<Value> {
        self.0.to_vec()
    }

    /// The items as whole values; they are copied only when another value still shares
    /// them.
    pub fn into_vec(self) -> Vec<Value> {
        match Arc::try_unwrap(self.0) {
            Ok(items) => items.into_vec(),
            Err(shared) => shared.to_vec(),
        }
    }

    /// Copies of the items, in order.
    pub fn iter(&self) -> ListIter<'_> {
        ListIter {
            items: &self.0,
            at: 0,
        }
    }

    /// `true` when the list holds only plain numbers or Bools, which hold no secret.
    #[inline]
    pub(crate) fn is_plain(&self) -> bool {
        !matches!(&*self.0, Items::Any(_))
    }

    #[inline(always)]
    pub(crate) fn items(&self) -> &Items {
        &self.0
    }

    /// The items, unshared, to change them.
    #[inline(always)]
    pub(crate) fn items_mut(&mut self) -> &mut Items {
        Arc::make_mut(&mut self.0)
    }

    /// The items as whole values, unshared, to change them in place. A list of plain
    /// numbers becomes a list of whole values.
    pub(crate) fn values_mut(&mut self) -> &mut Vec<Value> {
        if self.is_plain() {
            self.0 = Arc::new(Items::Any(self.0.to_vec()));
        }
        match Arc::make_mut(&mut self.0) {
            Items::Any(v) => v,
            // Made a list of whole values just above.
            _ => unreachable!("the list keeps whole values"),
        }
    }

    /// Adds `value` at the end.
    pub fn push(&mut self, value: Value) {
        self.items_mut().push(value);
    }

    /// `true` when both are the very same list, not merely equal ones.
    pub(crate) fn same(&self, other: &List) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    /// For `vmjit_cg.rs`: the address of the shared block.
    #[cfg(all(feature = "jit", not(target_arch = "wasm32")))]
    pub(crate) fn block(&self) -> *const Items {
        Arc::as_ptr(&self.0)
    }
}

impl PartialEq for List {
    fn eq(&self, other: &List) -> bool {
        *self.0 == *other.0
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
        List(Arc::new(self.items))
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
