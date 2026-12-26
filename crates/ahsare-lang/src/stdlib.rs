//! Ahsare standard library: collection, string and conversion functions and methods.
//!
//! Names follow the spellings models already know from Python, JavaScript and Rust (`len`,
//! `sorted`, `.join()`, `.starts_with()` / `.startswith()`), so generated code needs neither a
//! hand-written loop nor a lookup. Every function here is pure, rejects `secret` values (an
//! ordering, length or rendering of a secret would leak it) and bounds the size of what it builds.
//! These functions run in the interpreter only; the C99 AOT backend reports them as unsupported.

use std::cmp::Ordering;
use std::collections::BTreeMap;

use crate::list::Items;
use crate::value::{eval_arith, eval_cmp, List, ListView, Value};
use crate::LangError;

/// Standard-library function names. Unlike the core built-ins, a program may define its own
/// function with one of these names; the program's definition then takes precedence.
pub(crate) const STDLIB_FUNCTIONS: &[&str] = &[
    "len",
    "sum",
    "sorted",
    "reversed",
    "int",
    "float",
    "str",
    "gcd",
    "lcm",
    "counts",
    "zip",
    "enumerate",
    "any",
    "all",
    "even",
    "odd",
    "digits",
    "csv",
    "matmul",
    "type",
    "round",
    "floor",
    "ceil",
    "sqrt",
    "sin",
    "cos",
    "tan",
    "asin",
    "acos",
    "atan",
    "atan2",
    "exp",
    "log",
    "log2",
    "log10",
    "hypot",
    "pow",
    "fmt",
    FMT_FN,
    BY_FN,
    MAXBY_FN,
    MINBY_FN,
    UNPACK_FN,
    PAIRS_FN,
    POW_FN,
    CONTRACT_FN,
    FUEL_FN,
    INT_LIST_FN,
    FLAT_FN,
    TALLY_FN,
];

/// Internal name of the function that joins the lists of a list into one: how a
/// comprehension with two `for` clauses is read.
pub(crate) const FLAT_FN: &str = "__flat";

/// Internal name of the function that counts the items of a list, the characters of a text
/// or the keys of a map into a new map, in the order they first come (`Counter(xs)` of a
/// `.py` file): each item is its own key, as `m[x]` keeps it.
pub(crate) const TALLY_FN: &str = "__tally";

/// Internal name of the test a function with guarded lines makes on entry for a `List[Int]`
/// parameter: whether a value is a list whose items are all whole numbers. A list kept as
/// plain whole numbers answers at once; any other list is looked through.
pub(crate) const INT_LIST_FN: &str = "__int_list";

/// Internal name of the call `ahsare test` weaves into every function and loop body, so one
/// call it makes cannot run without end: each execution takes one step from the budget.
/// No other command weaves it; outside a test call the budget has no end.
pub(crate) const FUEL_FN: &str = "__fuel";

thread_local! {
    static FUEL: std::cell::Cell<u64> = const { std::cell::Cell::new(u64::MAX) };
}

/// Sets how many steps the calls on this thread may still take (see [`FUEL_FN`]).
pub(crate) fn set_fuel(steps: u64) {
    FUEL.with(|f| f.set(steps));
}

/// How many steps the calls on this thread may still take.
pub(crate) fn fuel() -> u64 {
    FUEL.with(|f| f.get())
}

fn take_fuel() -> Result<(), LangError> {
    FUEL.with(|f| match f.get() {
        0 => Err(LangError::RuntimeError(
            crate::error::TEST_BUDGET.to_string(),
        )),
        n => {
            f.set(n - 1);
            Ok(())
        }
    })
}

/// Internal name of the call a broken contract line makes (`requires` / `ensures`): it gets
/// the head of the message, the line of a requirement (0 for a guarantee), the names the
/// condition reads and their values, and always fails.
pub(crate) const CONTRACT_FN: &str = "__contract";

/// Longest value a contract message shows, in characters.
pub(crate) const CONTRACT_VALUE_CHARS: usize = 60;

/// A value as a contract message shows it: text in quotes, a secret hidden, a long value cut.
pub(crate) fn brief(value: &Value) -> String {
    let text = match value {
        _ if value.contains_secret() => "<secret>".to_string(),
        Value::Str(s) => format!("{s:?}"),
        other => other.to_string(),
    };
    if text.chars().count() <= CONTRACT_VALUE_CHARS {
        return text;
    }
    let mut cut: String = text.chars().take(CONTRACT_VALUE_CHARS - 3).collect();
    cut.push_str("...");
    cut
}

/// The error of a broken contract line (the arguments of [`CONTRACT_FN`]).
fn contract_failed(args: &[Value]) -> LangError {
    let mut msg = match args.first() {
        Some(Value::Str(head)) => head.to_string(),
        _ => crate::error::ENSURES_FAILED.to_string(),
    };
    if let Some(Value::Int(line)) = args.get(1) {
        if *line > 0 {
            crate::error::blame_caller(*line as usize);
        }
    }
    if let (Some(Value::List(names)), Some(Value::List(values))) = (args.get(2), args.get(3)) {
        for (i, (name, value)) in names.iter().zip(values.iter()).enumerate() {
            msg.push_str(if i == 0 { "; here " } else { ", " });
            msg.push_str(&format!("{name} = {}", brief(&value)));
        }
    }
    err(msg)
}

/// Internal name the parser gives `a ** b`, so a program's own `pow` never changes the
/// operator.
pub(crate) const POW_FN: &str = "__pow";

/// Internal name the parser gives the format in `"{value:format}"`, so a program's own `fmt`
/// never changes interpolation.
pub(crate) const FMT_FN: &str = "__fmt";

/// Internal name the parser gives `xs by key`: it gets `[key, element]` pairs and gives the
/// elements back in the order of their keys (elements with equal keys keep their order).
pub(crate) const BY_FN: &str = "__by";

/// Internal names for `max(xs, key=f)` and `min(xs, key=f)` of a program read by Python's
/// rules: given `[key, element]` pairs as [`BY_FN`] is, the first element with the largest or
/// the smallest key, found in one pass (docs/DESIGN_V108.md).
pub(crate) const MAXBY_FN: &str = "__maxby";
pub(crate) const MINBY_FN: &str = "__minby";

/// Widest field a format may ask for.
pub(crate) const MAX_FORMAT_WIDTH: usize = 10_000;

/// A parsed format: `[[fill]align][0][width][.places f][d|s]`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct FormatSpec {
    fill: Option<char>,
    align: Option<char>,
    zero: bool,
    width: usize,
    places: Option<usize>,
    kind: Option<char>,
}

/// The message for a format the language does not know. The C runtime prints the same text.
pub(crate) fn unknown_format(spec: &str) -> String {
    format!(
        "Unknown format `{spec}`; write `.2f` (decimal places), `>8` `<8` `^8` (width, with the side the value goes to), `05` (zeros in front), or a mix such as `>10.2f`"
    )
}

/// Reads a format, the part after `:` in `"{value:format}"` and the second argument of
/// `fmt`.
pub(crate) fn parse_format(spec: &str) -> Result<FormatSpec, String> {
    // A spec of ASCII is read in place; only one with other characters is copied.
    if spec.is_ascii() {
        let bytes = spec.as_bytes();
        return parse_format_in(spec, bytes.len(), |i| bytes.get(i).map(|b| char::from(*b)));
    }
    let chars: Vec<char> = spec.chars().collect();
    parse_format_in(spec, chars.len(), |i| chars.get(i).copied())
}

fn parse_format_in(
    spec: &str,
    len: usize,
    at: impl Fn(usize) -> Option<char>,
) -> Result<FormatSpec, String> {
    let is_align = |c: char| matches!(c, '<' | '>' | '^');
    let mut out = FormatSpec {
        fill: None,
        align: None,
        zero: false,
        width: 0,
        places: None,
        kind: None,
    };
    let mut i = 0;
    if let (Some(first), Some(second)) = (at(0), at(1).filter(|c| is_align(*c))) {
        out.fill = Some(first);
        out.align = Some(second);
        i = 2;
    } else if let Some(first) = at(0).filter(|c| is_align(*c)) {
        out.align = Some(first);
        i = 1;
    }
    if at(i) == Some('0') {
        out.zero = true;
        i += 1;
    }
    let number = |i: &mut usize, limit: usize| -> Option<Option<usize>> {
        let start = *i;
        let mut n = 0usize;
        while let Some(d) = at(*i).and_then(|c| c.to_digit(10)) {
            n = n * 10 + d as usize;
            if n > limit {
                return None;
            }
            *i += 1;
        }
        Some((*i > start).then_some(n))
    };
    out.width = match number(&mut i, MAX_FORMAT_WIDTH) {
        Some(width) => width.unwrap_or(0),
        None => return Err(format!("A format width is at most {MAX_FORMAT_WIDTH}")),
    };
    if at(i) == Some('.') {
        i += 1;
        out.places = match number(&mut i, MAX_ROUND_PLACES as usize) {
            Some(Some(places)) => Some(places),
            Some(None) => return Err(unknown_format(spec)),
            None => {
                return Err(format!(
                    "A format has from 0 to {MAX_ROUND_PLACES} decimal places"
                ))
            }
        };
    }
    if let Some(kind @ ('f' | 'd' | 's')) = at(i) {
        out.kind = Some(kind);
        i += 1;
    }
    if i != len || (out.places.is_some() && out.kind != Some('f')) {
        return Err(unknown_format(spec));
    }
    Ok(out)
}

/// `x` with exactly `places` decimal places: rounded as `round(x, places)` rounds, printed as
/// every Float prints, then filled up with zeros. Only steps both engines already share.
fn fixed_places(x: f64, places: usize) -> String {
    if !x.is_finite() {
        return Value::Float(x).to_string();
    }
    if crate::dict::python_rules_running() {
        // Python's `f"{x:.2f}"`: the exact value of the Float, rounded half to even, so
        // 2.675 (2.67499999...) gives 2.67.
        return format!("{x:.places$}");
    }
    let scale = POWERS_OF_TEN[places];
    let scaled = x * scale;
    let rounded = if scaled.is_finite() {
        scaled.round() / scale
    } else {
        x
    };
    let text = Value::Float(rounded).to_string();
    let (whole, fraction) = text.split_once('.').unwrap_or((&text, ""));
    if places == 0 {
        return whole.to_string();
    }
    let mut out = format!("{whole}.{fraction}");
    for _ in fraction.len()..places {
        out.push('0');
    }
    out
}

/// `fmt(value, format)` and `"{value:format}"`.
/// `{n:05}` and `{n:8}` of a whole number (the spec as `parse_format` reads it: a `0` for
/// zeros, then the width), written in one step; `None` for any other spec.
pub(crate) fn whole_in_width(n: i64, spec: &str) -> Option<crate::Text> {
    let b = spec.as_bytes();
    let b = b.strip_suffix(b"d").unwrap_or(b);
    let (zero, digits) = match b {
        [b'0', rest @ ..] if !rest.is_empty() && rest.len() <= 3 => (true, rest),
        [b'1'..=b'9', ..] if b.len() <= 3 => (false, b),
        _ => return None,
    };
    if !digits.iter().all(u8::is_ascii_digit) {
        return None;
    }
    let width = digits
        .iter()
        .fold(0usize, |w, d| w * 10 + usize::from(d - b'0'));
    let mut buf = [0u8; 20];
    let mut m = n.unsigned_abs();
    let mut at = buf.len();
    loop {
        at -= 1;
        buf[at] = b'0' + (m % 10) as u8;
        m /= 10;
        if m == 0 {
            break;
        }
    }
    let body = &buf[at..];
    let len = body.len() + usize::from(n < 0);
    let pad = width.saturating_sub(len);
    // On the stack when it is short (a short text is kept inside the value), else on the heap.
    let mut small = [0u8; 64];
    let mut big = Vec::new();
    let out: &mut [u8] = if len + pad <= small.len() {
        &mut small[..len + pad]
    } else {
        big.resize(len + pad, 0);
        &mut big[..]
    };
    let (sign_at, fill) = if zero { (0, b'0') } else { (pad, b' ') };
    let mut k = 0;
    if zero && n < 0 {
        out[0] = b'-';
        k = 1;
    }
    for _ in 0..pad {
        out[k] = fill;
        k += 1;
    }
    if !zero && n < 0 {
        out[sign_at] = b'-';
        k += 1;
    }
    out[k..].copy_from_slice(body);
    std::str::from_utf8(out).ok().map(crate::Text::from)
}

pub(crate) fn format_value(value: &Value, spec: &str) -> Result<String, LangError> {
    // A program read by Python's rules formats by Python's language (`True` as `1`, an Int
    // made a Float for `f`, Python's errors); a whole number past 64 bits is only made there.
    if matches!(value, Value::Big(_)) || crate::dict::python_rules_running() {
        return crate::pyfmt::format(value, spec);
    }
    let parsed = parse_format(spec).map_err(err)?;
    let numeric = matches!(value, Value::Int(_) | Value::Float(_));
    let needs_number = parsed.zero || matches!(parsed.kind, Some('f' | 'd'));
    if needs_number && !numeric {
        return Err(err(format!(
            "Format `{spec}` is for a number, found {}",
            type_name(value)
        )));
    }
    let body = match (parsed.kind, value) {
        (Some('d'), Value::Float(_)) => {
            return Err(err(format!(
                "Format `{spec}` is for an Int, found Float; use `.0f`"
            )))
        }
        (Some('f'), Value::Int(n)) => {
            let places = parsed.places.unwrap_or(6);
            let mut text = n.to_string();
            if places > 0 {
                text.push('.');
                text.push_str(&"0".repeat(places));
            }
            text
        }
        (Some('f'), Value::Float(x)) => fixed_places(*x, parsed.places.unwrap_or(6)),
        _ => value.to_observable_string("a format")?,
    };
    let len = body.chars().count();
    if len >= parsed.width {
        return Ok(body);
    }
    let pad = parsed.width - len;
    let fill = parsed.fill.unwrap_or(if parsed.zero { '0' } else { ' ' });
    let put = |out: &mut String, n: usize| out.extend(std::iter::repeat_n(fill, n));
    let mut out = String::with_capacity(body.len() + pad);
    match parsed.align {
        None if parsed.zero => {
            // Zeros go between the sign and the digits.
            let digits = body.strip_prefix('-');
            if digits.is_some() {
                out.push('-');
            }
            put(&mut out, pad);
            out.push_str(digits.unwrap_or(&body));
        }
        Some('<') => {
            out.push_str(&body);
            put(&mut out, pad);
        }
        Some('^') => {
            put(&mut out, pad / 2);
            out.push_str(&body);
            put(&mut out, pad - pad / 2);
        }
        Some('>') => {
            put(&mut out, pad);
            out.push_str(&body);
        }
        // A number goes to the right, anything else to the left.
        _ if numeric => {
            put(&mut out, pad);
            out.push_str(&body);
        }
        _ => {
            out.push_str(&body);
            put(&mut out, pad);
        }
    }
    Ok(out)
}

/// Most decimal places `round(x, places)` accepts; a Float holds about 15 to 17 digits.
pub(crate) const MAX_ROUND_PLACES: i64 = 15;

/// `10 ** k` for every accepted number of places; each is an exact Float.
const POWERS_OF_TEN: [f64; MAX_ROUND_PLACES as usize + 1] = [
    1e0, 1e1, 1e2, 1e3, 1e4, 1e5, 1e6, 1e7, 1e8, 1e9, 1e10, 1e11, 1e12, 1e13, 1e14, 1e15,
];

/// Internal helper the parser wraps around the iterable of `for a, b in xs:`: a map becomes
/// its `[key, value]` items, anything else is returned unchanged.
pub(crate) const PAIRS_FN: &str = "__pairs";

/// Internal helper the parser emits for `for a, b in pairs:`; it checks the element shape.
pub(crate) const UNPACK_FN: &str = "__unpack";

/// Largest list or string (in elements / characters) the library will build.
pub(crate) use crate::limits::MAX_BUILT_LEN;

/// Methods that change the list (or, for `remove`, the map) stored in a variable, field or
/// element in place.
pub(crate) const MUTATING_LIST_METHODS: &[&str] = &[
    "push", "append", "pop", "sort", "reverse", "insert", "remove", HEAP_PUSH, HEAP_POP, CLEAR,
    MERGE, ASSIGN,
];

/// Python's `xs.clear()` of a list, map or set held by a name: every item taken out in place.
pub(crate) const CLEAR: &str = "__clear";
/// `s.__merge(t)`: CPython's `set_merge` of the set `t` into the set `s` itself (`s |= t`,
/// `s.update(t)`; docs/DESIGN_V136.md).
pub(crate) const MERGE: &str = "__merge";
/// `s.__assign(t)`: the set `s` itself becomes what the set `t` is, table and all (CPython's
/// `set_swap_bodies` at the end of `s.intersection_update(t)`).
pub(crate) const ASSIGN: &str = "__assign";

/// `heapq.heappush(h, v)` and `heapq.heappop(h)` of a `.py` file, as list methods that change
/// the list in place (docs/DESIGN_V61.md).
pub(crate) const HEAP_PUSH: &str = "__heappush";
pub(crate) const HEAP_POP: &str = "__heappop";

/// Python's `a < b` as `heapq` uses it: lists (tuples) element by element, then by length;
/// anything else by `<`.
fn heap_less(a: &Value, b: &Value) -> Result<bool, LangError> {
    // The answers `eval_cmp` gives for these kinds, without copying either value.
    match (a, b) {
        (Value::Int(x), Value::Int(y)) => return Ok(x < y),
        (Value::Float(x), Value::Float(y)) => return Ok(x < y),
        (Value::Str(x), Value::Str(y)) => return Ok(x.cmp(y) == Ordering::Less),
        _ => {}
    }
    if let (Value::List(x), Value::List(y)) = (a, b) {
        let n = x.len().min(y.len());
        let (xs, ys) = (x.items(), y.items());
        for i in 0..n {
            // Two numbers of one kind settle the item in one comparison, read where they lie
            // (a `(distance, node)` pair of Dijkstra's queue); equal ones go on to the next
            // item, as the two comparisons below would.
            match (xs.plain(i), ys.plain(i)) {
                (Some(crate::value::Plain::I(a)), Some(crate::value::Plain::I(b))) => {
                    if a != b {
                        return Ok(a < b);
                    }
                    continue;
                }
                (Some(crate::value::Plain::F(a)), Some(crate::value::Plain::F(b)))
                    if a != b && !a.is_nan() && !b.is_nan() =>
                {
                    return Ok(a < b);
                }
                _ => {}
            }
            let (p, q) = (
                x.get(i).unwrap_or(Value::Unit),
                y.get(i).unwrap_or(Value::Unit),
            );
            if heap_less(&p, &q)? {
                return Ok(true);
            }
            if heap_less(&q, &p)? {
                return Ok(false);
            }
        }
        return Ok(x.len() < y.len());
    }
    match crate::value::eval_cmp("<", a.clone(), b.clone())? {
        Value::Bool(t) => Ok(t),
        _ => Ok(false),
    }
}

/// `h.__heappush(v)` and `h.__heappop()`: the steps of Python's `heapq`.
fn heap_step(slot: &mut Value, method: &str, args: Vec<Value>) -> Result<Value, LangError> {
    let Value::List(list) = slot else {
        return Err(err(format!(
            "`heapq.{}` needs a list, found {}",
            if method == HEAP_PUSH {
                "heappush"
            } else {
                "heappop"
            },
            type_name(slot)
        )));
    };
    if method == HEAP_PUSH {
        expect_arity("heappush", &args, 1)?;
        check_len(list.len() + 1, "heappush")?;
        let h = list.values_mut();
        h.extend(args);
        let mut i = h.len() - 1;
        while i > 0 {
            let p = (i - 1) / 2;
            if heap_less(&h[i], &h[p])? {
                h.swap(i, p);
                i = p;
            } else {
                break;
            }
        }
        return Ok(Value::Unit);
    }
    expect_arity("heappop", &args, 0)?;
    if list.is_empty() {
        return Err(err("`heapq.heappop` from an empty list"));
    }
    let h = list.values_mut();
    let last = h.pop().unwrap_or(Value::Unit);
    let n = h.len();
    if n == 0 {
        return Ok(last);
    }
    let top = std::mem::replace(&mut h[0], last);
    let mut i = 0;
    loop {
        let l = 2 * i + 1;
        let r = l + 1;
        let mut m = i;
        if l < n && heap_less(&h[l], &h[m])? {
            m = l;
        }
        if r < n && heap_less(&h[r], &h[m])? {
            m = r;
        }
        if m == i {
            break;
        }
        h.swap(i, m);
        i = m;
    }
    Ok(top)
}

pub(crate) fn is_stdlib_function(name: &str) -> bool {
    STDLIB_FUNCTIONS.contains(&name)
}

pub(crate) fn is_mutating_list_method(name: &str) -> bool {
    MUTATING_LIST_METHODS.contains(&name)
}

/// `.method()`, as the messages name a method. A name of ordinary length is written without
/// a request for memory: a method call builds this whether or not a message is needed.
struct MethodLabel {
    buf: [u8; 40],
    len: usize,
    long: Option<String>,
}

impl MethodLabel {
    fn new(method: &str) -> Self {
        let mut label = MethodLabel {
            buf: [0; 40],
            len: 0,
            long: None,
        };
        let n = method.len();
        if n + 3 <= label.buf.len() {
            label.buf[0] = b'.';
            label.buf[1..=n].copy_from_slice(method.as_bytes());
            label.buf[n + 1] = b'(';
            label.buf[n + 2] = b')';
            label.len = n + 3;
        } else {
            label.long = Some(format!(".{method}()"));
        }
        label
    }
}

impl std::ops::Deref for MethodLabel {
    type Target = str;

    fn deref(&self) -> &str {
        match &self.long {
            Some(long) => long,
            // SAFETY: a whole `&str` copied between one-byte ASCII marks is always text.
            None => unsafe { std::str::from_utf8_unchecked(&self.buf[..self.len]) },
        }
    }
}

fn err(msg: impl Into<String>) -> LangError {
    LangError::RuntimeError(msg.into())
}

fn reject_secrets(what: &str, values: &[&Value]) -> Result<(), LangError> {
    if values.iter().any(|v| v.contains_secret()) {
        return Err(LangError::SecretLeak(format!(
            "Cannot pass a secret value to `{what}`"
        )));
    }
    Ok(())
}

/// A number given to a math function, as a Float.
fn number_arg(name: &str, v: &Value) -> Result<f64, LangError> {
    match v {
        Value::Int(n) => Ok(*n as f64),
        Value::Float(f) => Ok(*f),
        Value::Big(b) => crate::value::big_to_float(b),
        other => Err(err(format!(
            "`{name}` expects a number, found {}",
            type_name(other)
        ))),
    }
}

/// Whether `v` is a whole number too large for a Float.
fn big_past_float(v: &Value) -> bool {
    matches!(v, Value::Big(b) if b.to_f64().is_none())
}

/// `log`, `log2` or `log10` of a whole number too large for a Float, as Python works it out:
/// `x * 2^e` with `x` in [0.5, 1), then `f(x) + f(2) * e`.
fn big_log(name: &str, v: &Value) -> Result<Value, LangError> {
    let Value::Big(b) = v else {
        return Err(err(format!("`{name}` expects a number")));
    };
    if b.is_negative() {
        return Err(err("ValueError: math domain error"));
    }
    let e = b.bit_length();
    let top = e.saturating_sub(60);
    let m = b.shr(top).to_f64().unwrap_or(1.0);
    // `m * 2^top` is `b`; `x = m / 2^(e - top)` lies in [0.5, 1).
    let x = m / 2f64.powi((e - top) as i32);
    let f = |y: f64| match name {
        "log2" => crate::det_math::log2(y),
        "log10" => crate::det_math::log10(y),
        _ => crate::det_math::log(y),
    };
    let fx = f(x).unwrap_or(0.0);
    let f2 = f(2.0).unwrap_or(0.0);
    Ok(Value::Float(fx + f2 * e as f64))
}

/// `math.gcd` and `math.lcm` of whole numbers past 64 bits.
fn big_gcd_lcm(name: &str, a: &Value, b: &Value) -> Result<Value, LangError> {
    let (Some(x), Some(y)) = (crate::value::as_big(a), crate::value::as_big(b)) else {
        return Err(err(format!("`{name}` expects two Int arguments")));
    };
    let (mut p, mut q) = (x.abs(), y.abs());
    while !q.is_zero() {
        let r = p
            .div_mod_floor(&q)
            .map(|(_, r)| r)
            .unwrap_or_else(|| q.clone());
        p = q;
        q = r;
    }
    if name == "gcd" {
        return Ok(p.into_value());
    }
    if p.is_zero() {
        return Ok(Value::Int(0));
    }
    let reduced = x.abs().div_mod_floor(&p).map(|(d, _)| d).unwrap_or(p);
    Ok(reduced.mul(&y.abs()).into_value())
}

/// The error of a math function given a number outside what it takes.
#[cold]
#[inline(never)]
fn math_domain(name: &str, x: f64) -> LangError {
    let shown = Value::Float(x).to_string();
    err(match name {
        "sin" | "cos" | "tan" => format!("`{name}` of an infinite number ({shown})"),
        "asin" | "acos" => format!("`{name}` needs a number from -1 to 1, found {shown}"),
        "exp" => format!("`exp({shown})` is too large for a Float"),
        _ => format!("`{name}` needs a positive number, found {shown}"),
    })
}

fn expect_arity(what: &str, args: &[Value], expected: usize) -> Result<(), LangError> {
    if args.len() != expected {
        return Err(err(format!(
            "`{what}` expects {expected} argument(s), got {}",
            args.len()
        )));
    }
    Ok(())
}

pub(crate) fn check_len(len: usize, what: &str) -> Result<(), LangError> {
    if len > MAX_BUILT_LEN {
        return Err(err(format!(
            "`{what}` would build {len} elements (limit {MAX_BUILT_LEN})"
        )));
    }
    Ok(())
}

pub(crate) fn type_name(v: &Value) -> &'static str {
    match v {
        Value::Int(_) | Value::Big(_) => "Int",
        Value::Float(_) => "Float",
        Value::Bool(_) => "Bool",
        Value::Str(_) => "String",
        Value::Unit => "Unit",
        Value::Qty { .. } => "Quantity",
        Value::List(_) => "List",
        Value::Map(_) => "Map",
        Value::Model(_) => "Model",
        Value::Secret(_) => "secret",
    }
}

fn str_arg<'a>(what: &str, v: &'a Value) -> Result<&'a str, LangError> {
    match v {
        Value::Str(s) => Ok(s),
        other => Err(err(format!(
            "`{what}` expects a String argument, found {}",
            type_name(other)
        ))),
    }
}

/// Python's words for `xs.pop(i)` that has nothing at `i`.
#[cold]
fn python_pop_failed(len: usize) -> &'static str {
    if len == 0 {
        "IndexError: pop from empty list"
    } else {
        "IndexError: pop index out of range"
    }
}

/// Resolves a possibly negative (Python-style, `-1` is the last element) index.
pub(crate) fn resolve_index(i: i64, len: usize, what: &str) -> Result<usize, LangError> {
    let len_i = len as i64;
    let real = if i < 0 { len_i + i } else { i };
    if real < 0 || real >= len_i {
        return Err(err(format!("{what} index {i} out of bounds (len={len})")));
    }
    Ok(real as usize)
}

/// Clamps Python-style slice bounds (`Unit` means "open") to `0..=len`.
pub(crate) fn slice_bounds(
    start: &Value,
    end: &Value,
    len: usize,
) -> Result<(usize, usize), LangError> {
    let clamp = |v: &Value, default: usize| -> Result<usize, LangError> {
        // To Python a Bool is the number 0 or 1: `xs[True:]`.
        let v = match v {
            Value::Bool(b) if crate::dict::python_rules_running() => &Value::Int(i64::from(*b)),
            other => other,
        };
        match v {
            Value::Unit => Ok(default),
            Value::Int(i) => {
                let len_i = len as i64;
                let real = if *i < 0 { len_i.saturating_add(*i) } else { *i };
                Ok(real.clamp(0, len_i) as usize)
            }
            other => Err(err(format!(
                "Slice bounds must be integers, found {}",
                type_name(other)
            ))),
        }
    };
    let s = clamp(start, 0)?;
    let e = clamp(end, len)?;
    Ok((s, e.max(s)))
}

/// The values a `for` loop or a list comprehension visits: list elements, the characters of a
/// string or the keys of a map (in sorted order).
pub(crate) fn iteration_items(v: Value) -> Result<Vec<Value>, LangError> {
    match v {
        Value::List(items) => Ok(items.into_vec()),
        Value::Str(s) => Ok(s
            .chars()
            .map(|c| Value::Str(crate::Text::from(c)))
            .collect()),
        Value::Map(map) => Ok(map.keys().map(|k| crate::map_keys::value_of(k)).collect()),
        Value::Secret(_) => Err(LangError::SecretLeak(
            "Cannot iterate over a secret value".into(),
        )),
        other => Err(err(format!(
            "Cannot iterate over a {} value",
            type_name(&other)
        ))),
    }
}

/// [`BY_FN`] of its pairs' keys and elements: the elements in the order of their keys, equal
/// keys keeping their order.
pub(crate) fn by_sorted(keys: &[Value], items: Vec<Value>) -> Result<Value, LangError> {
    check_orderable(keys, "by")?;
    let mut order: Vec<usize> = (0..keys.len()).collect();
    // The sort is stable either way; whole numbers and texts are compared as such.
    if keys.iter().all(|k| matches!(k, Value::Int(_))) {
        let ints: Vec<i64> = keys
            .iter()
            .map(|k| match k {
                Value::Int(n) => *n,
                _ => 0,
            })
            .collect();
        order.sort_by_key(|&i| ints[i]);
    } else if keys.iter().all(|k| matches!(k, Value::Str(_))) {
        let texts: Vec<&str> = keys
            .iter()
            .map(|k| match k {
                Value::Str(t) => t.as_str(),
                _ => "",
            })
            .collect();
        order.sort_by(|&a, &b| texts[a].cmp(texts[b]));
    } else if let Some(rows) = int_rows(keys) {
        // Keys like `(p[1], -p[0])`: rows of whole numbers, compared as rows.
        order.sort_by(|&a, &b| rows[a].cmp(rows[b]));
    } else {
        order.sort_by(|&a, &b| total_order(&keys[a], &keys[b]));
    }
    let mut slots: Vec<Option<Value>> = items.into_iter().map(Some).collect();
    Ok(Value::list(
        order.into_iter().filter_map(|i| slots[i].take()).collect(),
    ))
}

/// Every key as its row of whole numbers, when each key is a list or tuple of Ints only.
fn int_rows(keys: &[Value]) -> Option<Vec<&[i64]>> {
    keys.iter()
        .map(|k| match k {
            Value::List(l) => match l.view() {
                ListView::Int(xs) => Some(xs),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

/// [`MAXBY_FN`] or [`MINBY_FN`] of its pairs' keys and elements: the first element with the
/// largest or the smallest key, after the checks [`BY_FN`] makes.
pub(crate) fn by_best(
    keys: Vec<Value>,
    items: Vec<Value>,
    want_min: bool,
) -> Result<Value, LangError> {
    check_orderable(&keys, "by")?;
    if keys.is_empty() {
        let what = if want_min { "min" } else { "max" };
        return Err(err(format!("`{what}` of an empty list")));
    }
    // The first of the best: a later key equal to it does not take its place.
    let mut best = 0;
    for at in 1..keys.len() {
        let better = match total_order(&keys[at], &keys[best]) {
            Ordering::Less => want_min,
            Ordering::Greater => !want_min,
            Ordering::Equal => false,
        };
        if better {
            best = at;
        }
    }
    Ok(items.into_iter().nth(best).unwrap_or(Value::Unit))
}

/// The keys and the elements of `[key, element]` pairs ([`BY_FN`]), each pair read in place.
fn by_pairs(arg: &Value) -> Result<(Vec<Value>, Vec<Value>), LangError> {
    // The pairs are read in place: each `[key, element]` gives copies of its two
    // values, and no pair is unpacked into a vector of its own.
    let held;
    let pairs: &[Value] = match arg {
        Value::List(list) => {
            held = list.values();
            &held
        }
        other => {
            held = std::borrow::Cow::Owned(iteration_items(other.clone())?);
            &held
        }
    };
    let mut keys = Vec::with_capacity(pairs.len());
    let mut items = Vec::with_capacity(pairs.len());
    for pair in pairs {
        let (key, item) = match pair {
            Value::List(pair) if pair.len() == 2 => match pair.view() {
                ListView::Any(two) => (two[0].clone(), two[1].clone()),
                _ => match (pair.get(0), pair.get(1)) {
                    (Some(key), Some(item)) => (key, item),
                    _ => return Err(err("`by` expects [key, element] pairs")),
                },
            },
            _ => return Err(err("`by` expects [key, element] pairs")),
        };
        keys.push(key);
        items.push(item);
    }
    Ok((keys, items))
}

/// Two values that belong together: a list, or by Python's rules a tuple.
fn pair(a: Value, b: Value) -> Value {
    let list = match (&a, &b) {
        // Two whole numbers are kept plain from the start, with no list of values made first.
        (Value::Int(x), Value::Int(y)) => List::from_items(crate::list::Items::Int(vec![*x, *y])),
        _ => List::new(vec![a, b]),
    };
    Value::List(list.into_tuple(crate::dict::python_rules_running()))
}

/// The keys of a map as a list, where Python takes a dict or a set for a list.
/// The keys of a map whose keys are all whole numbers, in the order they are kept: for
/// `sorted`, `min`, `max` and `sum`, whose answers do not hang on the order of a walk.
fn int_keys_any_order(v: &Value) -> Option<Vec<i64>> {
    match v {
        Value::Map(m) if crate::dict::python_rules_running() && !m.is_empty() => m.int_keys_kept(),
        _ => None,
    }
}

fn keys_as_list(v: &Value) -> Option<Value> {
    match v {
        Value::Map(m) if crate::dict::python_rules_running() => Some(Value::list(
            m.keys().map(|k| crate::map_keys::value_of(k)).collect(),
        )),
        _ => None,
    }
}

/// Equality used by `in` / `.contains()`: numbers compare by value across Int and Float.
fn loosely_equal(a: &Value, b: &Value) -> bool {
    match (a, b) {
        // The answers `eval_cmp` gives for these kinds, without copying either value.
        (Value::Int(l), Value::Int(r)) => l == r,
        (Value::Float(l), Value::Float(r)) => l == r,
        (Value::Int(l), Value::Float(r)) => crate::value::int_float_eq(*l, *r),
        (Value::Float(l), Value::Int(r)) => crate::value::int_float_eq(*r, *l),
        (Value::Bool(l), Value::Bool(r)) => l == r,
        (Value::Str(l), Value::Str(r)) => l.cmp(r) == Ordering::Equal,
        _ => match eval_cmp("==", a.clone(), b.clone()) {
            Ok(same) => matches!(same, Value::Bool(true)),
            Err(e) => {
                if crate::dict::python_rules_running() {
                    REFUSED.with(|r| *r.borrow_mut() = Some(e));
                }
                false
            }
        },
    }
}

thread_local! {
    /// What the last search could not compare, in a program read by Python's rules.
    static REFUSED: std::cell::RefCell<Option<LangError>> = const { std::cell::RefCell::new(None) };
}

/// What a search found, or the error a comparison on the way was.
fn searched<T>(found: T) -> Result<T, LangError> {
    match REFUSED.with(|r| r.borrow_mut().take()) {
        Some(e) => Err(e),
        None => Ok(found),
    }
}

/// The positions of the items of `items` loosely equal to `x`, in order, read where the list
/// keeps them: a list of plain numbers is searched as numbers, never turned into values.
fn loose_matches<'a>(items: &'a List, x: &'a Value) -> Box<dyn Iterator<Item = usize> + 'a> {
    match (items.view(), x) {
        (ListView::Int(v), Value::Int(n)) => Box::new(
            v.iter()
                .enumerate()
                .filter(move |(_, i)| *i == n)
                .map(|(k, _)| k),
        ),
        (ListView::Int(v), Value::Float(f)) => Box::new(
            v.iter()
                .enumerate()
                .filter(move |(_, i)| crate::value::int_float_eq(**i, *f))
                .map(|(k, _)| k),
        ),
        (ListView::Float(v), Value::Float(f)) => Box::new(
            v.iter()
                .enumerate()
                .filter(move |(_, g)| *g == f)
                .map(|(k, _)| k),
        ),
        (ListView::Float(v), Value::Int(n)) => Box::new(
            v.iter()
                .enumerate()
                .filter(move |(_, g)| crate::value::int_float_eq(*n, **g))
                .map(|(k, _)| k),
        ),
        (ListView::Bool(v), Value::Bool(b)) => Box::new(
            v.iter()
                .enumerate()
                .filter(move |(_, c)| *c == b)
                .map(|(k, _)| k),
        ),
        (ListView::Any(v), _) => Box::new(
            v.iter()
                .enumerate()
                .filter(move |(_, item)| loosely_equal(item, x))
                .map(|(k, _)| k),
        ),
        _ => Box::new(
            items
                .iter()
                .enumerate()
                .filter(move |(_, item)| loosely_equal(item, x))
                .map(|(k, _)| k),
        ),
    }
}

/// Sort class of a value: only values of one class may be ordered against each other at the top
/// level (Python raises for `[1, "a"]` too).
#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Rank {
    Num,
    Qty(String),
    Str,
    Bool,
    List,
}

fn rank(v: &Value) -> Option<Rank> {
    match v {
        Value::Int(_) | Value::Float(_) | Value::Big(_) => Some(Rank::Num),
        Value::Qty { dim, .. } => Some(Rank::Qty(format!("{dim:?}"))),
        Value::Str(_) => Some(Rank::Str),
        // Python's `True` and `False` are the numbers 1 and 0: they sort among numbers.
        Value::Bool(_) if crate::dict::python_rules_running() => Some(Rank::Num),
        Value::Bool(_) => Some(Rank::Bool),
        Value::List(_) => Some(Rank::List),
        Value::Model(_) if crate::value::is_decimal(v) => Some(Rank::Num),
        _ => None,
    }
}

/// Exact comparison of an integer with a (non-NaN) float, without rounding the integer.
pub(crate) fn cmp_int_float(i: i64, f: f64) -> Ordering {
    const TWO_POW_63: f64 = 9_223_372_036_854_775_808.0;
    if f >= TWO_POW_63 {
        return Ordering::Less;
    }
    if f < -TWO_POW_63 {
        return Ordering::Greater;
    }
    let floor = f.floor();
    match i.cmp(&(floor as i64)) {
        Ordering::Equal if f > floor => Ordering::Less,
        other => other,
    }
}

/// A total order over every value [`check_orderable`] accepts, so `sort_by` can never see an
/// inconsistent comparator: numbers compare exactly across Int and Float, lists compare
/// lexicographically, and values of different classes inside lists fall back to their class.
fn total_order(a: &Value, b: &Value) -> Ordering {
    match (a, b) {
        (Value::Int(x), Value::Int(y)) => x.cmp(y),
        (Value::Int(x), Value::Float(y)) => cmp_int_float(*x, *y),
        (Value::Float(x), Value::Int(y)) => cmp_int_float(*y, *x).reverse(),
        (Value::Float(x), Value::Float(y)) => x.partial_cmp(y).unwrap_or(Ordering::Equal),
        (Value::Big(_), _) | (_, Value::Big(_)) => crate::value::big_order(a, b)
            .or_else(|| crate::value::decimal_order(a, b))
            .unwrap_or_else(|| rank(a).cmp(&rank(b))),
        (Value::Str(x), Value::Str(y)) => x.cmp(y),
        (Value::Bool(x), Value::Bool(y)) => x.cmp(y),
        // Only met under Python's rules, where a Bool is a number.
        (Value::Bool(x), Value::Int(_) | Value::Float(_)) => {
            total_order(&Value::Int(i64::from(*x)), b)
        }
        (Value::Int(_) | Value::Float(_), Value::Bool(y)) => {
            total_order(a, &Value::Int(i64::from(*y)))
        }
        (
            Value::Qty {
                raw: x, dim: dx, ..
            },
            Value::Qty {
                raw: y, dim: dy, ..
            },
        ) if dx == dy => x.partial_cmp(y).unwrap_or(Ordering::Equal),
        (Value::List(x), Value::List(y)) => {
            // Lists of values are compared in place: a pair like `[key, count]` is sorted
            // without copying its items.
            if let (ListView::Int(xs), ListView::Int(ys)) = (x.view(), y.view()) {
                return xs.cmp(ys);
            }
            if let (ListView::Any(xs), ListView::Any(ys)) = (x.view(), y.view()) {
                for (l, r) in xs.iter().zip(ys.iter()) {
                    match total_order(l, r) {
                        Ordering::Equal => continue,
                        other => return other,
                    }
                }
                return xs.len().cmp(&ys.len());
            }
            for (l, r) in x.iter().zip(y.iter()) {
                match total_order(&l, &r) {
                    Ordering::Equal => continue,
                    other => return other,
                }
            }
            x.len().cmp(&y.len())
        }
        _ => crate::value::decimal_order(a, b).unwrap_or_else(|| rank(a).cmp(&rank(b))),
    }
}

fn has_nan_or_unorderable(v: &Value) -> bool {
    match v {
        Value::Float(f) => f.is_nan(),
        Value::Qty { raw, .. } => raw.is_nan(),
        Value::List(items) => match items.view() {
            ListView::Any(items) => items.iter().any(has_nan_or_unorderable),
            ListView::Float(items) => items.iter().any(|f| f.is_nan()),
            ListView::Int(_) | ListView::Bool(_) => false,
        },
        other => rank(other).is_none(),
    }
}

/// Accepts a list whose elements all share one sort class and contain no NaN (nor maps,
/// models or units anywhere inside), which makes [`total_order`] a total order on it.
fn check_orderable(items: &[Value], what: &str) -> Result<(), LangError> {
    if let Some(first) = items.first() {
        let first_rank = rank(first);
        for item in items {
            if rank(item) != first_rank || first_rank.is_none() || has_nan_or_unorderable(item) {
                return Err(err(format!(
                    "`{what}` cannot order {} and {} values",
                    type_name(first),
                    type_name(item)
                )));
            }
        }
    }
    Ok(())
}

fn sorted_values(mut items: Vec<Value>, what: &str) -> Result<Vec<Value>, LangError> {
    // Whole numbers only: sorted as numbers, the order equal ones keep cannot be told apart.
    if items.iter().all(|v| matches!(v, Value::Int(_))) {
        let mut numbers: Vec<i64> = items
            .iter()
            .map(|v| if let Value::Int(n) = v { *n } else { 0 })
            .collect();
        numbers.sort_unstable();
        return Ok(numbers.into_iter().map(Value::Int).collect());
    }
    check_orderable(&items, what)?;
    items.sort_by(total_order);
    Ok(items)
}

fn render_join(items: &[Value], sep: &str) -> Result<String, LangError> {
    let mut out = String::new();
    for (i, item) in items.iter().enumerate() {
        if i > 0 {
            out.push_str(sep);
        }
        out.push_str(&item.to_string());
        check_len(out.len(), "join")?;
    }
    Ok(out)
}

/// `min(list)` / `max(list)`.
/// Python's `sum` of numbers with a `Float` among them: the whole numbers before the first
/// `Float` added exactly, then every number with Neumaier's compensation, as CPython 3.12
/// does (docs/DESIGN_V152.md). `None` when an item is not a number of 64 bits or a `Bool`,
/// or no item is a `Float`.
fn python_float_sum(items: &crate::list::List) -> Option<Value> {
    let mut whole: i64 = 0;
    let mut at = 0;
    let all: Vec<Value> = items.iter().collect();
    while at < all.len() {
        match all[at] {
            Value::Int(n) => whole = whole.checked_add(n)?,
            Value::Bool(b) => whole += i64::from(b),
            Value::Float(_) => break,
            _ => return None,
        }
        at += 1;
    }
    if at == all.len() {
        return None;
    }
    let (mut f, mut c) = (whole as f64, 0.0f64);
    for v in &all[at..] {
        let x = match v {
            Value::Float(x) => *x,
            Value::Int(n) if n.unsigned_abs() <= 1 << 53 => *n as f64,
            Value::Bool(b) => f64::from(u8::from(*b)),
            _ => return None,
        };
        let t = f + x;
        if f.abs() >= x.abs() {
            c += (f - t) + x;
        } else {
            c += (x - t) + f;
        }
        f = t;
    }
    if c != 0.0 && c.is_finite() {
        f += c;
    }
    Some(Value::Float(f))
}

pub(crate) fn extreme_of(list: &Value, want_min: bool) -> Result<Value, LangError> {
    let what = if want_min { "min" } else { "max" };
    reject_secrets(what, &[list])?;
    if let Some(numbers) = int_keys_any_order(list) {
        let best = if want_min {
            numbers.iter().min()
        } else {
            numbers.iter().max()
        };
        if let Some(best) = best {
            return Ok(Value::Int(*best));
        }
    }
    if let Some(keys) = keys_as_list(list) {
        return extreme_of(&keys, want_min);
    }
    // Python's `min("hello")`: the characters.
    if let Value::Str(t) = list {
        if crate::dict::python_rules_running() {
            let best = if want_min {
                t.as_str().chars().min()
            } else {
                t.as_str().chars().max()
            };
            return match best {
                Some(c) => Ok(Value::Str(crate::Text::from(c))),
                None => Err(err(format!(
                    "ValueError: {what}() arg is an empty sequence"
                ))),
            };
        }
    }
    let items = match list {
        Value::List(items) => items,
        other => {
            return Err(err(format!(
                "`{what}` with one argument expects a List, found {}",
                type_name(other)
            )))
        }
    };
    // Whole numbers only: nothing to check, and the smallest or largest is the answer.
    if let ListView::Int(numbers) = items.view() {
        let best = if want_min {
            numbers.iter().min()
        } else {
            numbers.iter().max()
        };
        if let Some(best) = best {
            return Ok(Value::Int(*best));
        }
    }
    let items = items.values();
    check_orderable(&items, what)?;
    let mut best = items
        .first()
        .ok_or_else(|| err(format!("`{what}` of an empty list")))?;
    for item in &items[1..] {
        let better = match total_order(item, best) {
            Ordering::Less => want_min,
            Ordering::Greater => !want_min,
            Ordering::Equal => false,
        };
        if better {
            best = item;
        }
    }
    Ok(best.clone())
}

pub(crate) fn parse_int(s: &str) -> Result<Value, LangError> {
    // Plain digits with at most a sign: no trim, no general parser.
    let b = s.as_bytes();
    let (neg, digits) = match b.first() {
        Some(b'-') => (true, &b[1..]),
        Some(b'+') => (false, &b[1..]),
        _ => (false, b),
    };
    if !digits.is_empty() && digits.len() <= 18 && digits.iter().all(u8::is_ascii_digit) {
        let n = digits
            .iter()
            .fold(0i64, |n, d| n * 10 + i64::from(d - b'0'));
        return Ok(Value::Int(if neg { -n } else { n }));
    }
    let t = s.trim();
    t.parse::<i64>().map(Value::Int).or_else(|_| {
        // Digits past 64 bits: a whole number of any size under Python's rules.
        let digits: String = t.chars().filter(|c| *c != '_').collect();
        match crate::bigint::Big::parse(&digits) {
            Some(b) if crate::dict::python_rules_running() && !t.contains("__") => {
                Ok(b.into_value())
            }
            _ => Err(err(format!("Cannot convert {s:?} to Int"))),
        }
    })
}

pub(crate) fn parse_float(s: &str) -> Result<Value, LangError> {
    let t = s.trim();
    match t.parse::<f64>() {
        Ok(f) if f.is_finite() || crate::dict::python_rules_running() => Ok(Value::Float(f)),
        _ => Err(err(format!("Cannot convert {s:?} to Float"))),
    }
}

/// `round(x, places)`: `x` to that many decimal places, halves away from zero. The result
/// is computed with exact IEEE steps (scale, round, unscale), so every engine and platform
/// gives the same Float.
fn round_places(x: &Value, places: &Value) -> Result<Value, LangError> {
    let places = match places {
        Value::Int(p) if (0..=MAX_ROUND_PLACES).contains(p) => *p,
        _ => {
            return Err(err(format!(
                "`round` places must be an Int from 0 to {MAX_ROUND_PLACES}"
            )))
        }
    };
    match x {
        Value::Int(n) => Ok(Value::Int(*n)),
        Value::Float(f) => {
            let scale = POWERS_OF_TEN[places as usize];
            let scaled = f * scale;
            if !scaled.is_finite() {
                return Ok(Value::Float(*f));
            }
            Ok(Value::Float(scaled.round() / scale))
        }
        other => Err(err(format!(
            "`round` expects a number, found {}",
            type_name(other)
        ))),
    }
}

/// Python's `round(x)` and `round(x, n)`: a half goes to the even neighbour, and a Float is
/// rounded by its exact value, so `round(2.5)` is 2 and `round(2.675, 2)` is 2.67
/// (2.67499999...). `n` may be below 0 (`round(1250, -2)` is 1200).
fn python_round(args: &[Value]) -> Result<Value, LangError> {
    if args.is_empty() || args.len() > 2 {
        return Err(err(format!(
            "TypeError: round() takes 1 or 2 arguments, {} given",
            args.len()
        )));
    }
    let places = match args.get(1) {
        None | Some(Value::Unit) => None,
        Some(Value::Int(n)) => Some(*n),
        Some(Value::Bool(b)) => Some(i64::from(*b)),
        Some(other) => {
            return Err(err(format!(
                "TypeError: '{}' object cannot be interpreted as an integer",
                crate::pyrt::kind_name(other)
            )))
        }
    };
    match (&args[0], places) {
        (Value::Int(n), None) => Ok(Value::Int(*n)),
        (Value::Big(b), None) => Ok(Value::Big(b.clone())),
        (Value::Big(b), Some(p)) if p >= 0 => Ok(Value::Big(b.clone())),
        (Value::Big(b), Some(p)) => {
            // A multiple of 10^-p, a half to the even one.
            use crate::bigint::Big;
            let unit = Big::from_i64(10).pow(p.unsigned_abs());
            let Some((q, r)) = b.div_mod_floor(&unit) else {
                return Ok(Value::Int(0));
            };
            let twice = r.add(&r);
            let odd = q
                .div_mod_floor(&Big::from_i64(2))
                .is_some_and(|(_, m)| !m.is_zero());
            let up = match twice.cmp(&unit) {
                std::cmp::Ordering::Greater => true,
                std::cmp::Ordering::Equal => odd,
                std::cmp::Ordering::Less => false,
            };
            let q = if up { q.add(&Big::from_i64(1)) } else { q };
            Ok(q.mul(&unit).into_value())
        }
        (Value::Bool(b), None) => Ok(Value::Int(i64::from(*b))),
        (Value::Float(x), None) => {
            if x.is_nan() {
                return Err(err("ValueError: cannot convert float NaN to integer"));
            }
            if x.is_infinite() {
                return Err(err(
                    "OverflowError: cannot convert float infinity to integer",
                ));
            }
            let r = x.round_ties_even();
            if r < i64::MIN as f64 || r >= i64::MAX as f64 {
                if let Some(b) = crate::bigint::Big::from_f64(r) {
                    return Ok(b.into_value());
                }
                return Err(err("`round` result does not fit in Int"));
            }
            Ok(Value::Int(r as i64))
        }
        (Value::Int(_) | Value::Bool(_), Some(p)) => {
            let n = match &args[0] {
                Value::Int(n) => *n,
                Value::Bool(b) => i64::from(*b),
                _ => 0,
            };
            if p >= 0 {
                return Ok(Value::Int(n));
            }
            // A multiple of 10^-p, a half to the even one.
            if p < -19 {
                return Ok(Value::Int(0));
            }
            let unit = 10i128.pow(p.unsigned_abs() as u32);
            let (q, r) = (
                i128::from(n).div_euclid(unit),
                i128::from(n).rem_euclid(unit),
            );
            let up = 2 * r > unit || (2 * r == unit && q % 2 != 0);
            let whole = (q + i128::from(up)) * unit;
            match i64::try_from(whole) {
                Ok(w) => Ok(Value::Int(w)),
                Err(_) => python_round(&[
                    Value::Big(std::sync::Arc::new(crate::bigint::Big::from_i64(n))),
                    Value::Int(p),
                ]),
            }
        }
        (Value::Float(x), Some(p)) => Ok(Value::Float(round_float_places(*x, p))),
        (other, _) => Err(err(format!(
            "TypeError: type {} doesn't define __round__ method",
            crate::pyrt::kind_name(other)
        ))),
    }
}

/// `x` rounded at the `p`-th decimal place (before the point when `p` is below 0), by its
/// exact value, a half to even: the steps of Python's `float.__round__`.
fn round_float_places(x: f64, p: i64) -> f64 {
    if !x.is_finite() || x == 0.0 {
        return x;
    }
    if p >= 0 {
        // Past the last digit a Float can have, nothing changes.
        if p > 1100 {
            return x;
        }
        let places = p as usize;
        return format!("{:.places$}", x.abs())
            .parse::<f64>()
            .map_or(x, |v| v.copysign(x));
    }
    let m = p.unsigned_abs() as usize;
    if m > 400 {
        return 0.0f64.copysign(x);
    }
    let a = x.abs();
    let whole = format!("{:.0}", a.trunc());
    let more = a.fract() != 0.0;
    let digits: Vec<u8> = whole.bytes().collect();
    let k = digits.len();
    let (head, tail): (Vec<u8>, Vec<u8>) = if k > m {
        (digits[..k - m].to_vec(), digits[k - m..].to_vec())
    } else {
        let mut t = vec![b'0'; m - k];
        t.extend_from_slice(&digits);
        (vec![b'0'], t)
    };
    // The part cut off against one half of the place kept.
    let mut half = vec![b'0'; m];
    half[0] = b'5';
    let up = match tail.cmp(&half) {
        std::cmp::Ordering::Greater => true,
        std::cmp::Ordering::Less => false,
        std::cmp::Ordering::Equal => more || head.last().is_some_and(|d| (d - b'0') % 2 == 1),
    };
    let mut head = head;
    if up {
        let mut i = head.len();
        loop {
            if i == 0 {
                head.insert(0, b'1');
                break;
            }
            i -= 1;
            if head[i] == b'9' {
                head[i] = b'0';
            } else {
                head[i] += 1;
                break;
            }
        }
    }
    let mut text = String::from_utf8(head).unwrap_or_default();
    text.extend(std::iter::repeat_n('0', m));
    text.parse::<f64>().map_or(x, |v| v.copysign(x))
}

/// `pow(base, exponent, modulus)`: `base ** exponent % modulus` worked out without the power
/// itself, each product in 128 bits, so it is exact for every Int; a negative exponent takes
/// the inverse of `base` (Python 3.8). The result has the sign of `modulus`, as `%` gives it.
fn power_mod(base: &Value, exponent: &Value, modulus: &Value) -> Result<Value, LangError> {
    // A side past 64 bits (Python's rules only), with an exponent that is not negative: by
    // squaring, each product taken modulo `modulus` (DESIGN_V182).
    if [base, exponent, modulus].iter().any(|v| matches!(v, Value::Big(_))) {
        let big = |v: &Value| match v {
            Value::Big(b) => Some((**b).clone()),
            Value::Int(n) => Some(crate::bigint::Big::from_i64(*n)),
            Value::Bool(b) => Some(crate::bigint::Big::from_i64(i64::from(*b))),
            _ => None,
        };
        let (Some(b), Some(e), Some(m)) = (big(base), big(exponent), big(modulus)) else {
            return Err(err(
                "TypeError: pow() 3rd argument not allowed unless all arguments are integers",
            ));
        };
        if m.is_zero() {
            return Err(err("ValueError: pow() 3rd argument cannot be 0"));
        }
        let Some(mut k) = e.to_i64().filter(|k| *k >= 0) else {
            return Err(err("ValueError: pow() exponent too large or negative for a number past 64 bits"));
        };
        let modulo = |x: &crate::bigint::Big| x.div_mod_floor(&m).map(|(_, r)| r).unwrap_or_else(|| crate::bigint::Big::from_i64(0));
        let mut x = modulo(&b);
        let mut r = modulo(&crate::bigint::Big::from_i64(1));
        while k > 0 {
            if k & 1 == 1 {
                r = modulo(&r.mul(&x));
            }
            x = modulo(&x.mul(&x));
            k >>= 1;
        }
        return Ok(r.into_value());
    }
    let whole = |v: &Value| match v {
        Value::Int(n) => Some(*n),
        Value::Bool(b) => Some(i64::from(*b)),
        _ => None,
    };
    let (Some(b), Some(e), Some(m)) = (whole(base), whole(exponent), whole(modulus)) else {
        return Err(err(
            "TypeError: pow() 3rd argument not allowed unless all arguments are integers",
        ));
    };
    if m == 0 {
        return Err(err("ValueError: pow() 3rd argument cannot be 0"));
    }
    let n = i128::from(m).abs();
    let mut x = i128::from(b).rem_euclid(n);
    if e < 0 {
        // The inverse of `x` modulo `n`, by Euclid's steps.
        let (mut r0, mut r1, mut s0, mut s1) = (n, x, 0i128, 1i128);
        while r1 != 0 {
            let q = r0 / r1;
            (r0, r1) = (r1, r0 - q * r1);
            (s0, s1) = (s1, s0 - q * s1);
        }
        if r0 != 1 {
            return Err(err(
                "ValueError: base is not invertible for the given modulus",
            ));
        }
        x = s0.rem_euclid(n);
    }
    let mut k = e.unsigned_abs();
    let mut r: i128 = 1 % n;
    while k > 0 {
        if k & 1 == 1 {
            r = r * x % n;
        }
        x = x * x % n;
        k >>= 1;
    }
    if m < 0 && r != 0 {
        r -= n;
    }
    Ok(Value::Int(r as i64))
}

/// `base ** exponent`. Two Ints give an exact Int (or an overflow error); anything with a
/// Float gives a Float.
fn power(base: &Value, exponent: &Value) -> Result<Value, LangError> {
    // Python's whole numbers have no top: a power past 64 bits is a `Big` (DESIGN_V89).
    if crate::dict::python_rules_running() {
        match (base, exponent) {
            (Value::Int(b), Value::Int(e)) if *e >= 0 => {
                if let Ok(n) = int_power(*b, *e) {
                    return Ok(Value::Int(n));
                }
                return Ok(crate::bigint::Big::from_i64(*b).pow(*e as u64).into_value());
            }
            (Value::Big(b), Value::Int(e)) if *e >= 0 => return Ok(b.pow(*e as u64).into_value()),
            (Value::Big(_), Value::Int(_) | Value::Float(_) | Value::Big(_))
            | (Value::Int(_) | Value::Float(_), Value::Big(_)) => {
                let f = |v: &Value| match v {
                    Value::Big(b) => crate::value::big_to_float(b),
                    Value::Int(n) => Ok(*n as f64),
                    Value::Float(x) => Ok(*x),
                    _ => Ok(0.0),
                };
                return power(&Value::Float(f(base)?), &Value::Float(f(exponent)?));
            }
            _ => {}
        }
    }
    let (b, e) = match (base, exponent) {
        // Python's `2 ** -1` is 0.5.
        (Value::Int(b), Value::Int(e)) if *e < 0 && crate::dict::python_rules_running() => {
            (*b as f64, *e as f64)
        }
        (Value::Int(b), Value::Int(e)) => {
            if *e < 0 {
                return Err(err(
                    "`**` with two Ints needs an exponent of 0 or more; use a Float base for a negative power (`2.0 ** -1`)",
                ));
            }
            return int_power(*b, *e).map(Value::Int);
        }
        (Value::Int(b), Value::Float(e)) => (*b as f64, *e),
        (Value::Float(b), Value::Int(e)) => (*b, *e as f64),
        (Value::Float(b), Value::Float(e)) => (*b, *e),
        (l, r) => {
            return Err(err(format!(
                "Cannot apply `**` to {} and {}",
                type_name(l),
                type_name(r)
            )))
        }
    };
    if b == 0.0 && e < 0.0 {
        return Err(err(if crate::dict::python_rules_running() {
            "ZeroDivisionError: 0.0 cannot be raised to a negative power"
        } else {
            "Division by zero"
        }));
    }
    let result = float_power(b, e);
    if result.is_nan() {
        return Err(err(
            "`**` has no real result for a negative base with a fractional exponent",
        ));
    }
    Ok(Value::Float(result))
}

/// The largest Float below which every whole number is exact (2^53).
const MAX_EXACT_WHOLE: f64 = 9_007_199_254_740_992.0;
/// A whole-number power whose result lies in this range is computed in double-double
/// arithmetic; outside it the splitting below could overflow or lose bits to underflow.
const DD_POWER_RANGE: (f64, f64) = (1e-280, 1e280);

/// `b ** e` for Floats, using only the IEEE operations every platform rounds the same way
/// (`+ - * /`, `sqrt` and `floor`) in a fixed order, so every engine and platform gives the
/// same bits; the C runtime (`aot_runtime.c`, `ahs_float_power`) runs the same steps. Whole
/// exponents are repeated squaring, `0.5` / `-0.5` are `sqrt`, and every other exponent is
/// `exp(e * ln(b))` in double-double arithmetic (`general_power`). The platform's `pow` is
/// left only the cases IEEE 754 fixes exactly: a zero or infinite base, an infinite exponent.
fn float_power(b: f64, e: f64) -> f64 {
    if e == 0.0 {
        return 1.0;
    }
    if b.is_nan() || e.is_nan() {
        return f64::NAN;
    }
    let whole = e == e.trunc();
    if whole && e.abs() <= MAX_EXACT_WHOLE {
        return whole_power(b, e.abs() as u64, e < 0.0);
    }
    if e == 0.5 {
        return if b == 0.0 { 0.0 } else { b.sqrt() };
    }
    if e == -0.5 {
        return inverse_sqrt(b);
    }
    if b.is_finite() && e.is_finite() && b != 0.0 {
        if b > 0.0 {
            return general_power(b, e);
        }
        // A whole exponent this large is even, so the sign of the base drops out.
        return if whole {
            general_power(-b, e)
        } else {
            f64::NAN
        };
    }
    b.powf(e)
}

/// `ln 2` as a double-double: the nearest Float and what it leaves out.
pub(crate) const LN2: (f64, f64) = (std::f64::consts::LN_2, 2.319_046_813_846_299_6e-17);
/// `1 / ln 2`, to pick the power of two nearest a result.
const INV_LN2: f64 = std::f64::consts::LOG2_E;

/// `b ** e` for a finite `b > 0` and a finite `e`, as `exp(e * ln(b))` with every step in
/// double-double arithmetic. The roughly 100 bits carried leave the rounded result equal to
/// the correctly rounded one in every case tried (see `v4_tests`).
fn general_power(b: f64, e: f64) -> f64 {
    if let Some(v) = crate::det_math::power_quick(b, e) {
        return v;
    }
    let log = dd_ln(b);
    // Far outside the range of a Float: decide before the product itself can overflow.
    let rough = log.0 * e;
    if rough > 710.0 {
        return f64::INFINITY;
    }
    if rough < -746.0 {
        return 0.0;
    }
    dd_exp(dd_mul(log, (e, 0.0)))
}

/// `ln(x)` for a finite `x > 0`: `x = m * 2^k` with `m` in `[sqrt(1/2), sqrt(2))`, then
/// `ln(m) = 2 * atanh(z)` with `z = (m - 1) / (m + 1)`, summed as a fixed 23-term series.
pub(crate) fn dd_ln(x: f64) -> (f64, f64) {
    let (m, k) = split_exponent(x);
    let z = dd_div((m - 1.0, 0.0), two_sum(m, 1.0));
    let z2 = dd_mul(z, z);
    let mut sum = dd_div((1.0, 0.0), (45.0, 0.0));
    let mut odd = 43.0;
    while odd >= 1.0 {
        sum = dd_add(dd_mul(sum, z2), dd_div((1.0, 0.0), (odd, 0.0)));
        odd -= 2.0;
    }
    let series = dd_mul(z, sum);
    dd_add(
        dd_mul(LN2, (k as f64, 0.0)),
        (2.0 * series.0, 2.0 * series.1),
    )
}

/// `e ** t` rounded to a Float: `t = n * ln 2 + r`, the Taylor series of `exp(r / 512)` to
/// eleven terms, nine squarings, then an exact scaling by `2^n`.
pub(crate) fn dd_exp(t: (f64, f64)) -> f64 {
    let n = (t.0 * INV_LN2 + 0.5).floor();
    let shift = dd_mul(LN2, (n, 0.0));
    let r = dd_add(t, (-shift.0, -shift.1));
    let r = (r.0 * 0.001_953_125, r.1 * 0.001_953_125);
    let mut acc = (1.0, 0.0);
    let mut term = 11.0;
    while term >= 1.0 {
        acc = dd_add((1.0, 0.0), dd_div(dd_mul(acc, r), (term, 0.0)));
        term -= 1.0;
    }
    for _ in 0..9 {
        acc = dd_mul(acc, acc);
    }
    scale_by_power_of_two(acc.0 + acc.1, n as i64)
}

/// `x = m * 2^k` with `m` in `[sqrt(1/2), sqrt(2))`, for a finite `x > 0`.
pub(crate) fn split_exponent(x: f64) -> (f64, i64) {
    let mut x = x;
    let mut k = 0i64;
    if (x.to_bits() >> 52) & 0x7ff == 0 {
        // Subnormal: scale into the normal range first (an exact multiplication by 2^54).
        x *= 18_014_398_509_481_984.0;
        k = -54;
    }
    let bits = x.to_bits();
    k += ((bits >> 52) & 0x7ff) as i64 - 1023;
    let mut m = f64::from_bits((bits & !(0x7ff << 52)) | (1023 << 52));
    if m >= std::f64::consts::SQRT_2 {
        m *= 0.5;
        k += 1;
    }
    (m, k)
}

/// `2^n` for `n` in `-1022..=1023`.
fn power_of_two(n: i64) -> f64 {
    f64::from_bits(((n + 1023) as u64) << 52)
}

/// `x * 2^n`, exact unless the result is subnormal or overflows (then rounded once).
pub(crate) fn scale_by_power_of_two(x: f64, n: i64) -> f64 {
    let mut x = x;
    let mut n = n;
    while n > 1000 {
        x *= power_of_two(1000);
        n -= 1000;
    }
    while n < -1000 {
        x *= power_of_two(-1000);
        n += 1000;
    }
    x * power_of_two(n)
}

/// `a + b` as a rounded sum and its exact rounding error.
pub(crate) fn two_sum(a: f64, b: f64) -> (f64, f64) {
    let s = a + b;
    let bb = s - a;
    (s, (a - (s - bb)) + (b - bb))
}

pub(crate) fn dd_add(x: (f64, f64), y: (f64, f64)) -> (f64, f64) {
    let (s, e) = two_sum(x.0, y.0);
    let e = e + (x.1 + y.1);
    let hi = s + e;
    (hi, e - (hi - s))
}

pub(crate) fn dd_div(x: (f64, f64), y: (f64, f64)) -> (f64, f64) {
    let q1 = x.0 / y.0;
    let p = dd_mul(y, (q1, 0.0));
    let r = dd_add(x, (-p.0, -p.1));
    let q2 = r.0 / y.0;
    let hi = q1 + q2;
    (hi, q2 - (hi - q1))
}

/// `1 / sqrt(b)`: one division, then one correction step from the residual `1 - b * y * y`
/// computed in double-double, which removes the second rounding.
fn inverse_sqrt(b: f64) -> f64 {
    let y = 1.0 / b.sqrt();
    if !(y.is_finite() && y > 0.0 && (1e-140..=1e140).contains(&y)) {
        return y;
    }
    let (hi, lo) = dd_mul(two_prod(y, y), (b, 0.0));
    let residual = (1.0 - hi) - lo;
    y + 0.5 * y * residual
}

/// `b ** n` or `b ** -n` for a whole `n >= 1`: the correctly rounded result in practice
/// (double-double squaring), or plain squaring when the result leaves `DD_POWER_RANGE`.
fn whole_power(b: f64, n: u64, negative: bool) -> f64 {
    // One multiplication is already correctly rounded: `x ** 2` needs no wider arithmetic.
    if !negative && (n == 1 || n == 2) {
        return if n == 2 { b * b } else { b };
    }
    let plain = plain_power(b, n);
    if !(plain.abs() >= DD_POWER_RANGE.0 && plain.abs() <= DD_POWER_RANGE.1) {
        return if negative {
            plain_power(1.0 / b, n)
        } else {
            plain
        };
    }
    let mut acc = (1.0, 0.0);
    let mut square = (b, 0.0);
    let mut left = n;
    while left > 0 {
        if left & 1 == 1 {
            acc = dd_mul(acc, square);
        }
        left >>= 1;
        if left > 0 {
            square = dd_mul(square, square);
        }
    }
    let (hi, lo) = acc;
    if !negative {
        return hi;
    }
    // 1 / (hi + lo): one division, then one correction step from the exact residual.
    let q = 1.0 / hi;
    let (p, err) = two_prod(q, hi);
    let residual = ((1.0 - p) - err) - q * lo;
    q + residual / hi
}

fn plain_power(b: f64, n: u64) -> f64 {
    let mut acc = 1.0;
    let mut square = b;
    let mut left = n;
    while left > 0 {
        if left & 1 == 1 {
            acc *= square;
        }
        left >>= 1;
        if left > 0 {
            square *= square;
        }
    }
    acc
}

/// Dekker's split of a Float into two halves of at most 26 significant bits.
fn dd_split(a: f64) -> (f64, f64) {
    let c = 134_217_729.0 * a;
    let hi = c - (c - a);
    (hi, a - hi)
}

/// `a * b` as a rounded product and its exact rounding error.
pub(crate) fn two_prod(a: f64, b: f64) -> (f64, f64) {
    let p = a * b;
    let (ah, al) = dd_split(a);
    let (bh, bl) = dd_split(b);
    let err = ((ah * bh - p) + ah * bl + al * bh) + al * bl;
    (p, err)
}

/// The product of two double-double numbers.
pub(crate) fn dd_mul(x: (f64, f64), y: (f64, f64)) -> (f64, f64) {
    let (p, err) = two_prod(x.0, y.0);
    let err = err + (x.0 * y.1 + x.1 * y.0);
    let hi = p + err;
    (hi, err - (hi - p))
}

/// Exact integer power by squaring; the C runtime runs the same steps.
fn int_power(mut base: i64, mut exponent: i64) -> Result<i64, LangError> {
    let overflow = || err("Integer overflow");
    let mut result: i64 = 1;
    while exponent > 0 {
        if exponent & 1 == 1 {
            result = result.checked_mul(base).ok_or_else(overflow)?;
        }
        exponent >>= 1;
        if exponent > 0 {
            base = base.checked_mul(base).ok_or_else(overflow)?;
        }
    }
    Ok(result)
}

/// Calls a standard-library function; `Ok(None)` if `name` is not one of them.
pub(crate) fn call_function(name: &str, args: &[Value]) -> Result<Option<Value>, LangError> {
    call_function_checked(name, args, true)
}

/// [`call_function`] for a caller that knows whether any value can hold a secret yet. With
/// `may_hold_secrets` false the arguments are not searched for one: the search visits every
/// element of a collection, which would make `len(xs)` cost as much as reading all of `xs`.
pub(crate) fn call_function_checked(
    name: &str,
    args: &[Value],
    may_hold_secrets: bool,
) -> Result<Option<Value>, LangError> {
    if !is_stdlib_function(name) {
        return Ok(None);
    }
    // Unpacking only checks the list's length; secret elements pass through still sealed.
    if name == CONTRACT_FN {
        return Err(contract_failed(args));
    }
    if name == FUEL_FN {
        // `true`, so that it can stand as the condition of a comprehension.
        return take_fuel().map(|()| Some(Value::Bool(true)));
    }
    if name == INT_LIST_FN {
        expect_arity(name, args, 1)?;
        let all = match &args[0] {
            Value::List(list) => match list.items() {
                crate::list::Items::Int(_) => true,
                crate::list::Items::Any(values) => {
                    values.iter().all(|v| matches!(v, Value::Int(_)))
                }
                crate::list::Items::Float(v) => v.is_empty(),
                crate::list::Items::Bool(v) => v.is_empty(),
            },
            _ => false,
        };
        return Ok(Some(Value::Bool(all)));
    }
    if may_hold_secrets && name != UNPACK_FN {
        let all: Vec<&Value> = args.iter().collect();
        reject_secrets(name, &all)?;
    }
    let value = match name {
        "len" => {
            expect_arity(name, args, 1)?;
            match &args[0] {
                Value::List(items) => Value::Int(items.len() as i64),
                Value::Str(s) => Value::Int(s.char_len() as i64),
                Value::Map(map) => Value::Int(map.len() as i64),
                other => return Err(err(format!("`len` of a {} value", type_name(other)))),
            }
        }
        "sum" => {
            expect_arity(name, args, 1)?;
            match &args[0] {
                Value::List(items) => {
                    // Whole numbers kept as such add up without a value per item, unless
                    // the total leaves 64 bits.
                    if let crate::list::Items::Int(v) = items.items() {
                        if let Some(total) = v.iter().try_fold(0i64, |t, n| t.checked_add(*n)) {
                            return Ok(Some(Value::Int(total)));
                        }
                    }
                    if crate::dict::python_rules_running() {
                        if let Some(total) = python_float_sum(items) {
                            return Ok(Some(total));
                        }
                    }
                    let mut total = Value::Int(0);
                    for item in items.iter() {
                        total = eval_arith("+", total, item)?;
                    }
                    total
                }
                other => {
                    if let Some(numbers) = int_keys_any_order(other) {
                        if let Some(total) = numbers.iter().try_fold(0i64, |t, n| t.checked_add(*n))
                        {
                            return Ok(Some(Value::Int(total)));
                        }
                    }
                    if let Some(list) = keys_as_list(other) {
                        return call_function(name, &[list]);
                    }
                    return Err(err(format!(
                        "`sum` expects a List, found {}",
                        type_name(other)
                    )));
                }
            }
        }
        "sorted" => {
            expect_arity(name, args, 1)?;
            if let Some(mut numbers) = int_keys_any_order(&args[0]) {
                numbers.sort_unstable();
                return Ok(Some(Value::list(
                    numbers.into_iter().map(Value::Int).collect(),
                )));
            }
            Value::list(sorted_values(iteration_items(args[0].clone())?, name)?)
        }
        "reversed" => {
            expect_arity(name, args, 1)?;
            match &args[0] {
                Value::Map(_) if keys_as_list(&args[0]).is_some() => {
                    let keys = keys_as_list(&args[0]).unwrap_or(Value::Unit);
                    return call_function(name, &[keys]);
                }
                Value::List(items) => {
                    let mut out = items.items().clone();
                    out.reverse();
                    // `t[::-1]` of a tuple is one.
                    Value::List(List::from_items(out).shaped(items.shape()))
                }
                Value::Str(s) => Value::Str(s.chars().rev().collect()),
                other => {
                    return Err(err(format!(
                        "`reversed` expects a List or String, found {}",
                        type_name(other)
                    )))
                }
            }
        }
        "int" => {
            expect_arity(name, args, 1)?;
            match &args[0] {
                Value::Int(n) => Value::Int(*n),
                Value::Big(b) => Value::Big(b.clone()),
                Value::Bool(b) => Value::Int(i64::from(*b)),
                Value::Float(f) => {
                    let t = f.trunc();
                    if t.is_finite()
                        && !(t >= i64::MIN as f64 && t < i64::MAX as f64)
                        && crate::dict::python_rules_running()
                    {
                        return Ok(Some(
                            crate::bigint::Big::from_f64(t)
                                .map(crate::bigint::Big::into_value)
                                .ok_or_else(|| err(format!("Cannot convert {f} to Int")))?,
                        ));
                    }
                    if !t.is_finite() || t < i64::MIN as f64 || t >= i64::MAX as f64 {
                        return Err(err(format!("Cannot convert {f} to Int")));
                    }
                    Value::Int(t as i64)
                }
                Value::Str(s) => parse_int(s)?,
                other => {
                    return Err(err(format!(
                        "Cannot convert a {} value to Int",
                        type_name(other)
                    )))
                }
            }
        }
        "float" => {
            expect_arity(name, args, 1)?;
            match &args[0] {
                Value::Int(n) => Value::Float(*n as f64),
                Value::Big(b) => Value::Float(crate::value::big_to_float(b)?),
                Value::Bool(b) => Value::Float(f64::from(u8::from(*b))),
                Value::Float(f) => Value::Float(*f),
                Value::Str(s) => parse_float(s)?,
                other => {
                    return Err(err(format!(
                        "Cannot convert a {} value to Float",
                        type_name(other)
                    )))
                }
            }
        }
        "str" => {
            expect_arity(name, args, 1)?;
            Value::Str(crate::Text::from(args[0].to_string()))
        }
        "round" if crate::dict::python_rules_running() => python_round(args)?,
        "round" if args.len() == 2 => round_places(&args[0], &args[1])?,
        "round" | "floor" | "ceil" => {
            expect_arity(name, args, 1)?;
            match &args[0] {
                Value::Int(n) => Value::Int(*n),
                Value::Float(f) => {
                    let whole = match name {
                        "round" => f.round(),
                        "floor" => f.floor(),
                        _ => f.ceil(),
                    };
                    if !whole.is_finite() || whole < i64::MIN as f64 || whole >= i64::MAX as f64 {
                        return Err(err(format!("`{name}` result does not fit in Int")));
                    }
                    Value::Int(whole as i64)
                }
                other => {
                    return Err(err(format!(
                        "`{name}` expects a number, found {}",
                        type_name(other)
                    )))
                }
            }
        }
        "sqrt" => {
            expect_arity(name, args, 1)?;
            let x = match &args[0] {
                Value::Int(n) => *n as f64,
                Value::Float(f) => *f,
                Value::Big(b) => crate::value::big_to_float(b)?,
                other => {
                    return Err(err(format!(
                        "`sqrt` expects a number, found {}",
                        type_name(other)
                    )))
                }
            };
            if x < 0.0 {
                return Err(err("`sqrt` of a negative number"));
            }
            Value::Float(x.sqrt())
        }
        "log" | "log2" | "log10" if args.len() == 1 && big_past_float(&args[0]) => {
            big_log(name, &args[0])?
        }
        "sin" | "cos" | "tan" | "asin" | "acos" | "atan" | "exp" | "log2" | "log10" => {
            expect_arity(name, args, 1)?;
            let x = number_arg(name, &args[0])?;
            let found = match name {
                "sin" => crate::det_math::sin(x),
                "cos" => crate::det_math::cos(x),
                "tan" => crate::det_math::tan(x),
                "asin" => crate::det_math::asin(x),
                "acos" => crate::det_math::acos(x),
                "atan" => Some(crate::det_math::atan(x)),
                "exp" => crate::det_math::exp(x),
                "log2" => crate::det_math::log2(x),
                _ => crate::det_math::log10(x),
            };
            Value::Float(found.ok_or_else(|| math_domain(name, x))?)
        }
        "log" if args.len() == 2 => {
            let x = number_arg(name, &args[0])?;
            let base = number_arg(name, &args[1])?;
            match crate::det_math::log_base(x, base) {
                Some(v) => Value::Float(v),
                None if x > 0.0 || x.is_nan() => {
                    return Err(err(format!(
                        "`log` needs a base that is positive and not 1, found {}",
                        args[1]
                    )))
                }
                None => return Err(math_domain(name, x)),
            }
        }
        "log" => {
            expect_arity(name, args, 1)?;
            let x = number_arg(name, &args[0])?;
            Value::Float(crate::det_math::log(x).ok_or_else(|| math_domain(name, x))?)
        }
        "atan2" | "hypot" => {
            expect_arity(name, args, 2)?;
            let a = number_arg(name, &args[0])?;
            let b = number_arg(name, &args[1])?;
            Value::Float(if name == "atan2" {
                crate::det_math::atan2(a, b)
            } else {
                crate::det_math::hypot(a, b)
            })
        }
        "pow" if args.len() == 3 => power_mod(&args[0], &args[1], &args[2])?,
        "pow" | POW_FN => {
            expect_arity("pow", args, 2)?;
            power(&args[0], &args[1])?
        }
        MAXBY_FN | MINBY_FN => {
            expect_arity(name, args, 1)?;
            let (keys, items) = by_pairs(&args[0])?;
            by_best(keys, items, name == MINBY_FN)?
        }
        BY_FN => {
            expect_arity("by", args, 1)?;
            let (keys, items) = by_pairs(&args[0])?;
            by_sorted(&keys, items)?
        }
        "fmt" | FMT_FN => {
            expect_arity("fmt", args, 2)?;
            match &args[1] {
                Value::Str(spec) => Value::Str(crate::Text::from(format_value(&args[0], spec)?)),
                other => {
                    return Err(err(format!(
                        "`fmt` expects the format as a String, found {}",
                        type_name(other)
                    )))
                }
            }
        }
        "gcd" | "lcm" if args.len() == 2 && args.iter().any(|a| matches!(a, Value::Big(_))) => {
            big_gcd_lcm(name, &args[0], &args[1])?
        }
        "gcd" | "lcm" => {
            expect_arity(name, args, 2)?;
            let (a, b) = match (&args[0], &args[1]) {
                (Value::Int(a), Value::Int(b)) => (*a, *b),
                _ => return Err(err(format!("`{name}` expects two Int arguments"))),
            };
            let g = gcd_u64(a.unsigned_abs(), b.unsigned_abs());
            let result = if name == "gcd" {
                g
            } else {
                // `gcd` is 0 only when both inputs are 0, and then `lcm` is 0 too.
                match a.unsigned_abs().checked_div(g) {
                    None => 0,
                    Some(reduced) => reduced
                        .checked_mul(b.unsigned_abs())
                        .ok_or_else(|| err("`lcm` overflowed Int"))?,
                }
            };
            Value::Int(i64::try_from(result).map_err(|_| err(format!("`{name}` overflowed Int")))?)
        }
        "even" | "odd" => {
            expect_arity(name, args, 1)?;
            match &args[0] {
                Value::Int(n) => Value::Bool((n % 2 == 0) == (name == "even")),
                other => {
                    return Err(err(format!(
                        "`{name}` expects an Int, found {}",
                        type_name(other)
                    )))
                }
            }
        }
        "digits" => {
            expect_arity(name, args, 1)?;
            match &args[0] {
                Value::Int(n) => Value::list(
                    n.unsigned_abs()
                        .to_string()
                        .bytes()
                        .map(|b| Value::Int(i64::from(b - b'0')))
                        .collect(),
                ),
                other => {
                    return Err(err(format!(
                        "`digits` expects an Int, found {}",
                        type_name(other)
                    )))
                }
            }
        }
        "csv" => {
            expect_arity(name, args, 1)?;
            match &args[0] {
                Value::Str(text) => parse_csv(text)?,
                other => {
                    return Err(err(format!(
                        "`csv` expects a String argument, found {}",
                        type_name(other)
                    )))
                }
            }
        }
        "matmul" => {
            expect_arity(name, args, 2)?;
            matmul(&args[0], &args[1])?
        }
        "type" => {
            expect_arity(name, args, 1)?;
            match &args[0] {
                Value::Model(record) => Value::Str(crate::Text::from(record.name())),
                other => Value::Str(crate::Text::from(type_name(other))),
            }
        }
        TALLY_FN => {
            expect_arity(name, args, 1)?;
            let mut out = crate::Dict::new();
            let mut count = |item: &Value| -> Result<(), LangError> {
                let key = crate::map_keys::key_of(item)?;
                match out.get_mut(&key) {
                    Some(Value::Int(n)) => *n += 1,
                    _ => {
                        out.insert(crate::Text::from(key.as_ref()), Value::Int(1));
                    }
                }
                Ok(())
            };
            match &args[0] {
                Value::Str(s) => {
                    for c in s.chars() {
                        count(&Value::Str(crate::Text::from(c)))?;
                    }
                }
                Value::List(items) => {
                    for item in items.iter() {
                        count(&item)?;
                    }
                }
                other => {
                    for item in iteration_items(other.clone())? {
                        count(&item)?;
                    }
                }
            }
            Value::map(out)
        }
        FLAT_FN => {
            expect_arity(name, args, 1)?;
            match &args[0] {
                Value::List(parts) => {
                    let mut out: Vec<Value> = Vec::new();
                    for part in parts.iter() {
                        match part {
                            Value::List(inner) => out.extend(inner.iter()),
                            other => {
                                return Err(err(format!(
                                    "`{name}` expects a List of Lists, found {}",
                                    type_name(&other)
                                )))
                            }
                        }
                    }
                    Value::list(out)
                }
                other => {
                    return Err(err(format!(
                        "`{name}` expects a List of Lists, found {}",
                        type_name(other)
                    )))
                }
            }
        }
        PAIRS_FN => {
            expect_arity(name, args, 1)?;
            match &args[0] {
                Value::Map(map) => Value::list(
                    map.iter()
                        .map(|(k, v)| pair(crate::map_keys::value_of(k), v.clone()))
                        .collect(),
                ),
                other => other.clone(),
            }
        }
        "counts" => {
            expect_arity(name, args, 1)?;
            let mut out = crate::Dict::new();
            for item in iteration_items(args[0].clone())? {
                let key = match item {
                    Value::Str(s) => s,
                    other => crate::Text::from(other.to_string()),
                };
                match out.get_mut(&key) {
                    Some(Value::Int(n)) => *n += 1,
                    Some(_) => {}
                    None => {
                        out.insert(key, Value::Int(1));
                    }
                }
            }
            Value::map(out)
        }
        "zip" => {
            expect_arity(name, args, 2)?;
            let left = iteration_items(args[0].clone())?;
            let right = iteration_items(args[1].clone())?;
            Value::list(
                left.into_iter()
                    .zip(right)
                    .map(|(l, r)| pair(l, r))
                    .collect(),
            )
        }
        "enumerate" => {
            expect_arity(name, args, 1)?;
            Value::list(
                iteration_items(args[0].clone())?
                    .into_iter()
                    .enumerate()
                    .map(|(i, v)| pair(Value::Int(i as i64), v))
                    .collect(),
            )
        }
        "any" | "all" => {
            expect_arity(name, args, 1)?;
            let mut result = name == "all";
            for item in iteration_items(args[0].clone())? {
                let truth = match item {
                    Value::Bool(b) => b,
                    Value::Secret(_) => {
                        return Err(err(format!("`{name}` expects Bool elements, found secret")))
                    }
                    other => other.as_bool().map_err(|_| {
                        err(format!(
                            "`{name}` expects elements usable as conditions (Bool, number, \
                             String, List or Map), found {}",
                            type_name(&other)
                        ))
                    })?,
                };
                if truth != result {
                    result = truth;
                    break;
                }
            }
            Value::Bool(result)
        }
        UNPACK_FN => {
            expect_arity(name, args, 2)?;
            let want = match &args[1] {
                Value::Int(n) => *n,
                _ => return Err(err("internal: unpack width must be an Int")),
            };
            match &args[0] {
                Value::List(items) if items.len() as i64 == want => args[0].clone(),
                Value::List(items) => {
                    return Err(err(format!(
                        "Cannot unpack a list of {} element(s) into {want} names",
                        items.len()
                    )))
                }
                Value::Secret(_) => {
                    return Err(LangError::SecretLeak("Cannot unpack a secret value".into()))
                }
                // Python's `for k, v in ["ab", "cd"]`: a text of as many characters as names
                // gives one to each (docs/DESIGN_V144.md).
                Value::Str(t)
                    if crate::dict::python_rules_running()
                        && t.as_str().chars().count() as i64 == want =>
                {
                    Value::list(
                        t.as_str()
                            .chars()
                            .map(|c| {
                                Value::Str(crate::Text::from(c.encode_utf8(&mut [0; 4]) as &str))
                            })
                            .collect(),
                    )
                }
                Value::Str(t) if crate::dict::python_rules_running() => {
                    let n = t.as_str().chars().count();
                    return Err(err(if (n as i64) < want {
                        format!(
                            "ValueError: not enough values to unpack (expected {want}, got {n})"
                        )
                    } else {
                        format!("ValueError: too many values to unpack (expected {want})")
                    }));
                }
                other => {
                    return Err(err(format!(
                        "Cannot unpack a {} value into {want} names",
                        type_name(other)
                    )))
                }
            }
        }
        _ => return Ok(None),
    };
    Ok(Some(value))
}

/// Calls a non-mutating standard-library method; `Ok(None)` if the target type has no such
/// library method (the caller then reports its own error).
/// A CSV cell as a value: `-?digits` that fits an Int becomes an Int, `-?digits.digits` a
/// Float, anything else (and every quoted cell) stays a String.
fn csv_cell(cell: &str, quoted: bool) -> Value {
    if quoted {
        return Value::Str(crate::Text::from(cell));
    }
    let body = cell.strip_prefix('-').unwrap_or(cell);
    let all_digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    if all_digits(body) {
        if let Ok(n) = cell.parse::<i64>() {
            return Value::Int(n);
        }
    } else if let Some((whole, frac)) = body.split_once('.') {
        if all_digits(whole) && all_digits(frac) {
            if let Ok(f) = cell.parse::<f64>() {
                return Value::Float(f);
            }
        }
    }
    Value::Str(crate::Text::from(cell))
}

/// Splits one CSV line into `(cell, quoted)` pairs; `"a,b"` and `""` inside quotes are honoured.
fn csv_split(line: &str, row: usize) -> Result<Vec<(String, bool)>, LangError> {
    let mut cells = Vec::new();
    let mut chars = line.chars().peekable();
    loop {
        let mut cell = String::new();
        let quoted = chars.peek() == Some(&'"');
        if quoted {
            chars.next();
            loop {
                match chars.next() {
                    Some('"') if chars.peek() == Some(&'"') => {
                        chars.next();
                        cell.push('"');
                    }
                    Some('"') => break,
                    Some(c) => cell.push(c),
                    None => return Err(err(format!("`csv`: unterminated quote on line {row}"))),
                }
            }
            if !matches!(chars.peek(), None | Some(',')) {
                return Err(err(format!(
                    "`csv`: text after a closing quote on line {row}"
                )));
            }
        } else {
            while let Some(&c) = chars.peek() {
                if c == ',' {
                    break;
                }
                cell.push(c);
                chars.next();
            }
        }
        cells.push((cell, quoted));
        if chars.next().is_none() {
            return Ok(cells);
        }
    }
}

/// `csv(text)`: the rows after the header line, each a map from header name to cell value.
/// Blank lines are skipped and a trailing `\r` is dropped.
fn parse_csv(text: &str) -> Result<Value, LangError> {
    let mut lines = text
        .split('\n')
        .map(|l| l.strip_suffix('\r').unwrap_or(l))
        .enumerate()
        .filter(|(_, l)| !l.is_empty());
    let Some((_, header_line)) = lines.next() else {
        return Ok(Value::list(Vec::new()));
    };
    let header: Vec<String> = csv_split(header_line, 1)?
        .into_iter()
        .map(|(c, _)| c)
        .collect();
    for (i, name) in header.iter().enumerate() {
        if header[..i].contains(name) {
            return Err(err(format!("`csv`: column `{name}` appears twice")));
        }
    }
    let mut rows = Vec::new();
    for (idx, line) in lines {
        let cells = csv_split(line, idx + 1)?;
        if cells.len() != header.len() {
            return Err(err(format!(
                "`csv`: line {} has {} cells, the header has {}",
                idx + 1,
                cells.len(),
                header.len()
            )));
        }
        let row: BTreeMap<String, Value> = header
            .iter()
            .cloned()
            .zip(cells.iter().map(|(c, q)| csv_cell(c, *q)))
            .collect();
        rows.push(Value::map(row));
        check_len(rows.len(), "csv")?;
    }
    Ok(Value::list(rows))
}

/// `a @ b` / `matmul(a, b)`: product of two matrices given as lists of equal-length rows.
fn matmul(a: &Value, b: &Value) -> Result<Value, LangError> {
    fn rows<'v>(
        m: &'v Value,
        which: &str,
    ) -> Result<Vec<std::borrow::Cow<'v, [Value]>>, LangError> {
        let Value::List(rows) = m else {
            return Err(err(format!(
                "`matmul`: the {which} matrix must be a List of rows, found {}",
                type_name(m)
            )));
        };
        let no_row = |other: &Value| {
            err(format!(
                "`matmul`: a row of the {which} matrix is a {}, not a List",
                type_name(other)
            ))
        };
        match rows.view() {
            ListView::Any(rows) => rows
                .iter()
                .map(|r| match r {
                    Value::List(cells) => Ok(cells.values()),
                    other => Err(no_row(other)),
                })
                .collect(),
            // A list of plain numbers has no rows.
            _ => match rows.first() {
                Some(other) => Err(no_row(&other)),
                None => Ok(Vec::new()),
            },
        }
    }
    let (left, right) = (rows(a, "left")?, rows(b, "right")?);
    let inner = right.len();
    let cols = right.first().map_or(0, |r| r.len());
    if right.iter().any(|r| r.len() != cols) {
        return Err(err(
            "`matmul`: the rows of the right matrix differ in length",
        ));
    }
    check_len(left.len().saturating_mul(cols), "matmul")?;
    let mut out = Vec::with_capacity(left.len());
    for row in &left {
        if row.len() != inner {
            return Err(err(format!(
                "`matmul`: a left row has {} values but the right matrix has {inner} rows",
                row.len()
            )));
        }
        let mut cells = Vec::with_capacity(cols);
        for j in 0..cols {
            let mut acc = Value::Int(0);
            for (k, (x, right_row)) in row.iter().zip(&right).enumerate() {
                let product = eval_arith("*", x.clone(), right_row[j].clone())?;
                acc = if k == 0 {
                    product
                } else {
                    eval_arith("+", acc, product)?
                };
            }
            cells.push(acc);
        }
        out.push(Value::list(cells));
    }
    Ok(Value::list(out))
}

pub(crate) fn call_method(
    target: &Value,
    method: &str,
    args: &[Value],
) -> Result<Option<Value>, LangError> {
    let label = MethodLabel::new(method);
    let what: &str = &label;
    let arity = |n: usize| expect_arity(what, args, n);
    // The target and the arguments: on the stack for the few a method takes.
    let mut few = [target; 4];
    let many: Vec<&Value>;
    let all: &[&Value] = if args.len() < few.len() {
        for (slot, arg) in few[1..].iter_mut().zip(args) {
            *slot = arg;
        }
        &few[..=args.len()]
    } else {
        many = std::iter::once(target).chain(args).collect();
        &many
    };
    if let Value::List(items) = target {
        if let Some(done) = crate::pybytes::method(items, method, args) {
            reject_secrets(what, all)?;
            return done.map(Some);
        }
    }
    let value = match (target, method) {
        (Value::List(items), "join") => {
            arity(1)?;
            reject_secrets(what, all)?;
            Value::Str(crate::Text::from(render_join(
                &items.values(),
                str_arg(what, &args[0])?,
            )?))
        }
        (Value::List(items), "contains") => {
            arity(1)?;
            reject_secrets(what, all)?;
            Value::Bool(searched(loose_matches(items, &args[0]).next())?.is_some())
        }
        (Value::List(items), "count") => {
            arity(1)?;
            reject_secrets(what, all)?;
            let n = searched(loose_matches(items, &args[0]).count())?;
            Value::Int(n as i64)
        }
        (Value::Str(s), "count") => {
            // Occurrences that do not overlap, as in Python; the empty text fits between every
            // two characters and at both ends.
            arity(1)?;
            reject_secrets(what, all)?;
            Value::Int(s.matches(str_arg(what, &args[0])?).count() as i64)
        }
        (Value::List(items), "slice") => {
            arity(2)?;
            let bounds: Vec<&Value> = args.iter().collect();
            reject_secrets(what, &bounds)?;
            let (s, e) = slice_bounds(&args[0], &args[1], items.len())?;
            Value::List(List::from_items(items.items().slice(s, e)).shaped(items.shape()))
        }
        (Value::List(items), "binary_search") => {
            arity(1)?;
            reject_secrets(what, all)?;
            let mut probe = items.to_vec();
            probe.push(args[0].clone());
            check_orderable(&probe, what)?;
            probe.pop();
            let found = probe.binary_search_by(|item| total_order(item, &args[0]));
            Value::Int(found.map_or(-1, |p| p as i64))
        }
        (Value::List(items), "index") => {
            arity(1)?;
            reject_secrets(what, all)?;
            let pos = searched(loose_matches(items, &args[0]).next())?;
            Value::Int(pos.map_or(-1, |p| p as i64))
        }
        (Value::Str(s), "lines") => {
            arity(0)?;
            Value::list(
                s.lines()
                    .map(|l| Value::Str(crate::Text::from(l)))
                    .collect(),
            )
        }
        (Value::Str(s), "chars") => {
            arity(0)?;
            Value::list(
                s.chars()
                    .map(|c| Value::Str(crate::Text::from(c)))
                    .collect(),
            )
        }
        (Value::Str(s), "split") if args.is_empty() => {
            Value::list(crate::interpreter::split_text(s, ""))
        }
        (Value::Str(s), "replace") => {
            arity(2)?;
            reject_secrets(what, all)?;
            let from = str_arg(what, &args[0])?;
            let to = str_arg(what, &args[1])?;
            if from.is_empty() && crate::dict::python_rules_running() {
                // Python puts `to` before every character and at the end.
                let mut out = String::with_capacity(s.len() + to.len() * (s.char_len() + 1));
                out.push_str(to);
                for c in s.chars() {
                    out.push(c);
                    out.push_str(to);
                }
                check_len(out.chars().count(), what)?;
                return Ok(Some(Value::Str(crate::Text::from(out))));
            }
            if from.is_empty() {
                return Err(err("`.replace()` needs a non-empty pattern"));
            }
            let out = s.replace(from, to);
            check_len(out.chars().count(), what)?;
            Value::Str(crate::Text::from(out))
        }
        // `name.startswith((".", "_"))`: any of them.
        (Value::Str(s), "starts_with" | "startswith" | "ends_with" | "endswith") if matches!(args.first(), Some(Value::List(l)) if l.is_tuple()) =>
        {
            arity(1)?;
            let start = method.starts_with('s');
            let mut found = false;
            for part in iteration_items(args[0].clone())? {
                let part = str_arg(what, &part)?;
                found |= if start {
                    s.starts_with(part)
                } else {
                    s.ends_with(part)
                };
            }
            Value::Bool(found)
        }
        (Value::Str(s), "starts_with" | "startswith") => {
            arity(1)?;
            reject_secrets(what, all)?;
            Value::Bool(s.starts_with(str_arg(what, &args[0])?))
        }
        (Value::Str(s), "ends_with" | "endswith") => {
            arity(1)?;
            reject_secrets(what, all)?;
            Value::Bool(s.ends_with(str_arg(what, &args[0])?))
        }
        (Value::Str(s), "find") => {
            arity(1)?;
            reject_secrets(what, all)?;
            let needle = str_arg(what, &args[0])?;
            match s.find(needle) {
                Some(byte_pos) if s.is_ascii_text() => Value::Int(byte_pos as i64),
                Some(byte_pos) => Value::Int(s[..byte_pos].chars().count() as i64),
                None => Value::Int(-1),
            }
        }
        (Value::Str(sep), "join") => {
            arity(1)?;
            reject_secrets(what, all)?;
            match &args[0] {
                Value::List(items) => {
                    Value::Str(crate::Text::from(render_join(&items.values(), sep)?))
                }
                other
                    if crate::dict::python_rules_running()
                        && matches!(other, Value::Str(_) | Value::Map(_)) =>
                {
                    let items = iteration_items(other.clone())?;
                    Value::Str(crate::Text::from(render_join(&items, sep)?))
                }
                other => {
                    return Err(err(format!(
                        "`.join()` expects a List, found {}",
                        type_name(other)
                    )))
                }
            }
        }
        (Value::Str(s), "slice") => {
            arity(2)?;
            reject_secrets(what, all)?;
            let (a, b) = slice_bounds(&args[0], &args[1], s.char_len())?;
            Value::Str(crate::Text::from(s.char_slice(a, b)))
        }
        (Value::Str(s), "repeat") => {
            arity(1)?;
            reject_secrets(what, all)?;
            repeat_str(s, &args[0])?
        }
        (Value::Map(map), "values") => {
            arity(0)?;
            Value::list(map.values().cloned().collect())
        }
        (Value::Map(map), "items") => {
            arity(0)?;
            Value::list(
                map.iter()
                    .map(|(k, v)| pair(crate::map_keys::value_of(k), v.clone()))
                    .collect(),
            )
        }
        (Value::Map(map), "get") => {
            arity(2)?;
            let key = crate::map_keys::key_of(&args[0])?;
            map.get(&key).cloned().unwrap_or_else(|| args[1].clone())
        }
        _ => return Ok(None),
    };
    Ok(Some(value))
}

fn repeat_count(n: &Value, what: &str) -> Result<usize, LangError> {
    match n {
        Value::Int(n) => Ok(usize::try_from(*n).unwrap_or(0)),
        other => Err(err(format!(
            "`{what}` needs an Int count, found {}",
            type_name(other)
        ))),
    }
}

fn repeat_str(s: &str, n: &Value) -> Result<Value, LangError> {
    let count = repeat_count(n, "repeat")?;
    check_len(s.chars().count().saturating_mul(count), "repeat")?;
    Ok(Value::Str(crate::Text::from(s.repeat(count))))
}

/// `String * Int`, `Int * String`, `List * Int`, `Int * List` and `List + List`.
pub(crate) fn sequence_arith(
    op: &str,
    left: &Value,
    right: &Value,
) -> Option<Result<Value, LangError>> {
    match (op, left, right) {
        ("*", Value::Str(s), n @ Value::Int(_)) | ("*", n @ Value::Int(_), Value::Str(s)) => {
            Some(repeat_str(s, n))
        }
        ("*", Value::List(items), n @ Value::Int(_))
        | ("*", n @ Value::Int(_), Value::List(items)) => Some((|| {
            let count = repeat_count(n, "*")?;
            check_len(items.len().saturating_mul(count), "*")?;
            Ok(Value::List(
                List::from_items(items.items().times(count)).shaped(items.shape()),
            ))
        })()),
        ("+", Value::List(l), Value::List(r)) => Some((|| {
            check_len(l.len().saturating_add(r.len()), "+")?;
            if !l.alike(r) {
                return Err(err(format!(
                    "TypeError: can only concatenate {} (not \"{}\") to {}",
                    crate::pyrt::kind_name(left),
                    crate::pyrt::kind_name(right),
                    crate::pyrt::kind_name(left)
                )));
            }
            let out = l.items().joined(r.items());
            Ok(Value::List(List::from_items(out).shaped(l.shape())))
        })()),
        ("-", Value::Map(l), Value::Map(r)) if l.is_set() && r.is_set() => {
            Some(Ok(crate::pyrt::set_difference(l, r)))
        }
        // Elementwise: `[1, 2] * [3, 4]` is `[3, 8]` (`+` on lists stays concatenation).
        ("-" | "*" | "/" | "%", Value::List(l), Value::List(r)) => Some((|| {
            if l.len() != r.len() {
                return Err(err(format!(
                    "`{op}` on two lists needs equal lengths, found {} and {}",
                    l.len(),
                    r.len()
                )));
            }
            l.iter()
                .zip(r.iter())
                .map(|(a, b)| crate::value::eval_arith(op, a, b))
                .collect::<Result<Vec<_>, _>>()
                .map(Value::list)
        })()),
        _ => None,
    }
}

/// Applies a list method that changes the list in place (`push`/`append`, `pop`, `sort`,
/// `reverse`); returns the method's result (the removed element for `pop`, otherwise Unit).
pub(crate) fn mutate_list(
    slot: &mut Value,
    method: &str,
    args: Vec<Value>,
) -> Result<Value, LangError> {
    if method == HEAP_PUSH || method == HEAP_POP {
        return heap_step(slot, method, args);
    }
    if method == MERGE || method == ASSIGN {
        expect_arity(method, &args, 1)?;
        if let (Value::Map(map), Value::Map(other)) = (&mut *slot, &args[0]) {
            // CPython's `set_merge` of a set into itself, or of an empty one, changes nothing.
            if method == MERGE && (std::sync::Arc::ptr_eq(map, other) || other.is_empty()) {
                return Ok(Value::Unit);
            }
            let other = std::sync::Arc::clone(other);
            let d = crate::value::to_change(map);
            if method == ASSIGN {
                d.take_body(&other);
            } else {
                d.merge_set(&other);
            }
            return Ok(Value::Unit);
        }
        return Err(err(format!(
            "`{method}` needs two sets, found {} and {}",
            type_name(slot),
            type_name(&args[0])
        )));
    }
    if method == CLEAR {
        expect_arity("clear", &args, 0)?;
        match slot {
            Value::Map(map) => crate::value::to_change(map).clear(),
            Value::List(items) if items.is_tuple() => {
                return Err(err(
                    "AttributeError: 'tuple' object has no attribute 'clear'".to_string(),
                ))
            }
            Value::List(items) => items.values_mut().clear(),
            other => {
                return Err(err(format!(
                    "`clear` needs a list, a set or a map, found {}",
                    type_name(other)
                )))
            }
        }
        return Ok(Value::Unit);
    }
    let label = MethodLabel::new(method);
    let what: &str = &label;
    if method == "remove" {
        return remove_from(slot, what, &args);
    }
    // Python's `s.pop()` of a set: the member CPython's walk meets first.
    if let (Value::Map(map), "pop", []) = (&mut *slot, method, &args[..]) {
        if map.is_set() && crate::dict::python_rules_running() {
            return match crate::value::to_change(map).set_pop() {
                Some(key) => Ok(crate::map_keys::value_of(key.as_str())),
                None => Err(err("KeyError: pop from an empty set")),
            };
        }
    }
    // Python's `d.pop(key)` of a map the reader could not tell was one.
    if let (Value::Map(map), "pop", [key]) = (&mut *slot, method, &args[..]) {
        if crate::dict::python_rules_running() {
            let key = crate::map_keys::key_of(key)?;
            return crate::value::to_change(map).remove(&key).ok_or_else(|| {
                err(format!(
                    "Key {} not found in map",
                    crate::map_keys::shown(&key)
                ))
            });
        }
    }
    let items = match slot {
        Value::List(items) => items.items_mut(),
        Value::Secret(_) => {
            return Err(LangError::SecretLeak(format!(
                "Cannot call `{what}` on a secret value"
            )))
        }
        other => {
            let hint = match (method, &*other) {
                ("reverse", Value::Str(_)) => " (use `reversed(text)` for strings)",
                ("sort", Value::Str(_)) => " (use `sorted(text)` for strings)",
                _ => "",
            };
            return Err(err(format!(
                "Method `{what}` needs a List, found {}{hint}",
                type_name(other)
            )));
        }
    };
    match method {
        "push" | "append" => {
            expect_arity(what, &args, 1)?;
            check_len(items.len() + 1, what)?;
            for arg in args {
                items.push(arg);
            }
            Ok(Value::Unit)
        }
        "pop" if args.len() == 1 => {
            // `xs.pop(i)`: removes and returns the element at `i` (`-1` is the last one).
            let Value::Int(i) = &args[0] else {
                return Err(err(format!(
                    "List index must be an integer, found {}",
                    type_name(&args[0])
                )));
            };
            if crate::dict::python_rules_running() && resolve_index(*i, items.len(), "").is_err() {
                return Err(err(python_pop_failed(items.len())));
            }
            let pos = resolve_index(*i, items.len(), "List")?;
            Ok(items.remove(pos))
        }
        "pop" => {
            expect_arity(what, &args, 0)?;
            items.pop().ok_or_else(|| {
                if crate::dict::python_rules_running() {
                    err(python_pop_failed(0))
                } else {
                    err("`.pop()` from an empty list")
                }
            })
        }
        "insert" => {
            // `xs.insert(i, v)`: `v` goes before position `i`. Like a slice bound, `i` counts
            // from the end when negative and is clamped to the list, so it cannot fail.
            expect_arity(what, &args, 2)?;
            let Value::Int(i) = &args[0] else {
                return Err(err(format!(
                    "`.insert()` position must be an integer, found {}",
                    type_name(&args[0])
                )));
            };
            check_len(items.len() + 1, what)?;
            let len = items.len() as i64;
            let pos = if *i < 0 { len.saturating_add(*i) } else { *i }.clamp(0, len) as usize;
            let mut args = args;
            items.insert(pos, args.swap_remove(1));
            Ok(Value::Unit)
        }
        "sort" => {
            expect_arity(what, &args, 0)?;
            match items {
                Items::Any(items) => {
                    if items.iter().any(Value::contains_secret) {
                        return Err(LangError::SecretLeak(
                            "Cannot sort a list that contains secret values".into(),
                        ));
                    }
                    // Asked before anything is moved: a list that cannot be ordered stays
                    // as it is (a `try` around the call used to find it empty afterwards).
                    check_orderable(items, "sort")?;
                    items.sort_by(total_order);
                }
                // The same order, on the numbers themselves.
                Items::Int(items) => items.sort(),
                Items::Bool(items) => items.sort(),
                Items::Float(items) => {
                    if items.iter().any(|f| f.is_nan()) {
                        check_orderable(&[Value::Float(f64::NAN)], "sort")?;
                    }
                    items.sort_by(|a, b| a.partial_cmp(b).unwrap_or(Ordering::Equal));
                }
            }
            Ok(Value::Unit)
        }
        "reverse" => {
            expect_arity(what, &args, 0)?;
            items.reverse();
            Ok(Value::Unit)
        }
        _ => Err(err(format!("List has no method `{what}`"))),
    }
}

/// `xs.remove(v)` takes the first element equal to `v` out of a list; `m.remove(k)` takes the
/// key `k` out of a map. A value or key that is not there is a value error.
fn remove_from(slot: &mut Value, what: &str, args: &[Value]) -> Result<Value, LangError> {
    if matches!(slot, Value::Secret(_)) || args.iter().any(Value::contains_secret) {
        return Err(LangError::SecretLeak(format!(
            "Cannot call `{what}` with or on a secret value"
        )));
    }
    match slot {
        Value::Map(map) => {
            expect_arity(what, args, 1)?;
            if let Value::Int(n) = args[0] {
                if crate::value::to_change(map).remove_int(n).is_some() {
                    return Ok(Value::Unit);
                }
            }
            let key = crate::map_keys::key_of(&args[0])?;
            crate::value::to_change(map)
                .remove(&key)
                .map(|_| Value::Unit)
                .ok_or_else(|| {
                    err(format!(
                        "Key {} not found in map",
                        crate::map_keys::shown(&key)
                    ))
                })
        }
        Value::List(items) => {
            expect_arity(what, args, 1)?;
            if items.iter().any(|item| item.contains_secret()) {
                return Err(LangError::SecretLeak(
                    "Cannot search a list that contains secret values".into(),
                ));
            }
            let pos = searched(loose_matches(items, &args[0]).next())?
                .ok_or_else(|| err("`.remove()`: value not found in list"))?;
            items.items_mut().remove(pos);
            Ok(Value::Unit)
        }
        other => Err(err(format!(
            "Method `{what}` needs a List or Map, found {}",
            type_name(other)
        ))),
    }
}

fn gcd_u64(mut a: u64, mut b: u64) -> u64 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}
