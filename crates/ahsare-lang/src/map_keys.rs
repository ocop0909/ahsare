//! Map keys that are not texts (docs/DESIGN_V30.md).
//!
//! A map keeps its keys as texts. A key that is a whole number, a `Float`, `()` or a list of
//! keys (a tuple, in Python's words) is kept as a text that begins with the character 0,
//! which no ordinary key does, and is turned back into its value wherever a key becomes a
//! value again: a `for` loop over the map, `keys`, `items`, printing. Whole numbers are
//! written so that their texts sort as the numbers do, so a map with number keys is walked in
//! the order of the numbers.

use crate::value::{List, Value};
use crate::LangError;
use std::borrow::Cow;

pub(crate) const MARK: char = '\u{0}';
const END: char = '\u{1}';
const ESC: char = '\u{2}';

/// The text a value is kept under as a map key.
pub(crate) fn key_of(v: &Value) -> Result<Cow<'_, str>, LangError> {
    match v {
        Value::Str(s) if !s.starts_with(MARK) => Ok(Cow::Borrowed(s.as_str())),
        Value::Secret(_) => Err(LangError::SecretLeak(
            "Cannot use secret value as map key".into(),
        )),
        Value::Int(n) => Ok(Cow::Owned(IntKey::new(*n).as_str().to_string())),
        other => {
            let room = match other {
                Value::List(items) => 2 + 19 * items.len(),
                _ => 20,
            };
            let mut out = String::with_capacity(room);
            encode(other, &mut out, 0)?;
            Ok(Cow::Owned(out))
        }
    }
}

/// Runs `f` on the key [`key_of`] gives a tuple of the whole numbers `ns`, written into a
/// buffer kept for the purpose, so asking a map for such a key makes no tuple and no text.
pub(crate) fn with_int_tuple_key<R>(ns: impl Iterator<Item = i64>, f: impl FnOnce(&str) -> R) -> R {
    thread_local! {
        static KEY: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
    }
    KEY.with(|key| match key.try_borrow_mut() {
        Ok(mut out) => {
            out.clear();
            out.push(MARK);
            out.push('l');
            for n in ns {
                int(n, &mut out);
                out.push(END);
            }
            f(&out)
        }
        Err(_) => {
            let mut out = String::from("\u{0}l");
            for n in ns {
                int(n, &mut out);
                out.push(END);
            }
            f(&out)
        }
    })
}

/// [`key_of`] as a map keeps it: a text key as it is (nothing copied when it is long), a
/// whole number written where it is, with no text made on the way.
pub(crate) fn key_text(v: &Value) -> Result<crate::Text, LangError> {
    match v {
        Value::Str(s) if !s.starts_with(MARK) => Ok(s.clone()),
        Value::Int(n) => Ok(crate::Text::from(IntKey::new(*n).as_str())),
        other => key_of(other).map(|k| crate::Text::from(&*k)),
    }
}

/// The key a whole number is kept under, written on the stack: a map is searched with it
/// without making a text.
pub(crate) struct IntKey([u8; 18]);

impl IntKey {
    pub(crate) fn new(n: i64) -> IntKey {
        let bits = (n as u64) ^ (1 << 63);
        let mut key = [0u8; 18];
        key[..2].copy_from_slice(&[MARK as u8, b'i']);
        for (i, byte) in bits.to_be_bytes().iter().enumerate() {
            key[2 + 2 * i..4 + 2 * i].copy_from_slice(&HEX_PAIRS[*byte as usize]);
        }
        IntKey(key)
    }

    pub(crate) fn as_str(&self) -> &str {
        // SAFETY: every byte is ASCII (the mark, a letter and hex digits), so it is UTF-8.
        unsafe { std::str::from_utf8_unchecked(&self.0) }
    }
}

/// The whole number the sixteen hex digits `body` of an `i` key stand for.
fn hex_int(body: &str) -> Option<i64> {
    let b = body.as_bytes();
    if b.len() != 16 {
        return None;
    }
    let all = u128::from_be_bytes(b.try_into().ok()?);
    let (hi, lo) = (hex8((all >> 64) as u64)?, hex8(all as u64)?);
    Some((((hi << 32) | lo) ^ (1 << 63)) as i64)
}

/// The number eight lower-case hex digits stand for, the first in the highest byte of `x`,
/// worked out on all eight at once; `None` if any byte is not such a digit.
#[inline(always)]
fn hex8(x: u64) -> Option<u64> {
    const ONES: u64 = 0x0101_0101_0101_0101;
    const HIGH: u64 = ONES << 7;
    if x & HIGH != 0 {
        return None;
    }
    // Every byte is below 0x80, so adding below 0x80 to each never carries into the next;
    // the high bit of a sum says whether its byte reached the bound.
    let at_least = |b: u64| x + (0x80 - b) * ONES;
    let digit = at_least(b'0' as u64) & !at_least(b'9' as u64 + 1);
    let letter = at_least(b'a' as u64) & !at_least(b'f' as u64 + 1);
    if (digit | letter) & HIGH != HIGH {
        return None;
    }
    // '0'..'9' keep their low four bits; 'a'..'f' (bit 6 set) add nine to theirs.
    let mut d = (x & (ONES * 0x0f)) + ((x >> 6) & ONES) * 9;
    d = (d | (d >> 4)) & 0x00ff_00ff_00ff_00ff;
    d = (d | (d >> 8)) & 0x0000_ffff_0000_ffff;
    Some((d | (d >> 16)) & 0xffff_ffff)
}

/// The whole number of a key written by [`IntKey`]; `None` for any other key.
#[inline]
pub(crate) fn int_key(k: &str) -> Option<i64> {
    let b = k.as_bytes();
    if b.len() == 18 && b[0] == MARK as u8 && b[1] == b'i' {
        return hex_int(&k[2..]);
    }
    // `True`, `False` or a `Float` such as `2.0`, kept as the number with a letter after it.
    if b.len() == 19 && b[0] == MARK as u8 && b[1] == b'i' && matches!(b[18], b't' | b'g' | b'm') {
        return hex_int(&k[2..18]);
    }
    None
}

/// The two hex digits of every byte.
const HEX_PAIRS: [[u8; 2]; 256] = {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut t = [[0u8; 2]; 256];
    let mut i = 0;
    while i < 256 {
        t[i] = [HEX[i >> 4], HEX[i & 15]];
        i += 1;
    }
    t
};

fn encode(v: &Value, out: &mut String, depth: usize) -> Result<(), LangError> {
    match v {
        Value::Str(s) if !s.starts_with(MARK) => out.push_str(s),
        Value::Str(s) => {
            out.push(MARK);
            out.push('s');
            out.push_str(s);
        }
        Value::Int(n) => int(*n, out),
        // Python keeps the key as it was first written: `True` and `2.0` print as such, and
        // are the same key as 1 and 2 (docs/DESIGN_V144.md).
        // Inside a tuple too: `(True, 1)` and `(1, 1)` are one key all the same, as
        // [`canonical`] shows (docs/DESIGN_V145.md).
        Value::Bool(b) if crate::dict::python_rules_running() => {
            int(i64::from(*b), out);
            out.push('t');
        }
        Value::Float(f)
            if f.fract() == 0.0 && f.abs() < 9.0e18 && crate::dict::python_rules_running() =>
        {
            int(*f as i64, out);
            // `-0.0` keeps its sign, as Python keeps the key it was first written as.
            out.push(if *f == 0.0 && f.is_sign_negative() {
                'm'
            } else {
                'g'
            });
        }
        Value::Bool(b) => int(i64::from(*b), out),
        Value::Float(f) if f.fract() == 0.0 && f.abs() < 9.0e18 => int(*f as i64, out),
        // A whole number past 64 bits, and a Float equal to one: its digits.
        Value::Big(b) => big(b, out),
        Value::Float(f)
            if f.is_finite() && f.fract() == 0.0 && crate::dict::python_rules_running() =>
        {
            match crate::bigint::Big::from_f64(*f) {
                Some(b) if b.to_i64().is_none() => big(&b, out),
                _ => int(*f as i64, out),
            }
        }
        Value::Float(f) => {
            let bits = f.to_bits();
            // Negative numbers flip every bit, positive ones the sign: the texts sort as the
            // numbers do.
            let ordered = if bits >> 63 == 1 {
                !bits
            } else {
                bits | 1 << 63
            };
            out.push(MARK);
            out.push('f');
            out.push_str(&format!("{ordered:016x}"));
        }
        Value::Unit => {
            out.push(MARK);
            out.push('n');
        }
        Value::List(items) if items.shape().is_bytes() => {
            out.push(MARK);
            out.push('y');
            for v in items.iter() {
                if let Value::Int(n) = v {
                    let c = char::from(n as u8);
                    if c == MARK || c == END || c == ESC {
                        out.push(ESC);
                    }
                    out.push(c);
                }
            }
        }
        Value::List(items) => {
            out.reserve(2 + 19 * items.len());
            out.push(MARK);
            out.push('l');
            // Whole numbers, as `(x, y)` holds: each written and ended in place, with no
            // value made for it (docs/DESIGN_V158.md).
            let ints = match items.items() {
                crate::list::Items::Int(v) => Some(v.as_slice()),
                _ => None,
            };
            if let Some(ns) = ints {
                for &n in ns {
                    int(n, out);
                    out.push(END);
                }
                return Ok(());
            }
            for item in items.iter() {
                if let Value::Int(n) = item {
                    int(n, out);
                    out.push(END);
                } else {
                    part(&item, out, depth)?;
                }
            }
        }
        // A `frozenset`: its members, in an order of their own.
        Value::Map(m) if m.is_set() => {
            let mut keys: Vec<&str> = m.keys().map(|k| k.as_str()).collect();
            keys.sort_unstable();
            let from = out.len();
            out.push(MARK);
            out.push('t');
            for k in keys {
                for c in k.chars() {
                    if c == END || c == ESC {
                        out.push(ESC);
                    }
                    out.push(c);
                }
                out.push(END);
            }
            remember(&out[from..], v);
        }
        // An object of a class: under Python's rules it is a key as itself, or by its value
        // when that is what makes two of its kind equal.
        Value::Model(record) if crate::dict::python_rules_running() => {
            let from = out.len();
            out.push(MARK);
            out.push('o');
            match record.key_parts()? {
                None => out.push_str(&format!("{:x}", crate::value::address(v).unwrap_or(0))),
                Some(parts) => {
                    out.push_str(record.name());
                    out.push(END);
                    for p in &parts {
                        part(p, out, depth)?;
                    }
                }
            }
            remember(&out[from..], v);
        }
        Value::Secret(_) => {
            return Err(LangError::SecretLeak(
                "Cannot use secret value as map key".into(),
            ))
        }
        other => {
            return Err(LangError::RuntimeError(format!(
                "Map key must be a string, a number, a Bool or a list of these, found {}",
                crate::stdlib::type_name(other)
            )))
        }
    }
    Ok(())
}

/// Keeps the object a key stands for: reading the key gives it back.
fn remember(key: &str, v: &Value) {
    let kinds = crate::value::kinds();
    let mut keys = kinds.keys.lock().unwrap_or_else(|e| e.into_inner());
    if !keys.contains_key(key) {
        keys.insert(key.to_string(), v.clone());
    }
}

/// One item of a key made of several, and its end.
fn part(item: &Value, out: &mut String, depth: usize) -> Result<(), LangError> {
    if depth > 200 {
        return Err(LangError::RuntimeError(
            "Maximum call depth exceeded: a map key that holds itself".into(),
        ));
    }
    match item {
        // These keys hold neither END nor ESC: written in place, nothing to escape.
        Value::Int(_) | Value::Bool(_) | Value::Float(_) | Value::Unit | Value::Big(_) => {
            encode(item, out, depth + 1)?
        }
        Value::Str(t) if !t.as_str().bytes().any(|b| b <= 2) => encode(item, out, depth + 1)?,
        _ => {
            let mut one = String::new();
            encode(item, &mut one, depth + 1)?;
            for c in one.chars() {
                if c == END || c == ESC {
                    out.push(ESC);
                }
                out.push(c);
            }
        }
    }
    out.push(END);
    Ok(())
}

fn big(b: &crate::bigint::Big, out: &mut String) {
    use std::fmt::Write;
    out.push(MARK);
    out.push('b');
    let _ = write!(out, "{b}");
}

fn int(n: i64, out: &mut String) {
    out.push(MARK);
    out.push('i');
    // The sixteen hex digits of `{:016x}`, written without the formatting machinery: a map
    // with number keys works this out on every read and write.
    let bits = (n as u64) ^ (1 << 63);
    let mut digits = [0u8; 16];
    for (i, byte) in bits.to_be_bytes().iter().enumerate() {
        let pair = HEX_PAIRS[*byte as usize];
        digits[2 * i] = pair[0];
        digits[2 * i + 1] = pair[1];
    }
    // SAFETY: every byte pushed is an ASCII hex digit, so the text stays UTF-8.
    unsafe { out.as_mut_vec().extend_from_slice(&digits) };
}

/// A tuple key with every `True`, `False` or whole `Float` in it written as the whole number
/// it equals: two tuple keys are one key when these are the same (docs/DESIGN_V145.md). The
/// key itself when it holds none.
pub(crate) fn canonical(k: &str) -> Cow<'_, str> {
    let Some(first) = first_form(k) else {
        return Cow::Borrowed(k);
    };
    let b = k.as_bytes();
    let mut out = String::with_capacity(k.len());
    let mut from = 0;
    let mut i = first;
    while i < b.len() {
        if is_form(b, i) {
            out.push_str(&k[from..i + 18]);
            from = i + 19;
            i += 19;
        } else {
            i += 1;
        }
    }
    out.push_str(&k[from..]);
    Cow::Owned(out)
}

/// Whether a `True`, `False` or whole `Float` stands at byte `i` of a tuple key: a whole
/// number's 18 bytes with a letter after them.
#[inline]
fn is_form(b: &[u8], i: usize) -> bool {
    i + 18 < b.len()
        && b[i] == MARK as u8
        && b[i + 1] == b'i'
        && matches!(b[i + 18], b't' | b'g' | b'm')
        && b[i + 2..i + 18]
            .iter()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(c))
}

/// Where the first `True`, `False` or whole `Float` of a tuple key stands; `None` for any
/// other key, or a tuple key that holds none. Only the marks that start a part are looked
/// at, so a key of whole numbers and texts is passed over in one sweep.
#[inline]
pub(crate) fn first_form(k: &str) -> Option<usize> {
    let b = k.as_bytes();
    if b.len() < 2 || b[0] != MARK as u8 || b[1] != b'l' {
        return None;
    }
    let mut i = 2;
    // Whole numbers, each its 18 bytes and the end of its part, are stepped over at once.
    while i + 18 < b.len() && b[i] == MARK as u8 && b[i + 1] == b'i' {
        match b[i + 18] {
            c if c == END as u8 => i += 19,
            b't' | b'g' | b'm' if is_form(b, i) => return Some(i),
            _ => break,
        }
    }
    if i == b.len() {
        return None;
    }
    while let Some(off) = b[i..].iter().position(|&c| c == MARK as u8) {
        i += off;
        if is_form(b, i) {
            return Some(i);
        }
        i += 1;
    }
    None
}

/// The value a map key stands for.
pub(crate) fn value_of(k: &str) -> Value {
    if !k.starts_with(MARK) {
        return Value::Str(crate::Text::from(k));
    }
    decode(k).unwrap_or_else(|| Value::Str(crate::Text::from(k)))
}

fn decode(k: &str) -> Option<Value> {
    let rest = k.strip_prefix(MARK)?;
    let kind = rest.chars().next()?;
    let body = &rest[kind.len_utf8()..];
    Some(match kind {
        's' => Value::Str(crate::Text::from(body)),
        'i' if body.len() == 17 && body.ends_with('t') => Value::Bool(hex_int(&body[..16])? != 0),
        'i' if body.len() == 17 && body.ends_with('g') => {
            Value::Float(hex_int(&body[..16])? as f64)
        }
        'i' if body.len() == 17 && body.ends_with('m') => Value::Float(-0.0),
        'i' => Value::Int(match hex_int(body) {
            Some(n) => n,
            None => (u64::from_str_radix(body, 16).ok()? ^ (1 << 63)) as i64,
        }),
        'f' => {
            let ordered = u64::from_str_radix(body, 16).ok()?;
            let bits = if ordered >> 63 == 1 {
                ordered & !(1 << 63)
            } else {
                !ordered
            };
            Value::Float(f64::from_bits(bits))
        }
        'n' => Value::Unit,
        'b' => crate::bigint::Big::parse(body)?.into_value(),
        'y' => {
            let mut data = Vec::new();
            let mut chars = body.chars();
            while let Some(c) = chars.next() {
                let c = if c == ESC { chars.next()? } else { c };
                data.push(u8::try_from(u32::from(c)).ok()?);
            }
            crate::pybytes::value(&data)
        }
        'l' => {
            let mut items = Vec::new();
            let mut one = String::new();
            let mut chars = body.chars();
            while let Some(c) = chars.next() {
                match c {
                    ESC => one.push(chars.next()?),
                    END => items.push(value_of(&std::mem::take(&mut one))),
                    c => one.push(c),
                }
            }
            // Only a tuple can be a key of Python's.
            Value::List(List::new(items).into_tuple(crate::dict::python_rules_running()))
        }
        'o' | 't' => {
            let kinds = crate::value::kinds();
            let keys = kinds.keys.lock().unwrap_or_else(|e| e.into_inner());
            keys.get(k)?.clone()
        }
        _ => return None,
    })
}

/// Whether a map holds only text keys of its own (every map before this round).
pub(crate) fn is_plain(k: &str) -> bool {
    !k.starts_with(MARK)
}

/// A key as an error message names it: a text in backticks, any other key as its value.
pub(crate) fn shown(k: &str) -> String {
    if is_plain(k) {
        format!("`{k}`")
    } else if crate::dict::python_rules_running() {
        // As Python's `KeyError` shows it: `None`, `(1, 2)`.
        let mut out = String::new();
        crate::pyrt::python_text(&value_of(k), true, &mut out);
        out
    } else {
        value_of(k).to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_int_refuses_any_byte_that_is_not_a_lower_hex_digit() {
        let good = IntKey::new(-42);
        assert_eq!(hex_int(&good.as_str()[2..]), Some(-42));
        for bad in [b'g', b'A', b'F', b' ', 0u8, 0x7f, b'/', b':', b'`'] {
            let mut b = good.as_str().as_bytes()[2..].to_vec();
            b[7] = bad;
            let text = String::from_utf8(b).unwrap();
            assert_eq!(hex_int(&text), None, "byte {bad}");
        }
        assert_eq!(hex_int("00000000000000é"), None);
        for n in [
            0i64,
            1,
            -1,
            9,
            10,
            15,
            16,
            0x0123_4567_89ab_cdef,
            i64::MIN,
            i64::MAX,
            -0xabc,
        ] {
            assert_eq!(hex_int(&IntKey::new(n).as_str()[2..]), Some(n), "{n}");
            assert_eq!(int_key(IntKey::new(n).as_str()), Some(n));
        }
        // Each byte value in each place: only lower-case hex digits are taken.
        for place in 0..16 {
            for byte in 0u8..0x80 {
                let mut b = *b"0123456789abcdef";
                b[place] = byte;
                let text = String::from_utf8(b.to_vec()).unwrap();
                let want = u64::from_str_radix(&text, 16)
                    .ok()
                    .filter(|_| !text.bytes().any(|c| c.is_ascii_uppercase() || c == b'+'))
                    .map(|n| (n ^ (1 << 63)) as i64);
                assert_eq!(hex_int(&text), want, "{text:?}");
            }
        }
        assert_eq!(int_key("word"), None);
    }

    #[test]
    fn whole_number_keys_are_the_hex_text_they_always_were() {
        let mut values = vec![
            0i64,
            1,
            -1,
            7,
            15,
            16,
            255,
            -255,
            i64::MAX,
            i64::MIN,
            1 << 40,
        ];
        let mut x: u64 = 0x9E37_79B9_7F4A_7C15;
        for _ in 0..2000 {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            values.push(x as i64);
            values.push((x % 2000) as i64 - 1000);
        }
        for n in values {
            let mut out = String::new();
            int(n, &mut out);
            assert_eq!(
                out,
                format!("{MARK}i{:016x}", (n as u64) ^ (1 << 63)),
                "{n}"
            );
            assert_eq!(value_of(&out), Value::Int(n));
        }
    }
}
