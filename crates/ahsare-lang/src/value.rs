//! Runtime values, dimensional algebra, and secret-taint propagation for Ahsare.

use crate::ast::BinOp;
pub use crate::dict::Dict;
pub use crate::list::{List, ListView};
pub use crate::text::Text;
use crate::LangError;
use ahsare_ast::DimVec;
use std::cell::Cell;
use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

/// Runtime value in the Ahsare interpreter.
///
/// The layout is fixed (`repr(u8)`: the tag in the first byte, then the fields in the order
/// written, laid out as C lays out a struct), because the machine code of `vmjit_cg.rs` reads
/// and writes numbers and Bools in place. The four kinds that own nothing have the tags 0 to
/// 3; `Qty` keeps its seven exponents next to the tag so the value still fits 40 bytes.
#[derive(Clone, PartialEq, Debug)]
#[repr(u8)]
pub enum Value {
    /// 64-bit signed integer.
    Int(i64) = 0,
    /// 64-bit floating-point number.
    Float(f64) = 1,
    /// Boolean value.
    Bool(bool) = 2,
    /// UTF-8 string value.
    Str(Text) = 4,
    /// Unit value `()`.
    Unit = 3,
    /// Physical or domain quantity with a 7-element [`DimVec`] and unit label.
    Qty {
        /// Physical/domain dimensional exponents.
        dim: DimVec,
        /// Numeric magnitude.
        raw: f64,
        /// Human-readable unit label (e.g. `"Meter"`, `"USD"`, `"Meter/Second"`).
        label: String,
    } = 5,
    /// Ordered heterogeneous list `[a, b, c]`.
    ///
    /// The items are shared: cloning a list copies a pointer, and the items are copied only
    /// when a shared list is changed. Programs still see value semantics. A list of plain
    /// numbers keeps only the numbers (see [`List`]).
    List(List) = 6,
    /// Ordered key-value map `{"a": 1}`. Shared and copied on write like [`Value::List`].
    Map(Arc<Dict>) = 7,
    /// Instance of a user-defined `model` / `yapı` struct.
    Model(Record) = 8,
    /// Secret-tainted value that cannot be logged, interpolated, or exposed externally.
    Secret(Box<Value>) = 9,
    /// A whole number past 64 bits, in a program read by Python's rules
    /// (docs/DESIGN_V89.md): only ever a number no `Int` can hold.
    Big(Arc<crate::bigint::Big>) = 10,
}

#[cfg(target_pointer_width = "64")]
const _: () = assert!(std::mem::size_of::<Value>() == 40);

/// What `held` holds, to change it. Another value may hold it too: a program of Ahsare's
/// rules then gets a copy, so that the change stays with this holder; in a program read by
/// Python's rules every holder names the one object, and all see the change
/// (docs/DESIGN_V69.md).
#[inline(always)]
pub(crate) fn to_change<T: Clone>(held: &mut Arc<T>) -> &mut T {
    if sole(held) {
        // SAFETY: as `sole` says, nothing else reaches the value.
        return unsafe { &mut *(Arc::as_ptr(held) as *mut T) };
    }
    if crate::dict::python_rules_running() {
        return one_object(held);
    }
    Arc::make_mut(held)
}

/// [`to_change`] where it needs no copy.
#[inline(always)]
pub(crate) fn may_change<T: Clone>(held: &mut Arc<T>) -> Option<&mut T> {
    if sole(held) {
        // SAFETY: as `sole` says, nothing else reaches the value.
        return Some(unsafe { &mut *(Arc::as_ptr(held) as *mut T) });
    }
    if !crate::dict::python_rules_running() {
        return None;
    }
    Some(one_object(held))
}

/// Whether `held` is the one holder of its value, with no weak pointer to it: what
/// `Arc::get_mut` asks, read with two plain loads instead of its locked exchange, which
/// costs more than the rest of a map's bump. No other holder can appear meanwhile: this
/// one is borrowed to change, and there is none to clone from or upgrade.
#[inline(always)]
fn sole<T>(held: &Arc<T>) -> bool {
    if Arc::strong_count(held) == 1 && Arc::weak_count(held) == 0 {
        // What another thread did with the value before it let go of it happens before.
        std::sync::atomic::fence(std::sync::atomic::Ordering::Acquire);
        return true;
    }
    false
}

#[cold]
#[inline(never)]
fn one_object<T>(held: &mut Arc<T>) -> &mut T {
    // SAFETY: a value lives on one thread while it is changed (a parallel loop runs only
    // functions that change nothing outside themselves), and no caller keeps a reference
    // into one collection while it changes another: a list given to `+=` as its own operand
    // is the one case, and `append_in_place` copies that first.
    unsafe { &mut *(Arc::as_ptr(held) as *mut T) }
}

/// The model name and the field names of a record, in the order of the names. Every record
/// one `model` declaration builds shares one of these.
#[derive(Debug)]
pub(crate) struct Shape {
    pub(crate) name: Box<str>,
    /// Sorted, without repeats.
    pub(crate) fields: Box<[Arc<str>]>,
}

impl Shape {
    /// A shape for `name` with `fields`, which are put in order here. It lives as long as the
    /// process: a record holds its shape by address, so copying or dropping a record touches
    /// no count every record of the model shares (on several threads at once such a count
    /// made them wait on each other). A program makes one per `model` and class.
    pub(crate) fn new(name: &str, mut fields: Vec<Arc<str>>) -> &'static Shape {
        fields.sort();
        fields.dedup();
        Box::leak(Box::new(Shape {
            name: name.into(),
            fields: fields.into(),
        }))
    }

    /// [`Shape::new`] for a host's records, made one at a time: one shape per name and set
    /// of field names, however many records are made.
    fn shared(name: &str, fields: Vec<Arc<str>>) -> &'static Shape {
        type Known = std::collections::HashMap<(Box<str>, Box<[Box<str>]>), &'static Shape>;
        static KNOWN: std::sync::OnceLock<std::sync::Mutex<Known>> = std::sync::OnceLock::new();
        let mut names: Vec<Box<str>> = fields.iter().map(|f| Box::from(&**f)).collect();
        names.sort();
        names.dedup();
        let key = (Box::from(name), names.into_boxed_slice());
        let known = KNOWN.get_or_init(Default::default);
        let mut known = known
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        known.entry(key).or_insert_with(|| Shape::new(name, fields))
    }

    /// The position of the field `field`.
    #[inline]
    pub(crate) fn find(&self, field: &str) -> Option<usize> {
        // A program's field names are kept once (`resolve.rs`), so the name asked for is
        // nearly always the very text a field of the shape holds.
        for (i, own) in self.fields.iter().enumerate() {
            if std::ptr::eq(own.as_ptr(), field.as_ptr()) && own.len() == field.len() {
                return Some(i);
            }
        }
        self.find_by_text(field)
    }

    #[inline(never)]
    fn find_by_text(&self, field: &str) -> Option<usize> {
        self.fields.iter().position(|own| &**own == field)
    }
}

/// An instance of a `model`: the model's name and one value per field.
///
/// The field values are kept by position, in the order of the field names; the names are
/// held once for all records of a model. The values are shared and copied on write like the
/// items of a [`Value::List`].
#[derive(Clone, Debug)]
pub struct Record {
    shape: &'static Shape,
    values: Arc<[Value]>,
}

impl Record {
    /// Builds a record of the model `name` from its field values.
    pub fn new(name: &str, fields: BTreeMap<String, Value>) -> Self {
        let mut names = Vec::with_capacity(fields.len());
        let mut values = Vec::with_capacity(fields.len());
        for (field, value) in fields {
            names.push(Arc::from(field));
            values.push(value);
        }
        Record {
            shape: Shape::shared(name, names),
            values: values.into(),
        }
    }

    /// A record of `shape` holding `values`, one per field of the shape and in its order.
    pub(crate) fn from_parts(shape: &'static Shape, values: Arc<[Value]>) -> Self {
        debug_assert_eq!(shape.fields.len(), values.len());
        Record { shape, values }
    }

    /// Its shape's place, which no other shape has while the process runs (shapes are kept).
    #[inline]
    pub(crate) fn shape_id(&self) -> usize {
        std::ptr::from_ref(self.shape) as usize
    }

    /// The name of the model.
    pub fn name(&self) -> &str {
        &self.shape.name
    }

    /// How many fields the record has.
    pub fn len(&self) -> usize {
        self.values.len()
    }

    /// `true` for a record of a model without fields.
    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    /// The value of the field `field`.
    #[inline]
    pub fn get(&self, field: &str) -> Option<&Value> {
        self.shape.find(field).map(|at| &self.values[at])
    }

    /// The value of the field `field`, to change it. A record another value still shares is
    /// copied first, so the change stays with this holder.
    #[inline]
    pub fn get_mut(&mut self, field: &str) -> Option<&mut Value> {
        let at = self.shape.find(field)?;
        Some(&mut self.values_mut()[at])
    }

    /// The fields and their values, in the order of the field names.
    pub fn fields(&self) -> impl Iterator<Item = (&str, &Value)> {
        self.shape
            .fields
            .iter()
            .map(|name| &**name)
            .zip(self.values.iter())
    }

    /// The field values, in the order of the field names.
    pub fn values(&self) -> &[Value] {
        &self.values
    }

    #[inline]
    pub(crate) fn shape(&self) -> &'static Shape {
        self.shape
    }

    /// The field values, unshared.
    #[inline]
    pub(crate) fn values_mut(&mut self) -> &mut [Value] {
        if Arc::get_mut(&mut self.values).is_none() {
            if crate::dict::python_rules_running() {
                // SAFETY: see `one_object`.
                return unsafe { &mut *(Arc::as_ptr(&self.values) as *mut [Value]) };
            }
            self.values = self.values.iter().cloned().collect();
        }
        Arc::get_mut(&mut self.values).expect("the values were just unshared")
    }

    /// A record of the same kind with values of its own.
    pub(crate) fn duplicate(&self) -> Record {
        Record {
            shape: self.shape,
            values: self.values.iter().cloned().collect(),
        }
    }

    /// `true` when both are the very same record, not merely equal ones.
    pub(crate) fn same(&self, other: &Record) -> bool {
        Arc::ptr_eq(&self.values, &other.values)
    }
}

/// How objects of the program's classes are told apart, in a program read by Python's rules.
#[derive(Clone, Default)]
pub(crate) struct Kinds {
    /// Classes whose objects are equal only to themselves: no dataclass, no `__eq__`.
    by_object: std::collections::HashSet<String>,
    /// Classes with an `__eq__` of their own: the fields it compares, or `None` when it does
    /// more than compare fields.
    by_fields: std::collections::HashMap<String, Option<Vec<String>>>,
    /// The object behind each map key that stands for one (`map_keys.rs`).
    pub(crate) keys: Arc<std::sync::Mutex<std::collections::HashMap<String, Value>>>,
}

/// What an object is told apart by.
pub(crate) enum Identity {
    Object,
    Value,
    Fields(Vec<String>),
    Unknown,
}

impl Kinds {
    fn of(&self, class: &str) -> Identity {
        if self.by_object.contains(class) {
            return Identity::Object;
        }
        // `Decimal("1.0")` is `Decimal("1.00")`: the number without the zeros at its end
        // (`pylib.py` keeps it beside the one that is shown).
        if class == "__pl_decimal_Decimal" {
            return Identity::Fields(vec!["kn".to_string(), "ke".to_string()]);
        }
        match self.by_fields.get(class) {
            None => Identity::Value,
            Some(Some(fields)) => Identity::Fields(fields.clone()),
            Some(None) => Identity::Unknown,
        }
    }
}

thread_local! {
    static KINDS: std::cell::RefCell<Arc<Kinds>> = std::cell::RefCell::new(Arc::default());
}

/// What objects of `class` are told apart by.
pub(crate) fn identity(class: &str) -> Identity {
    KINDS.with(|k| k.borrow().of(class))
}

thread_local! {
    /// Whether the program has made a secret value.
    static SECRET_MADE: Cell<bool> = const { Cell::new(false) };
}

pub(crate) fn note_secret(made: bool) {
    SECRET_MADE.with(|s| s.set(made));
}

/// Where a list, a map or a record is kept: what tells one object from an equal one.
pub(crate) fn address(v: &Value) -> Option<usize> {
    match v {
        Value::List(l) if !l.is_plain() => Some(l.address()),
        Value::Map(m) => Some(Arc::as_ptr(m) as usize),
        Value::Model(r) => Some(Arc::as_ptr(&r.values) as *const u8 as usize),
        _ => None,
    }
}

/// `how`: `true` by the object, a list of names by those fields, `()` by an `__eq__` that
/// does more than compare fields.
pub(crate) fn tell_apart(class: &str, how: &Value) {
    KINDS.with(|k| {
        let mut k = k.borrow_mut();
        let kinds = Arc::make_mut(&mut k);
        match how {
            Value::Bool(true) => {
                kinds.by_object.insert(class.to_string());
            }
            Value::List(names) => {
                let names = names.iter().map(|n| n.to_string()).collect();
                kinds.by_fields.insert(class.to_string(), Some(names));
            }
            Value::Unit => {
                kinds.by_fields.insert(class.to_string(), None);
            }
            _ => {}
        }
    });
}

/// For the threads of a parallel loop: what the program's own thread has.
pub(crate) fn kinds() -> Arc<Kinds> {
    KINDS.with(|k| k.borrow().clone())
}

pub(crate) fn set_kinds(kinds: Arc<Kinds>) {
    // What was there is dropped outside the borrow: it may hold objects.
    drop(KINDS.with(|k| k.replace(kinds)));
}

/// The error for two objects a collection cannot compare.
fn own_equality(class: &str) -> LangError {
    LangError::RuntimeError(format!(
        "The `__eq__` of `{class}` does more than compare fields, and it is not called for objects inside a collection, a set or a dict key: compare the objects one by one (`any(x == y for y in ys)`)"
    ))
}

/// The fields `kind` compares of two records of one class, as positions.
fn compared(record: &Record, fields: &[String]) -> Vec<usize> {
    fields
        .iter()
        .filter_map(|f| record.shape.fields.iter().position(|n| **n == **f))
        .collect()
}

impl PartialEq for Record {
    fn eq(&self, other: &Record) -> bool {
        if Arc::ptr_eq(&self.values, &other.values) {
            return true;
        }
        if crate::dict::python_rules_running() {
            match identity(&self.shape.name) {
                Identity::Object => return false,
                Identity::Fields(f) if self.shape.name == other.shape.name => {
                    let (a, b) = (compared(self, &f), compared(other, &f));
                    return a
                        .iter()
                        .zip(&b)
                        .all(|(x, y)| self.values[*x] == other.values[*y]);
                }
                _ => {}
            }
        }
        (std::ptr::eq(self.shape, other.shape)
            || (self.shape.name == other.shape.name && self.shape.fields == other.shape.fields))
            && self.values == other.values
    }
}

impl Record {
    /// What the record is as a map key: its parts by value, or the object itself.
    pub(crate) fn key_parts(&self) -> Result<Option<Vec<Value>>, LangError> {
        Ok(match identity(&self.shape.name) {
            Identity::Object => None,
            Identity::Value => Some(self.values.to_vec()),
            Identity::Fields(f) => Some(
                compared(self, &f)
                    .into_iter()
                    .map(|at| self.values[at].clone())
                    .collect(),
            ),
            Identity::Unknown => return Err(own_equality(&self.shape.name)),
        })
    }
}

impl Value {
    /// Builds a [`Value::List`] from its items.
    pub fn list(items: Vec<Value>) -> Self {
        Value::List(List::new(items))
    }

    /// Builds a [`Value::Map`] from its entries.
    pub fn map(entries: impl Into<Dict>) -> Self {
        Value::Map(Arc::new(entries.into()))
    }

    /// Returns `true` if the value is directly wrapped in [`Value::Secret`].
    pub fn is_secret(&self) -> bool {
        matches!(self, Value::Secret(_))
    }

    /// Returns `true` if the value is or recursively contains a [`Value::Secret`].
    pub fn contains_secret(&self) -> bool {
        // A list that holds itself has no end to look for; no program has made a secret.
        if crate::dict::python_rules_running() && !SECRET_MADE.with(Cell::get) {
            return matches!(self, Value::Secret(_));
        }
        match self {
            Value::Secret(_) => true,
            Value::List(items) => match items.view() {
                ListView::Any(values) => values.iter().any(|v| v.contains_secret()),
                _ => false,
            },
            Value::Map(map) => map.values().any(|v| v.contains_secret()),
            Value::Model(record) => record.values().iter().any(|v| v.contains_secret()),
            _ => false,
        }
    }

    /// Returns the dimensional vector of numeric/quantity values (`SCALAR` for `Int`/`Float`).
    pub fn dim(&self) -> Option<DimVec> {
        match self {
            Value::Int(_) | Value::Float(_) => Some(DimVec::SCALAR),
            Value::Qty { dim, .. } => Some(*dim),
            Value::Secret(inner) => inner.dim(),
            _ => None,
        }
    }

    /// Converts this value into a user-facing string, rejecting [`Value::Secret`] values.
    pub fn to_observable_string(&self, context: &str) -> Result<String, LangError> {
        if self.contains_secret() {
            return Err(LangError::SecretLeak(format!(
                "Cannot expose secret value in {context}"
            )));
        }
        Ok(self.to_string())
    }

    /// Extracts an `i64` for integer UI bindings (like `Slider`).
    pub fn as_i64(&self) -> Result<i64, LangError> {
        match self {
            Value::Int(n) => Ok(*n),
            Value::Float(f) => Ok(*f as i64),
            Value::Qty { raw, .. } => Ok(*raw as i64),
            Value::Secret(_) => Err(LangError::SecretLeak(
                "Cannot expose secret value as integer UI binding".into(),
            )),
            other => Err(LangError::RuntimeError(format!(
                "Expected integer value, found {}",
                crate::stdlib::type_name(other)
            ))),
        }
    }

    /// Extracts an `f64` for numeric UI bindings (like `Progress`).
    pub fn as_f64(&self) -> Result<f64, LangError> {
        match self {
            Value::Int(n) => Ok(*n as f64),
            Value::Float(f) => Ok(*f),
            Value::Qty { raw, .. } => Ok(*raw),
            Value::Secret(_) => Err(LangError::SecretLeak(
                "Cannot expose secret value as numeric UI binding".into(),
            )),
            other => Err(LangError::RuntimeError(format!(
                "Expected numeric value, found {}",
                crate::stdlib::type_name(other)
            ))),
        }
    }

    /// The truth of a control-flow condition: a Bool, a number other than zero, or a
    /// non-empty String, List or Map is true. The empty value `()` is false and a record
    /// is true, so that `if not found:` and `if node:` read as they do in Python
    /// (docs/DESIGN_V24.md).
    pub fn as_bool(&self) -> Result<bool, LangError> {
        match self {
            Value::Bool(b) => Ok(*b),
            Value::Int(n) => Ok(*n != 0),
            Value::Float(f) => Ok(*f != 0.0),
            Value::Str(s) => Ok(!s.is_empty()),
            Value::List(items) => Ok(!items.is_empty()),
            Value::Map(map) => Ok(!map.is_empty()),
            Value::Unit => Ok(false),
            Value::Model(r) => Ok(!matches!(decimal_of(r), Some((Value::Int(0), _)))),
            Value::Big(_) => Ok(true),
            Value::Secret(_) => Err(LangError::SecretLeak(
                "Cannot branch on secret value".into(),
            )),
            other => Err(LangError::RuntimeError(format!(
                "Expected a condition (Bool, number, String, List or Map), found {}",
                crate::stdlib::type_name(other)
            ))),
        }
    }
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Only where names share their objects can a list hold itself.
        if let (true, Some(at)) = (crate::dict::python_rules_ever(), address(self)) {
            if !crate::pyrt::showing(at) {
                return f.write_str("...");
            }
            let done = self.write_whole(f);
            crate::pyrt::shown_whole();
            return done;
        }
        self.write_whole(f)
    }
}

impl Value {
    fn write_whole(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Value::Int(n) => write!(f, "{n}"),
            Value::Big(b) => write!(f, "{b}"),
            Value::Float(x) => write!(f, "{x}"),
            Value::Bool(b) => write!(f, "{b}"),
            Value::Str(s) => write!(f, "{s}"),
            Value::Unit => write!(f, "()"),
            Value::Qty { raw, label, .. } => {
                let clean = if *raw == 0.0 { 0.0 } else { *raw };
                write!(f, "{clean} {label}")
            }
            Value::List(items) => {
                f.write_str("[")?;
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        f.write_str(", ")?;
                    }
                    fmt_nested_value(&item, f)?;
                }
                f.write_str("]")
            }
            Value::Map(map) => {
                f.write_str("{")?;
                for (i, (k, v)) in map.iter().enumerate() {
                    if i > 0 {
                        f.write_str(", ")?;
                    }
                    if crate::map_keys::is_plain(k) {
                        write!(f, "{k:?}: ")?;
                    } else {
                        fmt_nested_value(&crate::map_keys::value_of(k), f)?;
                        f.write_str(": ")?;
                    }
                    fmt_nested_value(v, f)?;
                }
                f.write_str("}")
            }
            Value::Model(record) => {
                write!(f, "{} {{", record.name())?;
                for (i, (k, v)) in record.fields().enumerate() {
                    if i > 0 {
                        f.write_str(", ")?;
                    } else {
                        f.write_str(" ")?;
                    }
                    write!(f, "{k}: ")?;
                    fmt_nested_value(v, f)?;
                }
                if !record.is_empty() {
                    f.write_str(" ")?;
                }
                f.write_str("}")
            }
            Value::Secret(_) => f.write_str("<secret>"),
        }
    }
}

fn fmt_nested_value(val: &Value, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    match val {
        Value::Str(s) => write!(f, "{s:?}"),
        other => write!(f, "{other}"),
    }
}

/// Formats a [`DimVec`] into a human-readable unit string (e.g. `"Meter/Second"`).
pub fn format_dim(dim: DimVec) -> String {
    if dim.is_scalar() {
        return "Scalar".to_string();
    }
    const NAMES: [&str; 7] = [
        "Meter", "Kilogram", "Second", "Ampere", "Kelvin", "USD", "Byte",
    ];
    let mut num = Vec::new();
    let mut den = Vec::new();
    for (i, &exp) in dim.0.iter().enumerate() {
        if exp > 0 {
            if exp == 1 {
                num.push(NAMES[i].to_string());
            } else {
                num.push(format!("{}^{}", NAMES[i], exp));
            }
        } else if exp < 0 {
            let abs = -exp;
            if abs == 1 {
                den.push(NAMES[i].to_string());
            } else {
                den.push(format!("{}^{}", NAMES[i], abs));
            }
        }
    }
    let num_str = if num.is_empty() {
        "1".to_string()
    } else {
        num.join("*")
    };
    if den.is_empty() {
        num_str
    } else {
        format!("{}/{}", num_str, den.join("*"))
    }
}

/// Looks up a physical/currency unit literal name and returns `(DimVec, canonical_label)`.
pub fn resolve_unit_name(name: &str) -> Option<(DimVec, &'static str)> {
    match name {
        "Meter" | "Meters" | "Metre" | "m" => Some((DimVec::METER, "Meter")),
        "Kilogram" | "Kilograms" | "kg" => Some((DimVec::KILOGRAM, "Kilogram")),
        "Second" | "Seconds" | "Saniye" | "s" => Some((DimVec::SECOND, "Second")),
        "Ampere" | "Amperes" | "Amper" | "A" => Some((DimVec::AMPERE, "Ampere")),
        "Kelvin" | "K" => Some((DimVec::KELVIN, "Kelvin")),
        "USD" | "Usd" | "Dolar" => Some((DimVec::USD, "USD")),
        "Byte" | "Bytes" | "Bayt" => Some((DimVec::BYTE, "Byte")),
        _ => None,
    }
}

/// `l op r` of two Ints that does not fit in one: a whole number past 64 bits under
/// Python's rules, an error under Ahsare's.
#[cold]
#[inline(never)]
fn int_overflow(op: &str, l: i64, r: i64) -> Result<Value, LangError> {
    if !crate::dict::python_rules_running() {
        return Err(LangError::RuntimeError("Integer overflow".into()));
    }
    big_arith(op, &Value::Int(l), &Value::Int(r))
}

/// A whole number of any size as a [`crate::bigint::Big`], when `v` is one.
pub(crate) fn as_big(v: &Value) -> Option<std::borrow::Cow<'_, crate::bigint::Big>> {
    match v {
        Value::Int(n) => Some(std::borrow::Cow::Owned(crate::bigint::Big::from_i64(*n))),
        Value::Bool(b) => Some(std::borrow::Cow::Owned(crate::bigint::Big::from_i64(
            i64::from(*b),
        ))),
        Value::Big(b) => Some(std::borrow::Cow::Borrowed(b)),
        _ => None,
    }
}

/// A whole number past 64 bits as a Float: Python's `OverflowError` past the largest.
pub(crate) fn big_to_float(b: &crate::bigint::Big) -> Result<f64, LangError> {
    b.to_f64().ok_or_else(|| {
        LangError::RuntimeError("OverflowError: int too large to convert to float".into())
    })
}

/// `+ - * / %` with a whole number past 64 bits, `/` and `%` cutting toward zero as they do
/// on Ints; with a Float, a Float.
#[cold]
#[inline(never)]
fn big_arith(op: &str, l: &Value, r: &Value) -> Result<Value, LangError> {
    // `big / n`: Python divides whole numbers exactly and rounds once. A `.py` program's `/`
    // makes its right side a Float, so a whole Float a Float holds exactly is read as the
    // whole number it came from.
    if let ("/", Value::Big(a), Value::Float(x)) = (op, l, r) {
        if x.fract() == 0.0 && x.abs() <= MAX_EXACT && *x != 0.0 {
            return big_true_div(a, &crate::bigint::Big::from_i64(*x as i64));
        }
    }
    if let (Value::Float(_), _) | (_, Value::Float(_)) = (l, r) {
        if whole_by_float_zero(op, l, r) {
            return Err(LangError::RuntimeError("Division by zero".into()));
        }
        let f = |v: &Value| match v {
            Value::Float(x) => Ok(*x),
            other => big_to_float(&as_big(other).expect("a whole number")),
        };
        return eval_float_arith(op, f(l)?, f(r)?);
    }
    // Up to 127 bits the machine's own 128-bit steps do it: no digits are kept apart.
    let small = |v: &Value| match v {
        Value::Int(n) => Some(i128::from(*n)),
        Value::Bool(b) => Some(i128::from(*b)),
        Value::Big(b) => b.to_i128(),
        _ => None,
    };
    if let (Some(x), Some(y)) = (small(l), small(r)) {
        let done = match op {
            "+" => x.checked_add(y),
            "-" => x.checked_sub(y),
            "*" => x.checked_mul(y),
            "/" if y != 0 => x.checked_div(y),
            "%" if y != 0 => x.checked_rem(y),
            _ => None,
        };
        if let Some(n) = done {
            return Ok(match i64::try_from(n) {
                Ok(n) => Value::Int(n),
                Err(_) => Value::Big(std::sync::Arc::new(crate::bigint::Big::from_i128(n))),
            });
        }
    }
    let (Some(a), Some(b)) = (as_big(l), as_big(r)) else {
        return Err(LangError::RuntimeError(format!(
            "Cannot apply `{op}` to these values"
        )));
    };
    Ok(match op {
        "+" => a.add(&b),
        "-" => a.sub(&b),
        "*" => a.mul(&b),
        "/" => {
            a.div_mod_trunc(&b)
                .ok_or_else(|| LangError::RuntimeError("Division by zero".into()))?
                .0
        }
        _ => {
            a.div_mod_trunc(&b)
                .ok_or_else(|| LangError::RuntimeError("Modulo by zero".into()))?
                .1
        }
    }
    .into_value())
}

/// 2^53: every whole number up to it is a Float exactly.
const MAX_EXACT: f64 = 9_007_199_254_740_992.0;

/// `a / b` of whole numbers, rounded once to the nearest Float, as Python's `int / int`.
fn big_true_div(a: &crate::bigint::Big, b: &crate::bigint::Big) -> Result<Value, LangError> {
    let negative = a.is_negative() != b.is_negative();
    let (a, b) = (a.abs(), b.abs());
    // Enough bits in the quotient for one rounding: 55 and a last bit for what is left.
    let shift = (55 + b.bit_length()).saturating_sub(a.bit_length());
    let (q, r) = a
        .shl(shift)
        .div_mod_floor(&b)
        .ok_or_else(|| LangError::RuntimeError("ZeroDivisionError: division by zero".into()))?;
    let q = q
        .shl(1)
        .add(&crate::bigint::Big::from_i64(i64::from(!r.is_zero())));
    let too_large = || {
        LangError::RuntimeError(
            "OverflowError: integer division result too large for a float".into(),
        )
    };
    let mut x = q.to_f64().ok_or_else(too_large)?;
    // Back by the shift, in steps a Float takes exactly.
    let mut left = shift + 1;
    while left > 0 {
        let step = left.min(1000);
        x /= 2f64.powi(step as i32);
        left -= step;
    }
    if x.is_infinite() {
        return Err(too_large());
    }
    Ok(Value::Float(if negative { -x } else { x }))
}

/// Evaluates unary negation `-val`.
pub fn eval_neg(val: Value) -> Result<Value, LangError> {
    match val {
        Value::Secret(inner) => Ok(Value::Secret(Box::new(eval_neg(*inner)?))),
        Value::Int(n) if n == i64::MIN && crate::dict::python_rules_running() => {
            Ok(crate::bigint::Big::from_i64(n).neg().into_value())
        }
        Value::Big(b) => Ok(b.neg().into_value()),
        Value::Int(n) => n
            .checked_neg()
            .map(Value::Int)
            .ok_or_else(|| LangError::RuntimeError("Integer overflow on negation".into())),
        Value::Float(f) => Ok(Value::Float(-f)),
        Value::Bool(b) if crate::dict::python_rules_running() => Ok(Value::Int(-i64::from(b))),
        Value::Qty { raw, dim, label } => Ok(Value::Qty {
            raw: -raw,
            dim,
            label,
        }),
        other => Err(LangError::RuntimeError(format!(
            "Cannot negate value {}",
            crate::stdlib::type_name(&other)
        ))),
    }
}

/// Evaluates unary logical NOT `not val` / `değil val`.
pub fn eval_not(val: Value) -> Result<Value, LangError> {
    match val {
        Value::Secret(inner) => Ok(Value::Secret(Box::new(eval_not(*inner)?))),
        other => match other.as_bool() {
            Ok(b) => Ok(Value::Bool(!b)),
            Err(_) => Err(LangError::RuntimeError(format!(
                "Cannot apply logical `not` to {}",
                crate::stdlib::type_name(&other)
            ))),
        },
    }
}

/// Evaluates binary arithmetic (`+`, `-`, `*`, `/`, `%`) with dimensional checking.
pub fn eval_arith(op: &str, left: Value, right: Value) -> Result<Value, LangError> {
    if left.is_secret() || right.is_secret() {
        let l = match left {
            Value::Secret(inner) => *inner,
            other => other,
        };
        let r = match right {
            Value::Secret(inner) => *inner,
            other => other,
        };
        return Ok(Value::Secret(Box::new(eval_arith(op, l, r)?)));
    }

    // To Python a Bool is the number 0 or 1: `hits += x == y`, `"-" * (n > 1)`.
    if (matches!(left, Value::Bool(_)) || matches!(right, Value::Bool(_)))
        && crate::dict::python_rules_running()
    {
        let number = |v: Value| match v {
            Value::Bool(b) => Value::Int(i64::from(b)),
            other => other,
        };
        return eval_arith(op, number(left), number(right));
    }

    if let Some(result) = crate::stdlib::sequence_arith(op, &left, &right) {
        return result;
    }

    match (op, left, right) {
        // String concatenation for `+`
        ("+", Value::Str(mut l), Value::Str(r)) => {
            l.push_str(&r);
            Ok(Value::Str(l))
        }

        // Int x Int
        ("+", Value::Int(l), Value::Int(r)) => l
            .checked_add(r)
            .map_or_else(|| int_overflow(op, l, r), |v| Ok(Value::Int(v))),
        ("-", Value::Int(l), Value::Int(r)) => l
            .checked_sub(r)
            .map_or_else(|| int_overflow(op, l, r), |v| Ok(Value::Int(v))),
        ("*", Value::Int(l), Value::Int(r)) => l
            .checked_mul(r)
            .map_or_else(|| int_overflow(op, l, r), |v| Ok(Value::Int(v))),
        ("/", Value::Int(l), Value::Int(r)) => {
            if r == 0 {
                Err(LangError::RuntimeError("Division by zero".into()))
            } else {
                l.checked_div(r)
                    .map_or_else(|| int_overflow(op, l, r), |v| Ok(Value::Int(v)))
            }
        }
        ("%", Value::Int(l), Value::Int(r)) => {
            if r == 0 {
                Err(LangError::RuntimeError("Modulo by zero".into()))
            } else {
                l.checked_rem(r)
                    .map_or_else(|| int_overflow(op, l, r), |v| Ok(Value::Int(v)))
            }
        }
        // A whole number past 64 bits (docs/DESIGN_V89.md).
        (
            "+" | "-" | "*" | "/" | "%",
            l @ Value::Big(_),
            r @ (Value::Int(_) | Value::Big(_) | Value::Float(_)),
        )
        | ("+" | "-" | "*" | "/" | "%", l @ (Value::Int(_) | Value::Float(_)), r @ Value::Big(_)) => {
            big_arith(op, &l, &r)
        }

        // Float / mixed Int-Float scalars
        ("+" | "-" | "*" | "/" | "%", Value::Float(l), Value::Int(r)) => {
            eval_float_arith(op, l, r as f64)
        }
        ("+" | "-" | "*" | "/" | "%", Value::Int(l), Value::Float(r)) => {
            if op == "/" && r == 0.0 {
                return Err(LangError::RuntimeError("Division by zero".into()));
            }
            eval_float_arith(op, l as f64, r)
        }
        ("+" | "-" | "*" | "/" | "%", Value::Float(l), Value::Float(r)) => {
            eval_float_arith(op, l, r)
        }

        // Qty + Qty / Qty - Qty
        (
            "+" | "-",
            Value::Qty {
                raw: lr,
                dim: ld,
                label,
            },
            Value::Qty {
                raw: rr, dim: rd, ..
            },
        ) => {
            if ld != rd {
                return Err(LangError::DimensionMismatch {
                    left: ld,
                    right: rd,
                    op: op.to_string(),
                });
            }
            let raw = if op == "+" { lr + rr } else { lr - rr };
            Ok(Value::Qty {
                raw,
                dim: ld,
                label,
            })
        }

        // Qty +/- Scalar mismatch (unless Qty itself is scalar)
        ("+" | "-", Value::Qty { dim: ld, .. }, Value::Int(_) | Value::Float(_))
            if !ld.is_scalar() =>
        {
            Err(LangError::DimensionMismatch {
                left: ld,
                right: DimVec::SCALAR,
                op: op.to_string(),
            })
        }
        ("+" | "-", Value::Int(_) | Value::Float(_), Value::Qty { dim: rd, .. })
            if !rd.is_scalar() =>
        {
            Err(LangError::DimensionMismatch {
                left: DimVec::SCALAR,
                right: rd,
                op: op.to_string(),
            })
        }
        (
            op_s @ ("+" | "-"),
            Value::Qty {
                raw: lr, dim: ld, ..
            },
            Value::Int(r),
        ) if ld.is_scalar() => eval_float_arith(op_s, lr, r as f64),
        (
            op_s @ ("+" | "-"),
            Value::Qty {
                raw: lr, dim: ld, ..
            },
            Value::Float(r),
        ) if ld.is_scalar() => eval_float_arith(op_s, lr, r),

        // Qty * Qty / Qty / Qty
        (
            "*",
            Value::Qty {
                raw: lr, dim: ld, ..
            },
            Value::Qty {
                raw: rr, dim: rd, ..
            },
        ) => {
            let dim = ld.checked_mul_dims(rd).ok_or_else(dim_overflow_error)?;
            let raw = lr * rr;
            if dim.is_scalar() {
                Ok(Value::Float(raw))
            } else {
                Ok(Value::Qty {
                    raw,
                    dim,
                    label: format_dim(dim),
                })
            }
        }
        (
            "/",
            Value::Qty {
                raw: lr, dim: ld, ..
            },
            Value::Qty {
                raw: rr, dim: rd, ..
            },
        ) => {
            if rr == 0.0 {
                return Err(LangError::RuntimeError("Division by zero".into()));
            }
            let dim = ld.checked_div_dims(rd).ok_or_else(dim_overflow_error)?;
            let raw = lr / rr;
            if dim.is_scalar() {
                Ok(Value::Float(raw))
            } else {
                Ok(Value::Qty {
                    raw,
                    dim,
                    label: format_dim(dim),
                })
            }
        }

        // Scalar * Qty / Qty * Scalar / Qty / Scalar / Scalar / Qty
        ("*", Value::Qty { raw, dim, label }, Value::Int(s)) => Ok(Value::Qty {
            raw: raw * (s as f64),
            dim,
            label,
        }),
        ("*", Value::Qty { raw, dim, label }, Value::Float(s)) => Ok(Value::Qty {
            raw: raw * s,
            dim,
            label,
        }),
        ("*", Value::Int(s), Value::Qty { raw, dim, label }) => Ok(Value::Qty {
            raw: (s as f64) * raw,
            dim,
            label,
        }),
        ("*", Value::Float(s), Value::Qty { raw, dim, label }) => Ok(Value::Qty {
            raw: s * raw,
            dim,
            label,
        }),
        ("/", Value::Qty { raw, dim, label }, Value::Int(s)) => {
            if s == 0 {
                return Err(LangError::RuntimeError("Division by zero".into()));
            }
            Ok(Value::Qty {
                raw: raw / (s as f64),
                dim,
                label,
            })
        }
        ("/", Value::Qty { raw, dim, label }, Value::Float(s)) => {
            if s == 0.0 {
                return Err(LangError::RuntimeError("Division by zero".into()));
            }
            Ok(Value::Qty {
                raw: raw / s,
                dim,
                label,
            })
        }
        ("/", Value::Int(s), Value::Qty { raw, dim, .. }) => {
            if raw == 0.0 {
                return Err(LangError::RuntimeError("Division by zero".into()));
            }
            let new_dim = DimVec::SCALAR
                .checked_div_dims(dim)
                .ok_or_else(dim_overflow_error)?;
            Ok(Value::Qty {
                raw: (s as f64) / raw,
                dim: new_dim,
                label: format_dim(new_dim),
            })
        }
        ("/", Value::Float(s), Value::Qty { raw, dim, .. }) => {
            if raw == 0.0 {
                return Err(LangError::RuntimeError("Division by zero".into()));
            }
            let new_dim = DimVec::SCALAR
                .checked_div_dims(dim)
                .ok_or_else(dim_overflow_error)?;
            Ok(Value::Qty {
                raw: s / raw,
                dim: new_dim,
                label: format_dim(new_dim),
            })
        }

        // `fmt % args` of a Python program, the format held in a name.
        ("%", Value::Str(f), r) if crate::dict::python_rules_running() => {
            crate::pyfmt::percent(f.as_str(), &r).map(|s| Value::Str(crate::Text::from(s)))
        }
        ("+" | "-", Value::Map(l), Value::Map(r)) if crate::pyrt::both_counters(&l, &r) => {
            crate::pyrt::counters(op, &l, &r)
        }
        (op_s, l, r) => Err(LangError::RuntimeError(format!(
            "Cannot apply `{op_s}` to {} and {}",
            crate::stdlib::type_name(&l),
            crate::stdlib::type_name(&r)
        ))),
    }
}

pub(crate) fn dim_overflow_error() -> LangError {
    LangError::RuntimeError(
        "Dimension exponent overflow (unit exponents must fit in -128..=127)".into(),
    )
}

fn eval_float_arith(op: &str, l: f64, r: f64) -> Result<Value, LangError> {
    match op {
        "+" => Ok(Value::Float(l + r)),
        "-" => Ok(Value::Float(l - r)),
        "*" => Ok(Value::Float(l * r)),
        "/" => {
            if r == 0.0 {
                Err(float_by_zero("Division by zero", "float division by zero"))
            } else {
                Ok(Value::Float(l / r))
            }
        }
        "%" => {
            if r == 0.0 {
                Err(float_by_zero("Modulo by zero", "float modulo by zero"))
            } else {
                Ok(Value::Float(l % r))
            }
        }
        _ => unreachable!(),
    }
}

/// The error of a Float divided by zero: Python's words under Python's rules
/// (docs/DESIGN_V187.md), Ahsare's otherwise.
#[cold]
fn float_by_zero(ahsare: &str, python: &str) -> LangError {
    LangError::RuntimeError(if crate::dict::python_rules_running() {
        format!("ZeroDivisionError: {python}")
    } else {
        ahsare.to_string()
    })
}

/// Whether `l / r` divides a whole number by the zero a `.py` program's `/` made a Float:
/// Python says `division by zero` of `1 / 0` (docs/DESIGN_V187.md).
fn whole_by_float_zero(op: &str, l: &Value, r: &Value) -> bool {
    op == "/"
        && matches!(r, Value::Float(x) if *x == 0.0)
        && matches!(l, Value::Int(_) | Value::Big(_) | Value::Bool(_))
}

/// `f(op, l, r)` for an Int and a Float (`int_left` says which is `l`): arithmetic always, a
/// comparison while the Int is a Float exactly; past that [`eval_cmp`] compares exactly.
#[inline(always)]
fn int_float<T>(
    op: BinOp,
    i: i64,
    x: f64,
    int_left: bool,
    f: fn(BinOp, f64, f64) -> Option<T>,
) -> Option<T> {
    match op {
        BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge
            if i.unsigned_abs() > EXACT_INT =>
        {
            None
        }
        _ if int_left => f(op, i as f64, x),
        _ => f(op, x, i as f64),
    }
}

/// `l op r` for two plain numbers when the operation succeeds. `None` leaves every other
/// pair of values, `and` / `or`, and every failing operation (overflow, division by zero) to
/// [`eval_arith`] and [`eval_cmp`]; for the pairs it does answer, the answer is theirs.
#[cfg_attr(debug_assertions, inline)]
#[cfg_attr(not(debug_assertions), inline(always))]
pub(crate) fn number_op(op: BinOp, l: &Value, r: &Value) -> Option<Value> {
    // One value at a time: a pair of them is matched through a table.
    match l {
        Value::Int(a) => match r {
            Value::Int(b) => int_op(op, *a, *b),
            Value::Float(b) => int_float(op, *a, *b, true, float_op),
            _ => None,
        },
        Value::Float(a) => match r {
            Value::Float(b) => float_op(op, *a, *b),
            Value::Int(b) => int_float(op, *b, *a, false, float_op),
            _ => None,
        },
        _ => None,
    }
}

#[cfg_attr(debug_assertions, inline)]
#[cfg_attr(not(debug_assertions), inline(always))]
pub(crate) fn int_op(op: BinOp, a: i64, b: i64) -> Option<Value> {
    Some(match op {
        BinOp::Add => Value::Int(a.checked_add(b)?),
        BinOp::Sub => Value::Int(a.checked_sub(b)?),
        BinOp::Mul => Value::Int(a.checked_mul(b)?),
        BinOp::Div if b != 0 => Value::Int(a.checked_div(b)?),
        BinOp::Rem if b != 0 => Value::Int(a.checked_rem(b)?),
        BinOp::Eq => Value::Bool(a == b),
        BinOp::Ne => Value::Bool(a != b),
        BinOp::Lt => Value::Bool(a < b),
        BinOp::Le => Value::Bool(a <= b),
        BinOp::Gt => Value::Bool(a > b),
        BinOp::Ge => Value::Bool(a >= b),
        BinOp::Div | BinOp::Rem | BinOp::And | BinOp::Or => return None,
    })
}

#[inline]
fn float_op(op: BinOp, l: f64, r: f64) -> Option<Value> {
    Some(match op {
        BinOp::Add => Value::Float(l + r),
        BinOp::Sub => Value::Float(l - r),
        BinOp::Mul => Value::Float(l * r),
        BinOp::Div if r != 0.0 => Value::Float(l / r),
        BinOp::Rem if r != 0.0 => Value::Float(l % r),
        BinOp::Eq => Value::Bool(l == r),
        BinOp::Ne => Value::Bool(l != r),
        BinOp::Lt => Value::Bool(l < r),
        BinOp::Le => Value::Bool(l <= r),
        BinOp::Gt => Value::Bool(l > r),
        BinOp::Ge => Value::Bool(l >= r),
        BinOp::Div | BinOp::Rem | BinOp::And | BinOp::Or => return None,
    })
}

/// `a op b` for a comparison of two Ints; `None` for every other operator.
#[cfg_attr(debug_assertions, inline)]
#[cfg_attr(not(debug_assertions), inline(always))]
pub(crate) fn int_cmp(op: BinOp, a: i64, b: i64) -> Option<bool> {
    Some(match op {
        BinOp::Eq => a == b,
        BinOp::Ne => a != b,
        BinOp::Lt => a < b,
        BinOp::Le => a <= b,
        BinOp::Gt => a > b,
        BinOp::Ge => a >= b,
        _ => return None,
    })
}

/// Whether `l op r` holds for two numbers and a comparison: what [`number_op`] answers,
/// without the value around it.
#[cfg_attr(debug_assertions, inline)]
#[cfg_attr(not(debug_assertions), inline(always))]
pub(crate) fn number_cmp(op: BinOp, l: &Value, r: &Value) -> Option<bool> {
    match l {
        Value::Int(a) => match r {
            Value::Int(b) => int_cmp(op, *a, *b),
            // Past 2^53 the exact comparison of `eval_cmp` (a test on the Float: one
            // instruction less than on the Int).
            Value::Float(b) => {
                let x = *a as f64;
                if x.abs() < EXACT_FLOAT {
                    float_cmp(op, x, *b)
                } else {
                    far_int_cmp(op, *a, *b, false)
                }
            }
            _ => None,
        },
        Value::Float(a) => match r {
            Value::Float(b) => float_cmp(op, *a, *b),
            Value::Int(b) => {
                let x = *b as f64;
                if x.abs() < EXACT_FLOAT {
                    float_cmp(op, *a, x)
                } else {
                    far_int_cmp(op, *b, *a, true)
                }
            }
            _ => None,
        },
        _ => None,
    }
}

#[inline]
fn float_cmp(op: BinOp, l: f64, r: f64) -> Option<bool> {
    Some(match op {
        BinOp::Eq => l == r,
        BinOp::Ne => l != r,
        BinOp::Lt => l < r,
        BinOp::Le => l <= r,
        BinOp::Gt => l > r,
        BinOp::Ge => l >= r,
        _ => return None,
    })
}

/// A number or a Bool outside its [`Value`]. The instruction loop carries these between a
/// read and a store: a whole `Value` built in one place and copied to another is written
/// in small pieces and read back in large ones, which the processor waits on.
#[derive(Clone, Copy)]
pub(crate) enum Plain {
    I(i64),
    F(f64),
    B(bool),
}

/// The number or Bool `value` is.
#[cfg_attr(debug_assertions, inline)]
#[cfg_attr(not(debug_assertions), inline(always))]
pub(crate) fn plain_of(value: &Value) -> Option<Plain> {
    match value {
        Value::Int(n) => Some(Plain::I(*n)),
        Value::Float(f) => Some(Plain::F(*f)),
        Value::Bool(b) => Some(Plain::B(*b)),
        _ => None,
    }
}

/// The number or Bool as a whole value.
#[inline(always)]
pub(crate) fn value_of(plain: Plain) -> Value {
    match plain {
        Plain::I(n) => Value::Int(n),
        Plain::F(f) => Value::Float(f),
        Plain::B(b) => Value::Bool(b),
    }
}

/// `*slot = plain`, as [`put`] stores it.
#[cfg_attr(debug_assertions, inline)]
#[cfg_attr(not(debug_assertions), inline(always))]
pub(crate) fn put_plain(slot: &mut Value, plain: Plain) {
    match plain {
        Plain::I(n) => put(slot, Value::Int(n)),
        Plain::F(f) => put(slot, Value::Float(f)),
        Plain::B(b) => put(slot, Value::Bool(b)),
    }
}

/// [`number_op`] with the answer outside a [`Value`].
#[cfg_attr(debug_assertions, inline)]
#[cfg_attr(not(debug_assertions), inline(always))]
pub(crate) fn number_plain(op: BinOp, l: &Value, r: &Value) -> Option<Plain> {
    match l {
        Value::Int(a) => match r {
            Value::Int(b) => int_plain(op, *a, *b),
            Value::Float(b) => int_float(op, *a, *b, true, float_plain),
            _ => None,
        },
        Value::Float(a) => match r {
            Value::Float(b) => float_plain(op, *a, *b),
            Value::Int(b) => int_float(op, *b, *a, false, float_plain),
            _ => None,
        },
        _ => None,
    }
}

/// [`int_op`] with the answer outside a [`Value`].
#[cfg_attr(debug_assertions, inline)]
#[cfg_attr(not(debug_assertions), inline(always))]
pub(crate) fn int_plain(op: BinOp, a: i64, b: i64) -> Option<Plain> {
    Some(match op {
        BinOp::Add => Plain::I(a.checked_add(b)?),
        BinOp::Sub => Plain::I(a.checked_sub(b)?),
        BinOp::Mul => Plain::I(a.checked_mul(b)?),
        BinOp::Div if b != 0 => Plain::I(a.checked_div(b)?),
        BinOp::Rem if b != 0 => Plain::I(a.checked_rem(b)?),
        BinOp::Eq => Plain::B(a == b),
        BinOp::Ne => Plain::B(a != b),
        BinOp::Lt => Plain::B(a < b),
        BinOp::Le => Plain::B(a <= b),
        BinOp::Gt => Plain::B(a > b),
        BinOp::Ge => Plain::B(a >= b),
        BinOp::Div | BinOp::Rem | BinOp::And | BinOp::Or => return None,
    })
}

/// [`float_op`] with the answer outside a [`Value`].
#[cfg_attr(debug_assertions, inline)]
#[cfg_attr(not(debug_assertions), inline(always))]
fn float_plain(op: BinOp, l: f64, r: f64) -> Option<Plain> {
    Some(match op {
        BinOp::Add => Plain::F(l + r),
        BinOp::Sub => Plain::F(l - r),
        BinOp::Mul => Plain::F(l * r),
        BinOp::Div if r != 0.0 => Plain::F(l / r),
        BinOp::Rem if r != 0.0 => Plain::F(l % r),
        BinOp::Eq => Plain::B(l == r),
        BinOp::Ne => Plain::B(l != r),
        BinOp::Lt => Plain::B(l < r),
        BinOp::Le => Plain::B(l <= r),
        BinOp::Gt => Plain::B(l > r),
        BinOp::Ge => Plain::B(l >= r),
        BinOp::Div | BinOp::Rem | BinOp::And | BinOp::Or => return None,
    })
}

/// `*slot op= r` for two numbers, where it stands, when [`number_op`] has an answer for
/// them; `false` leaves the slot as it was.
#[cfg_attr(debug_assertions, inline)]
#[cfg_attr(not(debug_assertions), inline(always))]
pub(crate) fn number_to(slot: &mut Value, op: BinOp, r: Plain) -> bool {
    match (&mut *slot, r) {
        (Value::Int(x), Plain::I(y)) => match int_plain(op, *x, y) {
            Some(Plain::I(n)) => *x = n,
            _ => return false,
        },
        (Value::Float(x), Plain::F(y)) => match float_plain(op, *x, y) {
            Some(Plain::F(f)) => *x = f,
            _ => return false,
        },
        (Value::Float(x), Plain::I(y)) => match float_plain(op, *x, y as f64) {
            Some(Plain::F(f)) => *x = f,
            _ => return false,
        },
        _ => return false,
    }
    true
}

/// Whether `value` owns nothing: a number, a Bool or Unit.
#[cfg_attr(debug_assertions, inline)]
#[cfg_attr(not(debug_assertions), inline(always))]
pub(crate) fn is_plain(value: &Value) -> bool {
    matches!(
        value,
        Value::Int(_) | Value::Float(_) | Value::Bool(_) | Value::Unit
    )
}

/// `*slot = value`. A slot that holds a number, a Bool or Unit is overwritten without a call
/// to free what it held, since it holds nothing to free.
#[cfg_attr(debug_assertions, inline)]
#[cfg_attr(not(debug_assertions), inline(always))]
pub(crate) fn put(slot: &mut Value, value: Value) {
    if is_plain(slot) {
        std::mem::forget(std::mem::replace(slot, value));
    } else {
        *slot = value;
    }
}

/// [`Value::as_bool`] of a value the caller is done with.
#[cfg_attr(debug_assertions, inline)]
#[cfg_attr(not(debug_assertions), inline(always))]
pub(crate) fn truth(value: Value) -> Result<bool, LangError> {
    match value {
        Value::Bool(b) => Ok(b),
        Value::Int(n) => Ok(n != 0),
        other => other.as_bool(),
    }
}

/// A copy of `value`; a number or Bool is copied without a call.
#[cfg_attr(debug_assertions, inline)]
#[cfg_attr(not(debug_assertions), inline(always))]
pub(crate) fn copy_of(value: &Value) -> Value {
    match value {
        Value::Int(n) => Value::Int(*n),
        Value::Float(f) => Value::Float(*f),
        Value::Bool(b) => Value::Bool(*b),
        other => other.clone(),
    }
}

/// Evaluates comparison operators (`==`, `!=`, `<`, `<=`, `>`, `>=`).
pub fn eval_cmp(op: &str, left: Value, right: Value) -> Result<Value, LangError> {
    if left.is_secret() || right.is_secret() {
        let l = match left {
            Value::Secret(inner) => *inner,
            other => other,
        };
        let r = match right {
            Value::Secret(inner) => *inner,
            other => other,
        };
        return match op {
            "==" | "!=" => eval_cmp(op, l, r),
            _ => Err(LangError::SecretLeak(format!(
                "Ordering comparison `{op}` is disallowed on secret values"
            ))),
        };
    }

    match (left, right) {
        (Value::Int(l), Value::Int(r)) => Ok(Value::Bool(cmp_ord(op, l.cmp(&r)))),
        (l @ Value::Big(_), r) | (l, r @ Value::Big(_)) if big_order(&l, &r).is_some() => {
            Ok(Value::Bool(cmp_ord(
                op,
                big_order(&l, &r).unwrap_or(std::cmp::Ordering::Equal),
            )))
        }
        (l, r) if by_python(&l, &r) => python_compare(op, &l, &r, 0).map(Value::Bool),
        (Value::Float(l), Value::Float(r)) => cmp_f64(op, l, r),
        (Value::Int(l), Value::Float(r)) => int_float_cmp(op, l, r, false),
        (Value::Float(l), Value::Int(r)) => int_float_cmp(op, r, l, true),
        (Value::Bool(l), Value::Bool(r)) => match op {
            "==" => Ok(Value::Bool(l == r)),
            "!=" => Ok(Value::Bool(l != r)),
            _ => Err(LangError::RuntimeError(format!(
                "Cannot apply `{op}` to booleans"
            ))),
        },
        (Value::Str(l), Value::Str(r)) => Ok(Value::Bool(cmp_ord(op, l.cmp(&r)))),
        (Value::Unit, Value::Unit) => match op {
            "==" => Ok(Value::Bool(true)),
            "!=" => Ok(Value::Bool(false)),
            _ => Err(LangError::RuntimeError(format!(
                "Cannot apply `{op}` to Unit"
            ))),
        },
        (
            Value::Qty {
                raw: lr, dim: ld, ..
            },
            Value::Qty {
                raw: rr, dim: rd, ..
            },
        ) => {
            if ld != rd {
                return Err(LangError::DimensionMismatch {
                    left: ld,
                    right: rd,
                    op: op.to_string(),
                });
            }
            cmp_f64(op, lr, rr)
        }
        (Value::Qty { dim: ld, .. }, Value::Int(_) | Value::Float(_)) if !ld.is_scalar() => {
            Err(LangError::DimensionMismatch {
                left: ld,
                right: DimVec::SCALAR,
                op: op.to_string(),
            })
        }
        (Value::Int(_) | Value::Float(_), Value::Qty { dim: rd, .. }) if !rd.is_scalar() => {
            Err(LangError::DimensionMismatch {
                left: DimVec::SCALAR,
                right: rd,
                op: op.to_string(),
            })
        }
        (l, r) if decimal_order(&l, &r).is_some() => Ok(Value::Bool(cmp_ord(
            op,
            decimal_order(&l, &r).unwrap_or(std::cmp::Ordering::Equal),
        ))),
        (l, r) => match op {
            "==" => Ok(Value::Bool(l == r)),
            "!=" => Ok(Value::Bool(l != r)),
            _ => {
                if l.contains_secret() || r.contains_secret() {
                    Err(LangError::SecretLeak(format!(
                        "Ordering comparison `{op}` is disallowed on secret values"
                    )))
                } else {
                    Err(LangError::RuntimeError(format!(
                        "Cannot compare {} and {} with `{op}`",
                        crate::stdlib::type_name(&l),
                        crate::stdlib::type_name(&r)
                    )))
                }
            }
        },
    }
}

/// Whether two values are compared as Python compares them: collections and Bools of a
/// program that runs by its rules.
/// How a whole number past 64 bits stands against another number, exactly; `None` for a
/// value that is no number, or a NaN.
pub(crate) fn big_order(l: &Value, r: &Value) -> Option<std::cmp::Ordering> {
    use std::cmp::Ordering;
    let against_float = |b: &crate::bigint::Big, x: f64| -> Option<Ordering> {
        if x.is_nan() {
            return None;
        }
        if x.is_infinite() {
            return Some(if x > 0.0 {
                Ordering::Less
            } else {
                Ordering::Greater
            });
        }
        let whole = crate::bigint::Big::from_f64(x)?;
        Some(b.cmp(&whole).then(if x.fract() > 0.0 {
            Ordering::Less
        } else if x.fract() < 0.0 {
            Ordering::Greater
        } else {
            Ordering::Equal
        }))
    };
    match (l, r) {
        (Value::Float(x), other) => against_float(&*as_big(other)?, *x).map(Ordering::reverse),
        (other, Value::Float(x)) => against_float(&*as_big(other)?, *x),
        _ => Some(as_big(l)?.cmp(&*as_big(r)?)),
    }
}

/// 2^53: every whole number up to it in size is a Float exactly.
const EXACT_INT: u64 = 1 << 53;
/// 2^53 as a Float: an Int whose Float is smaller in size is below 2^53 too.
const EXACT_FLOAT: f64 = EXACT_INT as f64;

/// `i op f` (`f op i` when `flipped`), exactly: an Int past 2^53 is not made a Float first,
/// so `2**53 + 1 == 2.0**53` is false, as in Python (docs/DESIGN_V94.md).
fn int_float_cmp(op: &str, i: i64, f: f64, flipped: bool) -> Result<Value, LangError> {
    if i.unsigned_abs() <= EXACT_INT || f.is_nan() {
        return if flipped {
            cmp_f64(op, f, i as f64)
        } else {
            cmp_f64(op, i as f64, f)
        };
    }
    let order = crate::stdlib::cmp_int_float(i, f);
    Ok(Value::Bool(cmp_ord(
        op,
        if flipped { order.reverse() } else { order },
    )))
}

/// `i op f` (`f op i` when `flipped`) for an Int at least 2^53 in size, exactly; out of line,
/// as such Ints are rare beside a Float.
#[inline(never)]
#[cold]
fn far_int_cmp(op: BinOp, i: i64, f: f64, flipped: bool) -> Option<bool> {
    if f.is_nan() {
        return Some(op == BinOp::Ne);
    }
    let order = crate::stdlib::cmp_int_float(i, f);
    let order = if flipped { order.reverse() } else { order };
    Some(match op {
        BinOp::Eq => order.is_eq(),
        BinOp::Ne => order.is_ne(),
        BinOp::Lt => order.is_lt(),
        BinOp::Le => order.is_le(),
        BinOp::Gt => order.is_gt(),
        BinOp::Ge => order.is_ge(),
        _ => return None,
    })
}

/// `i == f`, exactly.
pub(crate) fn int_float_eq(i: i64, f: f64) -> bool {
    if i.unsigned_abs() <= EXACT_INT {
        return i as f64 == f;
    }
    !f.is_nan() && crate::stdlib::cmp_int_float(i, f) == std::cmp::Ordering::Equal
}

/// A `Decimal` of the library (`pylib.py`): its whole number without the zeros at its end,
/// and the power of ten it stands with.
fn decimal_of(r: &Record) -> Option<(&Value, i64)> {
    if &*r.shape.name != "__pl_decimal_Decimal" {
        return None;
    }
    let field = |name: &str| {
        let at = r.shape.fields.iter().position(|f| **f == *name)?;
        r.values.get(at)
    };
    match field("ke")? {
        Value::Int(e) => Some((field("kn")?, *e)),
        _ => None,
    }
}

/// A number as a whole number and a power of ten, exactly.
fn in_tens(v: &Value) -> Option<(crate::bigint::Big, i64)> {
    use crate::bigint::Big;
    match v {
        Value::Int(n) => Some((Big::from_i64(*n), 0)),
        Value::Bool(b) => Some((Big::from_i64(i64::from(*b)), 0)),
        Value::Big(n) => Some(((**n).clone(), 0)),
        Value::Float(x) if x.is_finite() => {
            // `m * 2^-k` is `m * 5^k` at the power `-k`.
            let (mut m, mut k) = (*x, 0u64);
            while m.fract() != 0.0 {
                m *= 2.0;
                k += 1;
            }
            Some((Big::from_f64(m)?.mul(&Big::from_i64(5).pow(k)), -(k as i64)))
        }
        Value::Model(r) => {
            let (n, e) = decimal_of(r)?;
            Some((in_tens(n)?.0, e))
        }
        _ => None,
    }
}

/// How a `Decimal` stands to another number; `None` when neither is one, or the other is no
/// number.
pub(crate) fn decimal_order(l: &Value, r: &Value) -> Option<std::cmp::Ordering> {
    use std::cmp::Ordering;
    let is = |v: &Value| matches!(v, Value::Model(r) if decimal_of(r).is_some());
    if !is(l) && !is(r) {
        return None;
    }
    // Infinity is past every Decimal.
    match (l, r) {
        (_, Value::Float(x)) if x.is_infinite() => {
            return Some(if *x > 0.0 {
                Ordering::Less
            } else {
                Ordering::Greater
            })
        }
        (Value::Float(x), _) if x.is_infinite() => {
            return Some(if *x > 0.0 {
                Ordering::Greater
            } else {
                Ordering::Less
            })
        }
        _ => {}
    }
    let ((a, ae), (b, be)) = (in_tens(l)?, in_tens(r)?);
    let sign =
        |n: &crate::bigint::Big| i8::from(!n.is_zero()) * if n.is_negative() { -1 } else { 1 };
    let (sa, sb) = (sign(&a), sign(&b));
    if sa != sb || sa == 0 {
        return Some(sa.cmp(&sb));
    }
    // Numbers of different length are told apart without writing out their zeros.
    let size =
        |n: &crate::bigint::Big, e: i64| (n.abs().to_string().len() as i64).saturating_add(e);
    let (la, lb) = (size(&a, ae), size(&b, be));
    if la != lb {
        let longer = la.cmp(&lb);
        return Some(if sa > 0 { longer } else { longer.reverse() });
    }
    let ten = |n: crate::bigint::Big, by: i64| {
        n.mul(&crate::bigint::Big::from_i64(10).pow(by.unsigned_abs()))
    };
    Some(if ae >= be {
        ten(a, ae - be).cmp(&b)
    } else {
        a.cmp(&ten(b, be - ae))
    })
}

/// Whether a value may be asked about as a `Decimal`.
pub(crate) fn is_decimal(v: &Value) -> bool {
    matches!(v, Value::Model(r) if decimal_of(r).is_some())
}

fn by_python(l: &Value, r: &Value) -> bool {
    let kind = |v: &Value| {
        matches!(
            v,
            Value::List(_) | Value::Map(_) | Value::Model(_) | Value::Bool(_)
        )
    };
    kind(l)
        && (kind(r) || matches!((l, r), (Value::Bool(_), Value::Int(_) | Value::Float(_))))
        && crate::dict::python_rules_running()
        || matches!((l, r), (Value::Int(_) | Value::Float(_), Value::Bool(_)))
            && crate::dict::python_rules_running()
}

/// How deep collections inside collections are compared; one that holds itself goes past it.
const COMPARE_DEPTH: usize = if cfg!(target_arch = "wasm32") {
    200
} else {
    1000
};

fn number_of(v: &Value) -> Option<Value> {
    match v {
        Value::Bool(b) => Some(Value::Int(i64::from(*b))),
        Value::Int(_) | Value::Float(_) => Some(v.clone()),
        _ => None,
    }
}

/// `==` and `!=` as Python has them for what is inside a collection too: `[1] == [1.0]`, one
/// object equals itself, and two of different kinds are not equal.
fn python_equal(l: &Value, r: &Value, depth: usize) -> Result<bool, LangError> {
    if depth > COMPARE_DEPTH {
        return Err(LangError::RuntimeError(
            "Maximum call depth exceeded in a comparison".into(),
        ));
    }
    match (l, r) {
        (Value::Int(a), Value::Int(b)) => Ok(a == b),
        (Value::Str(a), Value::Str(b)) => Ok(a == b),
        (Value::List(a), Value::List(b)) => {
            use crate::list::ListView;
            if a.block() == b.block() {
                return Ok(true);
            }
            if a.len() != b.len() || !a.alike(b) {
                return Ok(false);
            }
            match (a.view(), b.view()) {
                (ListView::Int(x), ListView::Int(y)) => return Ok(x == y),
                (ListView::Float(x), ListView::Float(y)) => return Ok(x == y),
                (ListView::Bool(x), ListView::Bool(y)) => return Ok(x == y),
                (ListView::Any(x), ListView::Any(y)) => {
                    for (x, y) in x.iter().zip(y) {
                        if !python_equal(x, y, depth + 1)? {
                            return Ok(false);
                        }
                    }
                    return Ok(true);
                }
                _ => {}
            }
            for (x, y) in a.iter().zip(b.iter()) {
                if !python_equal(&x, &y, depth + 1)? {
                    return Ok(false);
                }
            }
            Ok(true)
        }
        (Value::Map(a), Value::Map(b)) => {
            if Arc::ptr_eq(a, b) {
                return Ok(true);
            }
            if a.len() != b.len() || a.is_set() != b.is_set() {
                return Ok(false);
            }
            for (k, v) in a.iter() {
                match b.get(k) {
                    Some(w) if python_equal(v, w, depth + 1)? => {}
                    _ => return Ok(false),
                }
            }
            Ok(true)
        }
        (Value::Model(a), Value::Model(b)) => {
            if Arc::ptr_eq(&a.values, &b.values) {
                return Ok(true);
            }
            let same_kind = std::ptr::eq(a.shape, b.shape)
                || (a.shape.name == b.shape.name && a.shape.fields == b.shape.fields);
            if !same_kind {
                return Ok(false);
            }
            match identity(&a.shape.name) {
                Identity::Object => return Ok(false),
                Identity::Unknown => return Err(own_equality(&a.shape.name)),
                Identity::Fields(fields) => {
                    for at in compared(a, &fields) {
                        if !python_equal(&a.values[at], &b.values[at], depth + 1)? {
                            return Ok(false);
                        }
                    }
                    return Ok(true);
                }
                Identity::Value => {}
            }
            for (x, y) in a.values.iter().zip(b.values.iter()) {
                if !python_equal(x, y, depth + 1)? {
                    return Ok(false);
                }
            }
            Ok(true)
        }
        (Value::Qty { .. }, Value::Qty { .. }) | (Value::Unit, Value::Unit) => Ok(l == r),
        _ => match (number_of(l), number_of(r)) {
            (Some(a), Some(b)) => Ok(matches!(eval_cmp("==", a, b)?, Value::Bool(true))),
            (None, None) => Ok(l == r),
            _ => Ok(decimal_order(l, r) == Some(std::cmp::Ordering::Equal)),
        },
    }
}

/// A comparison by Python's rules: lists by their first items that differ, a Bool as 0 or 1.
fn python_compare(op: &str, l: &Value, r: &Value, depth: usize) -> Result<bool, LangError> {
    match op {
        "==" => return python_equal(l, r, depth),
        "!=" => return python_equal(l, r, depth).map(|same| !same),
        _ => {}
    }
    // Two sets: whether one lies in the other.
    if let (Value::Map(a), Value::Map(b)) = (l, r) {
        if a.is_set() && b.is_set() {
            let within = |a: &crate::Dict, b: &crate::Dict| {
                a.len() <= b.len() && a.iter().all(|(k, _)| b.contains_key(k))
            };
            return Ok(match op {
                "<=" => within(a, b),
                "<" => a.len() < b.len() && within(a, b),
                ">=" => within(b, a),
                _ => b.len() < a.len() && within(b, a),
            });
        }
    }
    if let (Value::List(a), Value::List(b)) = (l, r) {
        if !a.alike(b) {
            return Err(LangError::RuntimeError(format!(
                "Cannot compare a {} and a {} with `{op}`",
                crate::pyrt::kind_name(l),
                crate::pyrt::kind_name(r)
            )));
        }
        for (x, y) in a.iter().zip(b.iter()) {
            if !python_equal(&x, &y, depth + 1)? {
                return python_compare(op, &x, &y, depth + 1);
            }
        }
        return Ok(cmp_ord(op, a.len().cmp(&b.len())));
    }
    if let (Some(a), Some(b)) = (number_of(l), number_of(r)) {
        return Ok(matches!(eval_cmp(op, a, b)?, Value::Bool(true)));
    }
    if let Some(way) = decimal_order(l, r) {
        return Ok(cmp_ord(op, way));
    }
    if matches!(
        l,
        Value::Map(_) | Value::Model(_) | Value::List(_) | Value::Bool(_)
    ) {
        if l.contains_secret() || r.contains_secret() {
            return Err(LangError::SecretLeak(format!(
                "Ordering comparison `{op}` is disallowed on secret values"
            )));
        }
        return Err(LangError::RuntimeError(format!(
            "Cannot compare {} and {} with `{op}`",
            crate::stdlib::type_name(l),
            crate::stdlib::type_name(r)
        )));
    }
    Ok(matches!(
        eval_cmp(op, l.clone(), r.clone())?,
        Value::Bool(true)
    ))
}

fn cmp_ord(op: &str, ord: std::cmp::Ordering) -> bool {
    match op {
        "==" => ord == std::cmp::Ordering::Equal,
        "!=" => ord != std::cmp::Ordering::Equal,
        "<" => ord == std::cmp::Ordering::Less,
        "<=" => ord != std::cmp::Ordering::Greater,
        ">" => ord == std::cmp::Ordering::Greater,
        ">=" => ord != std::cmp::Ordering::Less,
        _ => unreachable!(),
    }
}

fn cmp_f64(op: &str, l: f64, r: f64) -> Result<Value, LangError> {
    let res = match op {
        "==" => l == r,
        "!=" => l != r,
        "<" => l < r,
        "<=" => l <= r,
        ">" => l > r,
        ">=" => l >= r,
        _ => unreachable!(),
    };
    Ok(Value::Bool(res))
}
