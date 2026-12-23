//! Python's `bytes` and `bytearray` (docs/DESIGN_V90.md): a list of whole numbers from 0 to
//! 255 whose shape says what it is. Indexing, `len`, a loop, `in` with a number and slices are
//! the list's own; this module has what a list does not do: the texts of the methods, how one
//! is shown, and the way from a text to bytes and back.

use crate::bigint::Big;
use crate::error::LangError;
use crate::list::{Items, List, Shape};
use crate::value::Value;

fn err(msg: impl Into<String>) -> LangError {
    LangError::RuntimeError(msg.into())
}

/// `data` as Python's `bytes`.
pub(crate) fn value(data: &[u8]) -> Value {
    shaped(data, Shape::Bytes)
}

fn shaped(data: &[u8], shape: Shape) -> Value {
    let items = Items::Int(data.iter().map(|b| i64::from(*b)).collect());
    Value::List(List::from_items(items).shaped(shape))
}

/// The bytes a value of this kind holds; `None` for every other kind.
pub(crate) fn of(v: &Value) -> Option<Vec<u8>> {
    match v {
        Value::List(l) if l.shape().is_bytes() => Some(raw(l)),
        _ => None,
    }
}

fn raw(l: &List) -> Vec<u8> {
    // An item outside 0..=255 cannot be put in by the constructors.
    l.iter()
        .map(|v| match v {
            Value::Int(n) => n as u8,
            _ => 0,
        })
        .collect()
}

/// A text for what reads one: the text itself, or bytes that hold UTF-8.
pub(crate) fn as_text(v: &Value) -> Option<Result<String, LangError>> {
    of(v).map(|data| decode(&data, "utf-8", "strict"))
}

/// `b'ab\xff'`, `bytearray(b'ab')`.
pub(crate) fn show(l: &List, out: &mut String) {
    use std::fmt::Write;
    let array = l.shape() == Shape::ByteArray;
    if array {
        out.push_str("bytearray(");
    }
    let data = raw(l);
    let quote = if data.contains(&b'\'') && !data.contains(&b'"') {
        '"'
    } else {
        '\''
    };
    out.push('b');
    out.push(quote);
    for b in data {
        match b {
            b'\\' => out.push_str("\\\\"),
            b'\n' => out.push_str("\\n"),
            b'\t' => out.push_str("\\t"),
            b'\r' => out.push_str("\\r"),
            b if b == quote as u8 => {
                out.push('\\');
                out.push(quote);
            }
            0x20..=0x7e => out.push(b as char),
            b => {
                let _ = write!(out, "\\x{b:02x}");
            }
        }
    }
    out.push(quote);
    if array {
        out.push(')');
    }
}

enum Codec {
    Utf8,
    Ascii,
    Latin1,
}

fn codec(name: &str) -> Result<Codec, LangError> {
    match name.to_ascii_lowercase().replace(['_', ' '], "-").as_str() {
        "utf-8" | "utf8" | "u8" => Ok(Codec::Utf8),
        "ascii" | "us-ascii" | "646" => Ok(Codec::Ascii),
        "latin-1" | "latin1" | "iso-8859-1" | "iso8859-1" | "l1" => Ok(Codec::Latin1),
        _ => Err(err(format!(
            "LookupError: the encoding `{name}` is not in Ahsare; it has utf-8, ascii and latin-1"
        ))),
    }
}

fn unknown_handler(name: &str) -> LangError {
    err(format!(
        "LookupError: unknown error handler name '{name}'; `strict`, `ignore`, `replace` and `backslashreplace` are there"
    ))
}

pub(crate) fn encode(s: &str, encoding: &str, errors: &str) -> Result<Vec<u8>, LangError> {
    let (limit, name) = match codec(encoding)? {
        Codec::Utf8 => return Ok(s.as_bytes().to_vec()),
        Codec::Ascii => (128, "ascii"),
        Codec::Latin1 => (256, "latin-1"),
    };
    let mut out = Vec::with_capacity(s.len());
    for (i, c) in s.chars().enumerate() {
        let n = c as u32;
        if n < limit {
            out.push(n as u8);
            continue;
        }
        let escaped = match n {
            0..=0xff => format!("\\x{n:02x}"),
            0x100..=0xffff => format!("\\u{n:04x}"),
            _ => format!("\\U{n:08x}"),
        };
        match errors {
            "strict" => {
                return Err(err(format!(
                    "UnicodeEncodeError: '{name}' codec can't encode character '{escaped}' in position {i}: ordinal not in range({limit})"
                )))
            }
            "ignore" => {}
            "replace" => out.push(b'?'),
            "backslashreplace" => out.extend(escaped.bytes()),
            other => return Err(unknown_handler(other)),
        }
    }
    Ok(out)
}

pub(crate) fn decode(data: &[u8], encoding: &str, errors: &str) -> Result<String, LangError> {
    if !matches!(errors, "strict" | "ignore" | "replace" | "backslashreplace") {
        return Err(unknown_handler(errors));
    }
    let mut out = String::with_capacity(data.len());
    let bad = |out: &mut String, part: &[u8], fault: String| -> Result<(), LangError> {
        match errors {
            "strict" => return Err(err(fault)),
            "replace" => out.push('\u{fffd}'),
            "backslashreplace" => part
                .iter()
                .for_each(|b| out.push_str(&format!("\\x{b:02x}"))),
            _ => {}
        }
        Ok(())
    };
    match codec(encoding)? {
        Codec::Latin1 => out.extend(data.iter().map(|b| *b as char)),
        Codec::Ascii => {
            for (i, b) in data.iter().enumerate() {
                if b.is_ascii() {
                    out.push(*b as char);
                } else {
                    let fault = format!(
                        "UnicodeDecodeError: 'ascii' codec can't decode byte 0x{b:02x} in position {i}: ordinal not in range(128)"
                    );
                    bad(&mut out, &[*b], fault)?;
                }
            }
        }
        Codec::Utf8 => {
            let mut at = 0;
            for chunk in data.utf8_chunks() {
                out.push_str(chunk.valid());
                at += chunk.valid().len();
                let part = chunk.invalid();
                let Some(&first) = part.first() else { continue };
                let why = if at + part.len() == data.len() && !matches!(first, 0x80..=0xc1 | 0xf5..)
                {
                    "unexpected end of data"
                } else if matches!(first, 0x80..=0xc1 | 0xf5..) {
                    "invalid start byte"
                } else {
                    "invalid continuation byte"
                };
                let place = if part.len() == 1 {
                    format!("byte 0x{first:02x} in position {at}")
                } else {
                    format!("bytes in position {at}-{}", at + part.len() - 1)
                };
                let fault =
                    format!("UnicodeDecodeError: 'utf-8' codec can't decode {place}: {why}");
                bad(&mut out, part, fault)?;
                at += part.len();
            }
        }
    }
    Ok(out)
}

fn need(v: &Value) -> Result<Vec<u8>, LangError> {
    of(v).ok_or_else(|| {
        err(format!(
            "TypeError: a bytes-like object is required, not '{}'",
            crate::pyrt::kind_name(v)
        ))
    })
}

fn find(data: &[u8], part: &[u8]) -> Option<usize> {
    if part.is_empty() {
        return Some(0);
    }
    data.windows(part.len()).position(|w| w == part)
}

fn rfind(data: &[u8], part: &[u8]) -> Option<usize> {
    if part.is_empty() {
        return Some(data.len());
    }
    data.windows(part.len()).rposition(|w| w == part)
}

/// Python's whitespace of bytes.
fn blank(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c)
}

fn stripped<'a>(mut data: &'a [u8], set: Option<&[u8]>, left: bool, right: bool) -> &'a [u8] {
    let gone = |b: u8| set.map_or_else(|| blank(b), |s| s.contains(&b));
    while let (true, Some((first, rest))) = (left, data.split_first()) {
        if !gone(*first) {
            break;
        }
        data = rest;
    }
    while let (true, Some((last, rest))) = (right, data.split_last()) {
        if !gone(*last) {
            break;
        }
        data = rest;
    }
    data
}

/// The parts between `sep`, at most `most` cuts, from the left.
fn split(data: &[u8], sep: &[u8], most: usize) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    let mut rest = data;
    while out.len() < most {
        let Some(at) = find(rest, sep) else { break };
        out.push(rest[..at].to_vec());
        rest = &rest[at + sep.len()..];
    }
    out.push(rest.to_vec());
    out
}

fn rsplit(data: &[u8], sep: &[u8], most: usize) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    let mut rest = data;
    while out.len() < most {
        let Some(at) = rfind(rest, sep) else { break };
        out.push(rest[at + sep.len()..].to_vec());
        rest = &rest[..at];
    }
    out.push(rest.to_vec());
    out.reverse();
    out
}

/// `split()`: the parts between runs of whitespace.
fn words(data: &[u8], most: usize) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    let mut rest = stripped(data, None, true, false);
    while !rest.is_empty() {
        let end = rest.iter().position(|b| blank(*b)).unwrap_or(rest.len());
        if out.len() == most || end == rest.len() {
            break;
        }
        out.push(rest[..end].to_vec());
        rest = stripped(&rest[end..], None, true, false);
    }
    if !rest.is_empty() {
        out.push(rest.to_vec());
    }
    out
}

/// The lines, each with its end when `keep`.
fn lines(data: &[u8], keep: bool) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    let mut from = 0;
    let mut i = 0;
    while i < data.len() {
        let end = match data[i] {
            b'\r' if data.get(i + 1) == Some(&b'\n') => 2,
            b'\n' | b'\r' => 1,
            _ => {
                i += 1;
                continue;
            }
        };
        out.push(data[from..if keep { i + end } else { i }].to_vec());
        i += end;
        from = i;
    }
    if from < data.len() {
        out.push(data[from..].to_vec());
    }
    out
}

fn replaced(data: &[u8], old: &[u8], new: &[u8], most: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len());
    if old.is_empty() {
        for (i, b) in data.iter().enumerate() {
            if i < most {
                out.extend_from_slice(new);
            }
            out.push(*b);
        }
        if data.len() < most {
            out.extend_from_slice(new);
        }
        return out;
    }
    for (i, part) in split(data, old, most).iter().enumerate() {
        if i > 0 {
            out.extend_from_slice(new);
        }
        out.extend_from_slice(part);
    }
    out
}

fn joined(sep: &[u8], parts: &List, shape: Shape) -> Result<Value, LangError> {
    let mut out = Vec::new();
    for (i, part) in parts.iter().enumerate() {
        let part = of(&part).ok_or_else(|| {
            err(format!(
                "TypeError: sequence item {i}: expected a bytes-like object, {} found",
                crate::pyrt::kind_name(&part)
            ))
        })?;
        if i > 0 {
            out.extend_from_slice(sep);
        }
        out.extend(part);
    }
    Ok(shaped(&out, shape))
}

/// A number of cuts: `None` and below zero mean all.
fn cuts(v: Option<&Value>) -> usize {
    match v {
        Some(Value::Int(n)) => usize::try_from(*n).unwrap_or(usize::MAX),
        _ => usize::MAX,
    }
}

/// A method of bytes, or of a list that has to do with bytes; `None` where the list's own
/// method answers.
pub(crate) fn method(l: &List, name: &str, args: &[Value]) -> Option<Result<Value, LangError>> {
    let shape = l.shape();
    if !shape.is_bytes() {
        // `sep.join(parts)` may stand turned round: `parts.join(sep)`.
        return match (name, args) {
            ("join", [Value::List(sep)]) if sep.shape().is_bytes() => {
                Some(joined(&raw(sep), l, sep.shape()))
            }
            _ => None,
        };
    }
    if matches!(
        (name, args),
        ("contains" | "count" | "index" | "find", [Value::Int(_)]) | ("slice", _)
    ) {
        return None;
    }
    let known = matches!(
        name,
        "contains"
            | "count"
            | "index"
            | "find"
            | "rfind"
            | "join"
            | "lower"
            | "upper"
            | "to_lower"
            | "to_upper"
            | "trim"
            | "strip"
            | "lstrip"
            | "rstrip"
            | "split"
            | "rsplit"
            | "partition"
            | "rpartition"
            | "removeprefix"
            | "removesuffix"
            | "replace"
            | "splitlines"
            | "starts_with"
            | "startswith"
            | "ends_with"
            | "endswith"
            | "isdigit"
    );
    known.then(|| text_method(&raw(l), shape, name, args))
}

fn text_method(data: &[u8], shape: Shape, name: &str, args: &[Value]) -> Result<Value, LangError> {
    let one = |d: &[u8]| shaped(d, shape);
    let many = |parts: Vec<Vec<u8>>| Value::list(parts.iter().map(|p| one(p)).collect());
    let place = |at: Option<usize>| Value::Int(at.map_or(-1, |n| n as i64));
    let missing = || {
        err(format!(
            "TypeError: `{name}` of bytes needs another argument"
        ))
    };
    let arg = |i: usize| args.get(i).ok_or_else(missing).and_then(need);
    // `None` stands for an argument that was not written.
    let given = |i: usize| match args.get(i) {
        None | Some(Value::Unit) => Ok(None),
        Some(v) => need(v).map(Some),
    };
    let sep = |i: usize| {
        let s = arg(i)?;
        if s.is_empty() {
            return Err(err("ValueError: empty separator"));
        }
        Ok(s)
    };
    Ok(match name {
        "contains" => Value::Bool(find(data, &arg(0)?).is_some()),
        "count" => {
            let part = arg(0)?;
            Value::Int(if part.is_empty() {
                data.len() as i64 + 1
            } else {
                split(data, &part, usize::MAX).len() as i64 - 1
            })
        }
        "find" => place(find(data, &arg(0)?)),
        "rfind" => place(rfind(data, &arg(0)?)),
        "index" => match find(data, &arg(0)?) {
            Some(at) => Value::Int(at as i64),
            None => return Err(err("ValueError: subsection not found")),
        },
        "join" => match args {
            [Value::List(parts)] => joined(data, parts, shape)?,
            _ => return Err(missing()),
        },
        "lower" | "to_lower" => one(&data.to_ascii_lowercase()),
        "upper" | "to_upper" => one(&data.to_ascii_uppercase()),
        "trim" | "strip" | "lstrip" | "rstrip" => {
            let set = given(0)?;
            one(stripped(
                data,
                set.as_deref(),
                name != "rstrip",
                name != "lstrip",
            ))
        }
        "split" => match given(0)? {
            None => many(words(data, cuts(args.get(1)))),
            Some(_) => many(split(data, &sep(0)?, cuts(args.get(1)))),
        },
        "rsplit" => match given(0)? {
            None if cuts(args.get(1)) == usize::MAX => many(words(data, usize::MAX)),
            None => return Err(err("`rsplit(None, n)` of bytes is not in Ahsare")),
            Some(_) => many(rsplit(data, &sep(0)?, cuts(args.get(1)))),
        },
        "partition" | "rpartition" => {
            let sep = sep(0)?;
            let first = name == "partition";
            let at = if first {
                find(data, &sep)
            } else {
                rfind(data, &sep)
            };
            let parts = match at {
                Some(at) => [one(&data[..at]), one(&sep), one(&data[at + sep.len()..])],
                None if first => [one(data), one(b""), one(b"")],
                None => [one(b""), one(b""), one(data)],
            };
            Value::List(List::new(parts.to_vec()).into_tuple(true))
        }
        "removeprefix" => one(data.strip_prefix(&arg(0)?[..]).unwrap_or(data)),
        "removesuffix" => one(data.strip_suffix(&arg(0)?[..]).unwrap_or(data)),
        "replace" => one(&replaced(data, &arg(0)?, &arg(1)?, cuts(args.get(2)))),
        "splitlines" => many(lines(data, matches!(args.first(), Some(Value::Bool(true))))),
        "isdigit" => Value::Bool(!data.is_empty() && data.iter().all(u8::is_ascii_digit)),
        _ => {
            let fits = |v: &Value| -> Result<bool, LangError> {
                let part = need(v)?;
                Ok(if name.starts_with('s') {
                    data.starts_with(&part)
                } else {
                    data.ends_with(&part)
                })
            };
            Value::Bool(match args.first() {
                Some(Value::List(l)) if l.is_tuple() => {
                    let mut any = false;
                    for v in l.iter() {
                        any |= fits(&v)?;
                    }
                    any
                }
                Some(v) => fits(v)?,
                None => return Err(missing()),
            })
        }
    })
}

/// A whole number from 0 to 255.
fn byte(v: &Value) -> Result<u8, LangError> {
    match v {
        Value::Int(n) => {
            u8::try_from(*n).map_err(|_| err("ValueError: bytes must be in range(0, 256)"))
        }
        Value::Bool(b) => Ok(u8::from(*b)),
        other => Err(err(format!(
            "TypeError: '{}' object cannot be interpreted as an integer",
            crate::pyrt::kind_name(other)
        ))),
    }
}

/// `bytes(x)` and `bytearray(x)`: of a number that many zeros, of a text its encoding.
fn made(args: &[Value], shape: Shape) -> Result<Value, LangError> {
    let encoding = match args.get(1) {
        Some(Value::Str(s)) => Some(s.as_str()),
        _ => None,
    };
    Ok(match args.first() {
        None => shaped(b"", shape),
        Some(Value::Str(s)) => match encoding {
            Some(name) => shaped(&encode(s, name, "strict")?, shape),
            None => return Err(err("TypeError: string argument without an encoding")),
        },
        Some(Value::Int(n)) => {
            let n = usize::try_from(*n).map_err(|_| err("ValueError: negative count"))?;
            if n > crate::stdlib::MAX_BUILT_LEN {
                return Err(err("MemoryError: too many bytes"));
            }
            shaped(&vec![0; n], shape)
        }
        Some(v) => {
            if let Some(data) = of(v) {
                return Ok(shaped(&data, shape));
            }
            let items = crate::stdlib::iteration_items(v.clone())?;
            let data = items.iter().map(byte).collect::<Result<Vec<u8>, _>>()?;
            shaped(&data, shape)
        }
    })
}

fn word<'a>(v: Option<&'a Value>, or: &'a str) -> &'a str {
    match v {
        Some(Value::Str(s)) => s,
        _ => or,
    }
}

fn yes(v: Option<&Value>) -> bool {
    matches!(v, Some(Value::Bool(true)))
}

/// `int.from_bytes(b, "big", signed)`.
fn to_int(data: &[u8], order: &str, signed: bool) -> Result<Big, LangError> {
    let mut data = data.to_vec();
    match order {
        "big" => {}
        "little" => data.reverse(),
        _ => {
            return Err(err(
                "ValueError: byteorder must be either 'little' or 'big'",
            ))
        }
    }
    let mut n = Big::from_i64(0);
    for part in data.chunks(4) {
        let digit = part.iter().fold(0, |d, b| d << 8 | i64::from(*b));
        n = n.shl(8 * part.len() as u64).add(&Big::from_i64(digit));
    }
    if signed && data.first().is_some_and(|b| *b >= 0x80) {
        n = n.sub(&Big::from_i64(1).shl(8 * data.len() as u64));
    }
    Ok(n)
}

/// `n.to_bytes(length, "big", signed)`.
fn of_int(n: &Big, length: i64, order: &str, signed: bool) -> Result<Vec<u8>, LangError> {
    let length = usize::try_from(length)
        .map_err(|_| err("ValueError: length argument must be non-negative"))?;
    if length > crate::stdlib::MAX_BUILT_LEN {
        return Err(err("MemoryError: too many bytes"));
    }
    if n.is_negative() && !signed {
        return Err(err("OverflowError: can't convert negative int to unsigned"));
    }
    let bits = 8 * length as u64;
    // Of a negative number `!n` has the bits beside the sign.
    let used = if n.is_negative() {
        n.invert().bit_length()
    } else {
        n.bit_length()
    };
    if used > bits || signed && !n.is_zero() && used == bits {
        return Err(err("OverflowError: int too big to convert"));
    }
    let whole = if n.is_negative() {
        n.add(&Big::from_i64(1).shl(bits))
    } else {
        n.clone()
    };
    let mut out = vec![0; length];
    if !whole.is_zero() {
        let digits = whole.power_of_two_digits(4);
        for (slot, two) in out.iter_mut().rev().zip(digits.as_bytes().rchunks(2)) {
            *slot = two.iter().fold(0, |v, d| {
                v << 4 | (*d as char).to_digit(16).unwrap_or(0) as u8
            });
        }
    }
    match order {
        "big" => {}
        "little" => out.reverse(),
        _ => {
            return Err(err(
                "ValueError: byteorder must be either 'little' or 'big'",
            ))
        }
    }
    Ok(out)
}

/// The operations the reading of a Python program puts in for bytes (`b_...`).
pub(crate) fn library(op: &str, args: &[Value]) -> Result<Value, LangError> {
    let first = args.first();
    let whole = |v: Option<&Value>| match v {
        Some(Value::Int(n)) => Ok(*n),
        Some(Value::Bool(b)) => Ok(i64::from(*b)),
        _ => Err(err("TypeError: a whole number is needed")),
    };
    Ok(match op {
        // `b"..."`: each character of the literal is one byte.
        "b_lit" => match first {
            Some(Value::Str(s)) => value(
                &encode(s, "latin-1", "strict")
                    .map_err(|_| err("bytes can only contain ASCII literal characters"))?,
            ),
            _ => return Err(err("a bytes literal needs a text")),
        },
        "b_encode" => match first {
            Some(Value::Str(s)) => value(&encode(
                s,
                word(args.get(1), "utf-8"),
                word(args.get(2), "strict"),
            )?),
            other => {
                return Err(err(format!(
                    "AttributeError: '{}' object has no attribute 'encode'",
                    crate::pyrt::kind_name(other.unwrap_or(&Value::Unit))
                )))
            }
        },
        "b_decode" => {
            let v = first.unwrap_or(&Value::Unit);
            let data = of(v).ok_or_else(|| {
                err(format!(
                    "AttributeError: '{}' object has no attribute 'decode'",
                    crate::pyrt::kind_name(v)
                ))
            })?;
            let text = decode(
                &data,
                word(args.get(1), "utf-8"),
                word(args.get(2), "strict"),
            )?;
            Value::Str(crate::Text::from(text.as_str()))
        }
        // What `hashlib` takes: a text is refused where it is given.
        "b_data" => match first {
            Some(Value::Str(_)) => {
                return Err(err("TypeError: Strings must be encoded before hashing"))
            }
            _ => first.cloned().unwrap_or(Value::Unit),
        },
        "b_bytes" => made(args, Shape::Bytes)?,
        "b_array" => made(args, Shape::ByteArray)?,
        "b_hex" => {
            let data = need(first.unwrap_or(&Value::Unit))?;
            let text: String = data.iter().map(|b| format!("{b:02x}")).collect();
            Value::Str(crate::Text::from(text.as_str()))
        }
        "b_fromhex" => {
            let digits: Vec<u8> = word(first, "")
                .bytes()
                .filter(|b| !b.is_ascii_whitespace())
                .collect();
            let pairs = digits.chunks(2).map(|two| {
                std::str::from_utf8(two)
                    .ok()
                    .filter(|t| t.len() == 2 && t.bytes().all(|b| b.is_ascii_hexdigit()))
                    .and_then(|t| u8::from_str_radix(t, 16).ok())
            });
            match pairs.collect::<Option<Vec<u8>>>() {
                Some(data) => value(&data),
                None => {
                    return Err(err(
                        "ValueError: non-hexadecimal number found in fromhex() arg",
                    ))
                }
            }
        }
        "b_to_int" => to_int(
            &need(first.unwrap_or(&Value::Unit))?,
            word(args.get(1), "big"),
            yes(args.get(2)),
        )?
        .into_value(),
        "b_of_int" => value(&of_int(
            &match first {
                Some(Value::Big(b)) => (**b).clone(),
                n => Big::from_i64(whole(n)?),
            },
            match args.get(1) {
                None | Some(Value::Unit) => 1,
                n => whole(n)?,
            },
            word(args.get(2), "big"),
            yes(args.get(3)),
        )?),
        // The lines of a file opened with "rb": a list of its own shape, so that an
        // empty one still gives `b''`.
        "b_lines" => {
            let data = need(first.unwrap_or(&Value::Unit))?;
            let mut out = Vec::new();
            for line in data.split_inclusive(|b| *b == b'\n') {
                out.push(value(line));
            }
            Value::List(List::from_items(Items::Any(out)).shaped(Shape::Lines))
        }
        "b_file" => Value::Bool(matches!(first, Some(Value::List(l)) if l.shape() == Shape::Lines)),
        "b_cat" => match first {
            Some(Value::List(l)) => joined(b"", l, Shape::Bytes)?,
            _ => return Err(err("a list of bytes is needed")),
        },
        // `x.rstrip(b"\n")` and the like, once `x` is known to be no text.
        "b_method" => match args {
            [Value::Str(name), Value::List(l), Value::List(rest)] => {
                match method(l, name, &rest.to_vec()) {
                    Some(done) => done?,
                    None => {
                        return Err(err(format!(
                            "AttributeError: '{}' object has no attribute '{name}'",
                            crate::pyrt::kind_name(&args[1])
                        )))
                    }
                }
            }
            _ => return Err(err("a method of bytes needs bytes")),
        },
        _ => return Err(err(format!("unknown operation `{op}`"))),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_go_to_bytes_and_back() {
        let big = Big::from_i64(1).shl(100);
        let all = [
            (Big::from_i64(258), 2, false),
            (Big::from_i64(-2), 3, true),
            (Big::from_i64(0), 0, false),
            (Big::from_i64(i64::MIN), 8, true),
            (big.clone(), 13, false),
            (big.neg(), 16, true),
        ];
        for (n, length, signed) in &all {
            for order in ["big", "little"] {
                let data = of_int(n, *length, order, *signed).expect("it fits");
                let back = to_int(&data, order, *signed).expect("it reads");
                assert_eq!(back.to_string(), n.to_string(), "{order}");
            }
        }
        for (n, length, signed) in [
            (256, 1, false),
            (128, 1, true),
            (-129, 1, true),
            (-1, 1, false),
        ] {
            assert!(
                of_int(&Big::from_i64(n), length, "big", signed).is_err(),
                "{n}"
            );
        }
    }

    #[test]
    fn a_wrong_byte_is_named_as_python_names_it() {
        let told = |d: &[u8]| decode(d, "utf-8", "strict").unwrap_err().to_string();
        assert!(told(b"a\xff").contains("can't decode byte 0xff in position 1: invalid start byte"));
        assert!(
            told(b"\xc3").contains("can't decode byte 0xc3 in position 0: unexpected end of data")
        );
        assert!(told(b"\xc3a").contains("invalid continuation byte"));
    }
}
