//! Python's format language beyond what `{x:.2f}` of the language takes (docs/DESIGN_V64.md):
//! `{n:,}`, `{share:.1%}`, `{n:+d}`, `{n:#x}`, `{x:e}`, and the dates of the library, which
//! are texts (`2026-03-01`, `2026-03-01 10:30:00`): `strftime`, `strptime`.

use crate::{LangError, Value};

fn err(msg: impl Into<String>) -> LangError {
    LangError::RuntimeError(msg.into())
}

/// Whether `spec` is a format of Python's that this file reads (the parser asks before the
/// program runs).
pub(crate) fn known(spec: &str) -> bool {
    spec.contains('%') && !spec.ends_with('%') || Spec::read(spec).is_some()
}

#[derive(Clone, Copy)]
struct Spec {
    fill: char,
    align: Option<char>,
    sign: char,
    /// Whether a sign is written in the spec (`-` too).
    sign_given: bool,
    /// `z`: a negative zero is written as zero.
    no_negative_zero: bool,
    /// `0` before the width with no alignment: a number's zeros go after its sign.
    zero: bool,
    alternate: bool,
    width: usize,
    group: Option<char>,
    /// Both `,` and `_`, which Python refuses whatever the value.
    both_groups: bool,
    places: Option<usize>,
    kind: Option<char>,
}

impl Spec {
    /// Reads the spec byte by byte, allocating nothing: only the fill may be outside ASCII,
    /// and any other byte outside it makes the spec unknown.
    fn read(spec: &str) -> Option<Spec> {
        let b = spec.as_bytes();
        let is_align = |c: Option<&u8>| matches!(c, Some(b'<' | b'>' | b'^' | b'='));
        let mut s = Spec {
            fill: ' ',
            align: None,
            sign: '-',
            sign_given: false,
            no_negative_zero: false,
            zero: false,
            alternate: false,
            width: 0,
            group: None,
            both_groups: false,
            places: None,
            kind: None,
        };
        let mut fill_given = false;
        let first = spec.chars().next();
        let second_at = first.map_or(0, char::len_utf8);
        let mut i = 0;
        if is_align(b.get(second_at)) && first.is_some() {
            s.fill = first.unwrap_or(' ');
            fill_given = true;
            s.align = Some(char::from(b[second_at]));
            i = second_at + 1;
        } else if is_align(b.first()) {
            s.align = Some(char::from(b[0]));
            i = 1;
        }
        if let Some(sign @ (b'+' | b'-' | b' ')) = b.get(i) {
            s.sign = char::from(*sign);
            s.sign_given = true;
            i += 1;
        }
        if b.get(i) == Some(&b'z') {
            s.no_negative_zero = true;
            i += 1;
        }
        if b.get(i) == Some(&b'#') {
            s.alternate = true;
            i += 1;
        }
        // As CPython reads it: `0` is the fill when none is written, and with no alignment
        // a number's zeros go after its sign (a text's still after the text).
        if b.get(i) == Some(&b'0') && !fill_given {
            s.fill = '0';
            s.zero = s.align.is_none();
            i += 1;
        }
        // Digits as a number; `None` when there are none or too many.
        let number = |i: &mut usize| {
            let start = *i;
            let mut n: Option<usize> = Some(0);
            while let Some(d @ b'0'..=b'9') = b.get(*i) {
                n = n
                    .and_then(|n| n.checked_mul(10))
                    .and_then(|n| n.checked_add(usize::from(d - b'0')));
                *i += 1;
            }
            if *i == start {
                None
            } else {
                n
            }
        };
        s.width = number(&mut i).unwrap_or(0);
        if let Some(g @ (b',' | b'_')) = b.get(i) {
            s.group = Some(char::from(*g));
            i += 1;
            if let Some(b',' | b'_') = b.get(i) {
                s.both_groups = true;
                i += 1;
            }
        }
        if b.get(i) == Some(&b'.') {
            i += 1;
            s.places = Some(number(&mut i)?);
        }
        // Any one character is a kind here; whether the value takes it is asked later.
        if let Some(k) = b.get(i) {
            if !k.is_ascii() {
                return None;
            }
            s.kind = Some(char::from(*k));
            i += 1;
        }
        let small = s.width <= crate::stdlib::MAX_FORMAT_WIDTH && s.places.unwrap_or(0) <= 340;
        (i == b.len() && small).then_some(s)
    }

    /// The text at its width: `sign` stays in front of zeros.
    fn pad(&self, sign: &str, body: &str, default: char) -> String {
        self.emit(&[sign], count(body), body.len(), default, |out| {
            out.push_str(body)
        })
    }

    /// The text at its width, made in one string: the parts of `sign`, then the body that
    /// `body` writes, `chars` characters and `bytes` bytes long.
    fn emit(
        &self,
        sign: &[&str],
        chars: usize,
        bytes: usize,
        default: char,
        body: impl FnOnce(&mut String),
    ) -> String {
        let mut out = String::new();
        self.emit_into(&mut out, sign, chars, bytes, default, body);
        out
    }

    /// [`Spec::emit`], at the end of `out`.
    fn emit_into(
        &self,
        out: &mut String,
        sign: &[&str],
        chars: usize,
        bytes: usize,
        default: char,
        body: impl FnOnce(&mut String),
    ) {
        let sign_chars: usize = sign.iter().map(|t| count(t)).sum();
        let sign_bytes: usize = sign.iter().map(|t| t.len()).sum();
        let gap = self.width.saturating_sub(sign_chars + chars);
        out.reserve(sign_bytes + bytes + gap * self.fill.len_utf8());
        let fill = |out: &mut String, n: usize| {
            if self.fill.is_ascii() {
                out.extend(std::iter::repeat_n(self.fill, n));
            } else {
                for _ in 0..n {
                    out.push(self.fill);
                }
            }
        };
        let signs = |out: &mut String| sign.iter().for_each(|t| out.push_str(t));
        let default = if default == '>' && self.zero {
            '='
        } else {
            default
        };
        match self.align.unwrap_or(default) {
            '<' => {
                signs(out);
                body(out);
                fill(out, gap);
            }
            '^' => {
                fill(out, gap / 2);
                signs(out);
                body(out);
                fill(out, gap - gap / 2);
            }
            '=' => {
                signs(out);
                fill(out, gap);
                body(out);
            }
            _ => {
                fill(out, gap);
                signs(out);
                body(out);
            }
        }
    }

    /// Whether the digits are filled with zeros up to the width (`{n:0=8,}`, `{n:08,}`):
    /// then the separators go between those zeros too, the slow way.
    fn zero_filled(&self) -> bool {
        self.fill == '0' && (self.align == Some('=') || (self.align.is_none() && self.zero))
    }

    /// The characters `digits` takes with its separators, one before every group of `every`.
    fn grouped_len(&self, digits: usize, every: usize) -> usize {
        match self.group {
            Some(_) if digits > 0 => digits + (digits - 1) / every,
            _ => digits,
        }
    }

    /// Appends `digits` with its separators (no zeros added).
    fn push_grouped(&self, out: &mut String, digits: &[u8], every: usize) {
        let Some(g) = self.group else {
            out.extend(digits.iter().map(|&d| char::from(d)));
            return;
        };
        let n = digits.len();
        if g.is_ascii() && n <= 64 {
            // Laid out as bytes, then added in one step.
            let mut buf = [0u8; 96];
            let mut k = 0;
            for (i, &d) in digits.iter().enumerate() {
                if i > 0 && (n - i).is_multiple_of(every) {
                    buf[k] = g as u8;
                    k += 1;
                }
                buf[k] = d;
                k += 1;
            }
            out.push_str(std::str::from_utf8(&buf[..k]).unwrap_or(""));
            return;
        }
        for (i, &d) in digits.iter().enumerate() {
            if i > 0 && (n - i).is_multiple_of(every) {
                out.push(g);
            }
            out.push(char::from(d));
        }
    }

    fn sign_of(&self, negative: bool) -> &'static str {
        match (negative, self.sign) {
            (true, _) => "-",
            (false, '+') => "+",
            (false, ' ') => " ",
            _ => "",
        }
    }

    /// `digits` with its separators, filled with zeros up to the width where asked.
    fn grouped(&self, digits: &str, every: usize, room: usize) -> String {
        let Some(g) = self.group else {
            return digits.to_string();
        };
        // `zeros` zeros, then the digits, a separator before every group of `every`.
        let group = |zeros: usize| {
            let n = digits.len() + zeros;
            let mut out = String::with_capacity(n + n / every);
            for i in 0..n {
                if i > 0 && (n - i).is_multiple_of(every) {
                    out.push(g);
                }
                out.push(if i < zeros {
                    '0'
                } else {
                    char::from(digits.as_bytes()[i - zeros])
                });
            }
            out
        };
        let mut zeros = 0;
        let mut out = group(0);
        if self.zero_filled() {
            while out.len() < room {
                zeros += 1;
                out = group(zeros);
            }
        }
        out
    }

    /// A whole number past 64 bits: as [`Spec::whole`], with its digits.
    fn big(&self, b: &crate::bigint::Big, spec: &str) -> Result<String, LangError> {
        let abs = b.abs();
        let (prefix, digits, every) = match self.kind {
            Some('b') => ("0b", abs.power_of_two_digits(1), 4),
            Some('o') => ("0o", abs.power_of_two_digits(3), 4),
            Some('x') => ("0x", abs.power_of_two_digits(4), 4),
            Some('X') => ("0X", abs.power_of_two_digits(4).to_uppercase(), 4),
            Some('c') => {
                return Err(err(
                    "OverflowError: Python int too large to convert to C long",
                ))
            }
            None | Some('d' | 'n') => ("", abs.to_string(), 3),
            _ => return Err(unknown(spec, "int")),
        };
        self.whole_parts(b.is_negative(), prefix, &digits, every)
    }

    fn whole(&self, n: i64, spec: &str) -> Result<String, LangError> {
        let abs = n.unsigned_abs();
        // The digits worked out in place and the text made in one string, unless zeros
        // fill the width between separators.
        if self.places.is_none() && !(self.group.is_some() && self.zero_filled()) {
            let (prefix, base, every, upper): (&str, u64, usize, bool) = match self.kind {
                Some('b') => ("0b", 2, 4, false),
                Some('o') => ("0o", 8, 4, false),
                Some('x') => ("0x", 16, 4, false),
                Some('X') => ("0X", 16, 4, true),
                None | Some('d' | 'n') => ("", 10, 3, false),
                _ => ("", 0, 0, false),
            };
            if base != 0 {
                let mut buf = [0u8; 64];
                let mut at = buf.len();
                let mut m = abs;
                let table: &[u8; 16] = if upper {
                    b"0123456789ABCDEF"
                } else {
                    b"0123456789abcdef"
                };
                loop {
                    at -= 1;
                    buf[at] = table[(m % base) as usize];
                    m /= base;
                    if m == 0 {
                        break;
                    }
                }
                let digits = &buf[at..];
                let shown = self.grouped_len(digits.len(), every);
                let seps = shown - digits.len();
                let bytes = shown + seps * self.group.map_or(1, char::len_utf8) - seps;
                let prefix = if self.alternate { prefix } else { "" };
                return Ok(
                    self.emit(&[self.sign_of(n < 0), prefix], shown, bytes, '>', |out| {
                        self.push_grouped(out, digits, every)
                    }),
                );
            }
        }
        let (prefix, digits, every) = match self.kind {
            Some('b') => ("0b", format!("{abs:b}"), 4),
            Some('o') => ("0o", format!("{abs:o}"), 4),
            Some('x') => ("0x", format!("{abs:x}"), 4),
            Some('X') => ("0X", format!("{abs:X}"), 4),
            Some('c') => {
                let c = u32::try_from(n)
                    .ok()
                    .and_then(char::from_u32)
                    .ok_or_else(|| err("OverflowError: %c arg not in range(0x110000)"))?;
                return Ok(self.pad("", &c.to_string(), '>'));
            }
            None | Some('d' | 'n') => ("", abs.to_string(), 3),
            _ => return Err(unknown(spec, "int")),
        };
        self.whole_parts(n < 0, prefix, &digits, every)
    }

    fn whole_parts(
        &self,
        negative: bool,
        prefix: &str,
        digits: &str,
        every: usize,
    ) -> Result<String, LangError> {
        if self.places.is_some() {
            return Err(err(
                "ValueError: Precision not allowed in integer format specifier",
            ));
        }
        let mut sign = self.sign_of(negative).to_string();
        if self.alternate {
            sign.push_str(prefix);
        }
        let body = self.grouped(digits, every, self.width.saturating_sub(sign.len()));
        Ok(self.pad(&sign, &body, '>'))
    }

    fn number(&self, x: f64, spec: &str) -> Result<String, LangError> {
        let mut out = String::new();
        self.number_into(x, spec, &mut out)?;
        Ok(out)
    }

    /// [`Spec::number`], at the end of `out`.
    fn number_into(&self, x: f64, spec: &str, out: &mut String) -> Result<(), LangError> {
        let a = x.abs();
        let upper = matches!(self.kind, Some('E' | 'F' | 'G'));
        let places = self.places.unwrap_or(6);
        let mut body = if !a.is_finite() {
            if a.is_nan() { "nan" } else { "inf" }.to_string()
        } else {
            match self.kind {
                Some('f' | 'F') => fixed(a, places),
                Some('%') => fixed(a * 100.0, places),
                Some('e' | 'E') => exponent(a, places),
                Some('g' | 'G' | 'n') => general(a, places.max(1), false, self.alternate),
                None if self.places.is_some() => general(a, places.max(1), true, self.alternate),
                None => {
                    let mut s = String::new();
                    crate::pyrt::python_text(&Value::Float(a), false, &mut s);
                    s
                }
                _ => return Err(unknown(spec, "float")),
            }
        };
        // `z`: a number that rounds to zero is written without its minus.
        let negative = x.is_sign_negative()
            && !x.is_nan()
            && !(self.no_negative_zero && !body.bytes().any(|c| (b'1'..=b'9').contains(&c)));
        let sign = self.sign_of(negative);
        // `#`: the point stays, also with no digits after it.
        if self.alternate && a.is_finite() && !body.contains('.') {
            let at = body.find('e').unwrap_or(body.len());
            body.insert(at, '.');
        }
        if self.group.is_some() && a.is_finite() && !upper && !self.zero_filled() {
            // The head's digits grouped as they are written into the one string.
            let at = body.find(['.', 'e']).unwrap_or(body.len());
            let (head, tail) = body.split_at(at);
            let percent = self.kind == Some('%');
            let shown = self.grouped_len(head.len(), 3);
            let g = self.group.map_or(0, char::len_utf8);
            let chars = shown + tail.len() + usize::from(percent);
            let bytes = chars + (shown - head.len()) * (g - 1);
            self.emit_into(out, &[sign], chars, bytes, '>', |out| {
                self.push_grouped(out, head.as_bytes(), 3);
                out.push_str(tail);
                if percent {
                    out.push('%');
                }
            });
            return Ok(());
        }
        if self.kind == Some('%') && !upper && (self.group.is_none() || !a.is_finite()) {
            self.emit_into(out, &[sign], count(&body) + 1, body.len() + 1, '>', |out| {
                out.push_str(&body);
                out.push('%');
            });
            return Ok(());
        }
        if self.group.is_some() && a.is_finite() {
            let at = body.find(['.', 'e']).unwrap_or(body.len());
            let tail = body.split_off(at);
            let percent = usize::from(self.kind == Some('%'));
            let room = self.width.saturating_sub(sign.len() + tail.len() + percent);
            body = self.grouped(&body, 3, room) + &tail;
        }
        if self.kind == Some('%') {
            body.push('%');
        }
        if upper {
            body = body.to_uppercase();
        }
        self.emit_into(out, &[sign], count(&body), body.len(), '>', |out| {
            out.push_str(&body)
        });
        Ok(())
    }
}

/// The characters of `t`.
fn count(t: &str) -> usize {
    if t.is_ascii() {
        t.len()
    } else {
        t.chars().count()
    }
}

/// The exact decimal of `a` (finite, not negative) with `places` digits after the point,
/// ties to even, as `{a:.places$}` writes it. Without the formatting machinery when the digits
/// fit in 52 bits: `a * 10^p` is worked out exactly as the sum of two Floats, and that sum's
/// place against the halfway point is the sign of one more correctly rounded addition (the
/// runtime's `py_fmt_fixed` runs the same steps).
fn fixed(a: f64, places: usize) -> String {
    const P10: [f64; 16] = [
        1e0, 1e1, 1e2, 1e3, 1e4, 1e5, 1e6, 1e7, 1e8, 1e9, 1e10, 1e11, 1e12, 1e13, 1e14, 1e15,
    ];
    if places > 15 || !(a == 0.0 || (a >= 1e-250 && a * P10[places] < 4_503_599_627_370_496.0)) {
        return format!("{a:.places$}");
    }
    let (hi, lo) = crate::stdlib::two_prod(a, P10[places]);
    let whole = hi.floor();
    let half = ((hi - whole) - 0.5) + lo;
    let mut m = whole as u64;
    // Rounding gives 0 only for an exact 0: then the product is halfway.
    if half > 0.0 || (half == 0.0 && m & 1 == 1) {
        m += 1;
    }
    let mut rev = [0u8; 40];
    let mut n = 0;
    loop {
        rev[n] = b'0' + (m % 10) as u8;
        n += 1;
        m /= 10;
        if m == 0 && n > places {
            break;
        }
    }
    let mut out = String::with_capacity(n + 1);
    for k in (places..n).rev() {
        out.push(char::from(rev[k]));
    }
    if places > 0 {
        out.push('.');
        for k in (0..places).rev() {
            out.push(char::from(rev[k]));
        }
    }
    out
}

fn unknown(spec: &str, of: &str) -> LangError {
    err(format!(
        "ValueError: Unknown format code '{}' for object of type '{of}'",
        spec.chars().last().unwrap_or(' ')
    ))
}

/// `1.5e+03`: at least two digits in the exponent, always a sign.
fn exponent(a: f64, places: usize) -> String {
    let s = format!("{a:.places$e}");
    let (m, e) = s.split_once('e').unwrap_or((&s, "0"));
    let e: i32 = e.parse().unwrap_or(0);
    let sign = if e < 0 { '-' } else { '+' };
    format!("{m}e{sign}{:02}", e.abs())
}

/// `places` significant digits, with an exponent for the very large and the very small.
fn general(a: f64, places: usize, keep_point: bool, alternate: bool) -> String {
    // Zero goes the same way, with the exponent 0: `{0.0:.1}` is `0e+00`, as in Python.
    let e = exponent(a, places - 1);
    let (_, exp) = e.split_once('e').unwrap_or(("", "0"));
    let exp: i32 = exp.parse().unwrap_or(0);
    let trim = |s: String| {
        if alternate {
            s
        } else if s.contains('.') {
            s.trim_end_matches('0').trim_end_matches('.').to_string()
        } else {
            s
        }
    };
    let limit = places as i32 - i32::from(keep_point);
    if exp < -4 || exp >= limit.max(i32::from(!keep_point)) {
        let (m, tail) = e.split_once('e').unwrap_or((&e, "+00"));
        return format!("{}e{tail}", trim(m.to_string()));
    }
    let after = (places as i32 - 1 - exp).max(0) as usize;
    let s = trim(format!("{a:.after$}"));
    if keep_point && !s.contains('.') {
        s + ".0"
    } else {
        s
    }
}

thread_local! {
    /// The specs read last, each with what it reads as: a loop formats with the same few.
    static KEPT: std::cell::RefCell<Vec<(Box<str>, Spec)>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// [`Spec::read`], found again among the last few specs when it is one of them.
fn read_kept(spec: &str) -> Option<Spec> {
    KEPT.with(|kept| {
        let mut kept = kept.borrow_mut();
        if let Some((_, s)) = kept.iter().find(|(k, _)| &**k == spec) {
            return Some(*s);
        }
        let s = Spec::read(spec)?;
        if kept.len() == 8 {
            kept.remove(0);
        }
        kept.push((spec.into(), s));
        Some(s)
    })
}

/// `format(value, spec)`, `f"{value:spec}"`, with Python's errors in Python's order.
pub(crate) fn format(v: &Value, spec: &str) -> Result<String, LangError> {
    // A date is a text: `%Y`-style directives are its format, unless the spec reads as one
    // of the format language's (`>8%` is the percent kind, which a text refuses).
    if let (Value::Str(s), true) = (v, spec.contains('%')) {
        if read_kept(spec).is_none() {
            return strftime(s, spec);
        }
    }
    let of = crate::pyrt::kind_name(v);
    let Some(s) = read_kept(spec) else {
        return Err(err(format!(
            "ValueError: Invalid format specifier '{spec}' for object of type '{of}'"
        )));
    };
    // `None`, lists, tuples and sets take only the empty spec.
    let plain_object = match v {
        Value::Unit => true,
        Value::List(l) => {
            l.shape() != crate::list::Shape::Bytes && l.shape() != crate::list::Shape::ByteArray
        }
        Value::Map(m) => matches!(m.kind(), crate::dict::Kind::Set | crate::dict::Kind::Frozen),
        _ => false,
    };
    if plain_object && !spec.is_empty() {
        return Err(err(format!(
            "TypeError: unsupported format string passed to {of}.__format__"
        )));
    }
    if s.both_groups {
        return Err(err("ValueError: Cannot specify both ',' and '_'."));
    }
    let whole = matches!(v, Value::Int(_) | Value::Big(_))
        || (matches!(v, Value::Bool(_)) && !spec.is_empty());
    let floating = |k: char| "eEfFgG%".contains(k);
    // The kind the value gives a spec that names none, and the separators it allows.
    let kind = s.kind.unwrap_or(match v {
        _ if whole => 'd',
        Value::Float(_) => '\0',
        _ => 's',
    });
    if let Some(g) = s.group {
        let fits = "defgEG%F\0".contains(kind) || (g == '_' && "boxX".contains(kind));
        if !fits {
            return Err(err(format!(
                "ValueError: Cannot specify '{g}' with '{kind}'."
            )));
        }
    }
    match v {
        _ if whole && s.kind.is_some_and(floating) => {
            let x = match v {
                Value::Big(b) => crate::value::big_to_float(b)?,
                Value::Bool(b) => f64::from(u8::from(*b)),
                Value::Int(n) => *n as f64,
                _ => 0.0,
            };
            s.number(x, spec)
        }
        _ if whole => {
            if !"bcdoxXn".contains(kind) {
                return Err(unknown(spec, of));
            }
            if s.places.is_some() {
                return Err(err(
                    "ValueError: Precision not allowed in integer format specifier",
                ));
            }
            if s.no_negative_zero {
                return Err(err(
                    "ValueError: Negative zero coercion (z) not allowed in integer format specifier",
                ));
            }
            if kind == 'c' && s.sign_given {
                return Err(err(
                    "ValueError: Sign not allowed with integer format specifier 'c'",
                ));
            }
            if kind == 'c' && s.alternate {
                return Err(err(
                    "ValueError: Alternate form (#) not allowed with integer format specifier 'c'",
                ));
            }
            match v {
                Value::Big(b) => s.big(b, spec),
                Value::Bool(b) => s.whole(i64::from(*b), spec),
                Value::Int(n) => s.whole(*n, spec),
                _ => Err(unknown(spec, of)),
            }
        }
        Value::Float(x) => s.number(*x, spec),
        other => {
            if kind != 's' {
                return Err(unknown(spec, of));
            }
            let refused = if s.sign_given && s.sign == ' ' {
                Some("Space not allowed in string format specifier")
            } else if s.sign_given {
                Some("Sign not allowed in string format specifier")
            } else if s.no_negative_zero {
                Some("Negative zero coercion (z) not allowed in string format specifier")
            } else if s.alternate {
                Some("Alternate form (#) not allowed in string format specifier")
            } else if s.align == Some('=') {
                Some("'=' alignment not allowed in string format specifier")
            } else {
                None
            };
            if let Some(why) = refused {
                return Err(err(format!("ValueError: {why}")));
            }
            let mut shown = String::new();
            crate::pyrt::python_text(other, false, &mut shown);
            if let Some(n) = s.places {
                shown = shown.chars().take(n).collect();
            }
            Ok(s.pad("", &shown, '<'))
        }
    }
}

/// `"%s has %.2f" % (name, x)`: Python's `%` formatting, every flag (`-0+ #`), widths and
/// places (also `*`), `%(name)s` of a dict, and the kinds `d i u o x X e E f F g G c s r a`,
/// with Python's errors.
pub(crate) fn percent(text: &str, args: &Value) -> Result<String, LangError> {
    // A tuple gives one value to each format; a dict or a list is one value, read by key
    // with `%(name)s`, and then values that no format takes are no fault (Python's rules).
    let owned: Vec<Value>;
    let (items, mapping): (&[Value], bool) = match args {
        Value::List(xs) if xs.is_tuple() || !crate::dict::python_rules_running() => {
            match xs.items() {
                crate::list::Items::Any(values) => (&values[..], false),
                _ => {
                    owned = xs.to_vec();
                    (&owned, false)
                }
            }
        }
        Value::List(_) | Value::Map(_) => (std::slice::from_ref(args), true),
        one => (std::slice::from_ref(one), false),
    };
    let b = text.as_bytes();
    let mut out = String::with_capacity(text.len() + 16 * items.len());
    let mut next = 0usize;
    let mut used_key = false;
    let mut i = 0;
    while i < b.len() {
        let start = i;
        while i < b.len() && b[i] != b'%' {
            i += 1;
        }
        out.push_str(&text[start..i]);
        if i >= b.len() {
            break;
        }
        i += 1;
        if i < b.len() && b[i] == b'%' {
            out.push('%');
            i += 1;
            continue;
        }
        // `%(name)s`: the value at `name` of the dict.
        let mut keyed: Option<Value> = None;
        if i < b.len() && b[i] == b'(' {
            if !mapping {
                return Err(err("TypeError: format requires a mapping"));
            }
            let mut depth = 1;
            let k0 = i + 1;
            i += 1;
            while i < b.len() && depth > 0 {
                match b[i] {
                    b'(' => depth += 1,
                    b')' => depth -= 1,
                    _ => {}
                }
                i += 1;
            }
            if depth > 0 {
                return Err(err("ValueError: incomplete format key"));
            }
            let key = &text[k0..i - 1];
            used_key = true;
            keyed = Some(match args {
                Value::Map(m) => m
                    .get(key)
                    .cloned()
                    .ok_or_else(|| err(format!("KeyError: {key}")))?,
                _ => {
                    return Err(err(
                        "TypeError: list indices must be integers or slices, not str",
                    ))
                }
            });
        }
        let (mut left, mut zero, mut plus, mut space, mut alt) =
            (false, false, false, false, false);
        while i < b.len() {
            match b[i] {
                b'-' => left = true,
                b'0' => zero = true,
                b'+' => plus = true,
                b' ' => space = true,
                b'#' => alt = true,
                _ => break,
            }
            i += 1;
        }
        let take = |next: &mut usize| -> Result<&Value, LangError> {
            let v = items
                .get(*next)
                .ok_or_else(|| err("TypeError: not enough arguments for format string"))?;
            *next += 1;
            Ok(v)
        };
        let mut width: usize = 0;
        if i < b.len() && b[i] == b'*' {
            i += 1;
            match take(&mut next)? {
                Value::Int(w) => {
                    if *w < 0 {
                        left = true;
                    }
                    width = w.unsigned_abs() as usize;
                }
                Value::Bool(w) => width = usize::from(*w),
                _ => return Err(err("TypeError: * wants int")),
            }
        } else {
            while i < b.len() && b[i].is_ascii_digit() {
                width = width
                    .saturating_mul(10)
                    .saturating_add(usize::from(b[i] - b'0'));
                i += 1;
            }
        }
        let mut prec: Option<usize> = None;
        if i < b.len() && b[i] == b'.' {
            i += 1;
            let mut p = 0usize;
            if i < b.len() && b[i] == b'*' {
                i += 1;
                match take(&mut next)? {
                    Value::Int(w) => p = (*w).max(0) as usize,
                    Value::Bool(w) => p = usize::from(*w),
                    _ => return Err(err("TypeError: * wants int")),
                }
            } else {
                while i < b.len() && b[i].is_ascii_digit() {
                    p = p
                        .saturating_mul(10)
                        .saturating_add(usize::from(b[i] - b'0'));
                    i += 1;
                }
            }
            prec = Some(p);
        }
        // One length mark of C's (`%ld`), which says nothing here.
        if i < b.len() && matches!(b[i], b'h' | b'l' | b'L') {
            i += 1;
        }
        if i >= b.len() {
            return Err(err("ValueError: incomplete format"));
        }
        let kind_at = i;
        let kind = text[i..].chars().next().unwrap_or(' ');
        i += kind.len_utf8();
        let v = match &keyed {
            Some(v) => v,
            None => take(&mut next)?,
        };
        let flags = Flags {
            left,
            zero,
            plus,
            space,
            width,
            prec,
        };
        match kind {
            'd' | 'i' | 'u' => {
                if let Value::Int(n) = v {
                    // The digits on the stack: no text made for them.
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
                    let digits = std::str::from_utf8(&buf[at..]).unwrap_or("0");
                    put_number(&mut out, &flags, *n < 0, "", digits);
                } else {
                    let (neg, digits) = whole_digits(v, kind)?;
                    put_number(&mut out, &flags, neg, "", &digits);
                }
            }
            'x' | 'X' | 'o' if matches!(v, Value::Big(_)) => {
                let Value::Big(b) = v else { unreachable!() };
                let (digits, prefix) = match kind {
                    'x' => (b.power_of_two_digits(4), "0x"),
                    'X' => (b.power_of_two_digits(4).to_uppercase(), "0X"),
                    _ => (b.power_of_two_digits(3), "0o"),
                };
                put_number(
                    &mut out,
                    &flags,
                    b.is_negative(),
                    if alt { prefix } else { "" },
                    &digits,
                );
            }
            'x' | 'X' | 'o' => {
                let n = match v {
                    Value::Int(n) => *n,
                    Value::Bool(t) => i64::from(*t),
                    other => {
                        return Err(err(format!(
                            "TypeError: %{kind} format: an integer is required, not {}",
                            crate::pyrt::kind_name(other)
                        )))
                    }
                };
                let m = n.unsigned_abs();
                let (digits, prefix) = match kind {
                    'x' => (format!("{m:x}"), "0x"),
                    'X' => (format!("{m:X}"), "0X"),
                    _ => (format!("{m:o}"), "0o"),
                };
                put_number(
                    &mut out,
                    &flags,
                    n < 0,
                    if alt { prefix } else { "" },
                    &digits,
                );
            }
            'e' | 'E' | 'f' | 'F' | 'g' | 'G' => {
                let x = match v {
                    Value::Float(x) => *x,
                    Value::Int(n) => *n as f64,
                    Value::Big(b) => crate::value::big_to_float(b)?,
                    Value::Bool(t) => f64::from(u8::from(*t)),
                    other => {
                        return Err(err(format!(
                            "TypeError: must be real number, not {}",
                            crate::pyrt::kind_name(other)
                        )))
                    }
                };
                // The spec of Python's format language this format stands for, made in place.
                let spec = Spec {
                    fill: if zero && !left { '0' } else { ' ' },
                    align: if left {
                        Some('<')
                    } else if zero {
                        Some('=')
                    } else {
                        None
                    },
                    sign: if plus {
                        '+'
                    } else if space {
                        ' '
                    } else {
                        '-'
                    },
                    sign_given: plus || space,
                    no_negative_zero: false,
                    zero: false,
                    alternate: alt,
                    width,
                    group: None,
                    both_groups: false,
                    places: prec,
                    kind: Some(kind),
                };
                spec.number_into(x, "", &mut out)?;
            }
            // A text as it is, in no width: straight into the result.
            's' if prec.is_none() && width == 0 && matches!(v, Value::Str(_)) => {
                if let Value::Str(t) = v {
                    out.push_str(t.as_str());
                }
            }
            's' | 'r' | 'a' => {
                let mut shown = String::new();
                crate::pyrt::python_text(v, kind != 's', &mut shown);
                if kind == 'a' {
                    shown = ascii_only(&shown);
                }
                let shown = match prec {
                    Some(p) => match shown.char_indices().nth(p) {
                        Some((cut, _)) => &shown[..cut],
                        None => &shown[..],
                    },
                    None => &shown[..],
                };
                pad(&mut out, shown, width, left);
            }
            'c' => {
                let ch = match v {
                    Value::Int(n) => {
                        if !(0..0x110000).contains(n) {
                            return Err(err("OverflowError: %c arg not in range(0x110000)"));
                        }
                        char::from_u32(*n as u32)
                            .ok_or_else(|| err("ValueError: %c arg is a surrogate"))?
                    }
                    Value::Bool(t) => char::from(u8::from(*t)),
                    Value::Str(t) if t.as_str().chars().count() == 1 => {
                        t.as_str().chars().next().unwrap_or(' ')
                    }
                    _ => return Err(err("TypeError: %c requires int or char")),
                };
                let mut tmp = [0u8; 4];
                pad(&mut out, ch.encode_utf8(&mut tmp), width, left);
            }
            other => {
                return Err(err(format!(
                    "ValueError: unsupported format character '{other}' ({:#x}) at index {}",
                    u32::from(other),
                    text[..kind_at].chars().count()
                )))
            }
        }
    }
    if !mapping && !used_key && next < items.len() {
        return Err(err(
            "TypeError: not all arguments converted during string formatting",
        ));
    }
    Ok(out)
}

/// The flags, width and places of one `%` format.
struct Flags {
    left: bool,
    zero: bool,
    plus: bool,
    space: bool,
    width: usize,
    prec: Option<usize>,
}

/// The digits of a whole number for `%d`, and whether it is below zero; a Float is cut toward
/// zero, as Python's `int` cuts it.
fn whole_digits(v: &Value, kind: char) -> Result<(bool, String), LangError> {
    Ok(match v {
        Value::Int(n) => (*n < 0, n.unsigned_abs().to_string()),
        Value::Big(b) => (b.is_negative(), b.abs().to_string()),
        Value::Bool(t) => (false, u8::from(*t).to_string()),
        Value::Float(x) if x.is_nan() => {
            return Err(err("ValueError: cannot convert float NaN to integer"))
        }
        Value::Float(x) if x.is_infinite() => {
            return Err(err(
                "OverflowError: cannot convert float infinity to integer",
            ))
        }
        Value::Float(x) => {
            let t = x.trunc();
            (t < 0.0, format!("{:.0}", t.abs()))
        }
        other => {
            return Err(err(format!(
                "TypeError: %{kind} format: a real number is required, not {}",
                crate::pyrt::kind_name(other)
            )))
        }
    })
}

/// A whole number of a `%` format: its places as least digits, the sign, the prefix of `#`,
/// then the width with spaces, or with zeros after the sign under `0`.
fn put_number(out: &mut String, f: &Flags, neg: bool, prefix: &str, digits: &str) {
    let sign = if neg {
        "-"
    } else if f.plus {
        "+"
    } else if f.space {
        " "
    } else {
        ""
    };
    let zeros = f.prec.map_or(0, |p| p.saturating_sub(digits.len()));
    let len = sign.len() + prefix.len() + zeros + digits.len();
    let room = f.width.saturating_sub(len);
    if room > 0 && !f.left && !f.zero {
        out.extend(std::iter::repeat_n(' ', room));
    }
    out.push_str(sign);
    out.push_str(prefix);
    if room > 0 && !f.left && f.zero {
        out.extend(std::iter::repeat_n('0', room));
    }
    out.extend(std::iter::repeat_n('0', zeros));
    out.push_str(digits);
    if room > 0 && f.left {
        out.extend(std::iter::repeat_n(' ', room));
    }
}

/// `text` in `width` characters, with spaces before it, or after it under `-`.
fn pad(out: &mut String, text: &str, width: usize, left: bool) {
    let room = width.saturating_sub(text.chars().count());
    if !left {
        out.extend(std::iter::repeat_n(' ', room));
    }
    out.push_str(text);
    if left {
        out.extend(std::iter::repeat_n(' ', room));
    }
}

/// Python's `ascii`: every character past ASCII as `\xhh`, `\uhhhh` or `\Uhhhhhhhh`.
fn ascii_only(text: &str) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        let n = u32::from(c);
        let _ = match n {
            0..=0x7f => {
                out.push(c);
                Ok(())
            }
            0x80..=0xff => write!(out, "\\x{n:02x}"),
            0x100..=0xffff => write!(out, "\\u{n:04x}"),
            _ => write!(out, "\\U{n:08x}"),
        };
    }
    out
}

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];
const DAYS: [&str; 7] = [
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
    "Sunday",
];

/// A date or a date with a time, read from the text the library keeps it as.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Moment {
    pub year: i64,
    pub month: i64,
    pub day: i64,
    /// Microseconds since midnight; `None` is a date alone.
    pub time: Option<i64>,
    /// Seconds ahead of UTC, for a time that says so.
    pub offset: Option<i64>,
}

impl Moment {
    /// `2026-03-01`, `2026-03-01 10:30`, `2026-03-01T10:30:00.123456+03:00`, `..Z`.
    pub(crate) fn read(s: &str) -> Result<Moment, LangError> {
        let bad = || err(format!("ValueError: Invalid isoformat string: '{s}'"));
        let b = s.as_bytes();
        let two = |at: usize| -> Option<i64> {
            let d = b.get(at..at + 2)?;
            d.iter()
                .all(u8::is_ascii_digit)
                .then(|| i64::from(d[0] - b'0') * 10 + i64::from(d[1] - b'0'))
        };
        let read = || -> Option<Moment> {
            let mut m = Moment {
                year: two(0)? * 100 + two(2)?,
                month: two(5)?,
                day: two(8)?,
                ..Moment::default()
            };
            if b[4] != b'-' || b[7] != b'-' {
                return None;
            }
            if b.len() == 10 {
                return Some(m);
            }
            if !matches!(b[10], b' ' | b'T') {
                return None;
            }
            let (h, min) = (two(11)?, if b.len() > 13 { two(14)? } else { 0 });
            let mut at = if b.len() > 13 { 16 } else { 13 };
            let (mut sec, mut us) = (0, 0);
            if b.get(at) == Some(&b':') {
                sec = two(at + 1)?;
                at += 3;
            }
            if b.get(at) == Some(&b'.') {
                at += 1;
                let mut unit = 100_000;
                while b.get(at).is_some_and(u8::is_ascii_digit) {
                    us += i64::from(b[at] - b'0') * unit;
                    unit /= 10;
                    at += 1;
                }
            }
            if h > 23 || min > 59 || sec > 59 {
                return None;
            }
            m.time = Some(((h * 60 + min) * 60 + sec) * 1_000_000 + us);
            match b.get(at) {
                None => {}
                Some(b'Z') if at + 1 == b.len() => m.offset = Some(0),
                Some(sign @ (b'+' | b'-')) => {
                    let far = two(at + 1)? * 3600
                        + if b.get(at + 3) == Some(&b':') {
                            two(at + 4)?
                        } else {
                            two(at + 3).unwrap_or(0)
                        } * 60;
                    m.offset = Some(if *sign == b'-' { -far } else { far });
                }
                _ => return None,
            }
            Some(m)
        };
        if b.len() < 10 {
            return Err(bad());
        }
        let m = read().ok_or_else(bad)?;
        crate::pysys::check_date(m.year, m.month, m.day)?;
        Ok(m)
    }

    pub(crate) fn days(&self) -> i64 {
        crate::pysys::days_from_civil(self.year, self.month, self.day)
    }

    pub(crate) fn at(
        days: i64,
        time: Option<i64>,
        offset: Option<i64>,
    ) -> Result<Moment, LangError> {
        let (year, month, day) = crate::pysys::civil_from_days(days);
        if !(1..=9999).contains(&year) {
            return Err(err("OverflowError: date value out of range"));
        }
        Ok(Moment {
            year,
            month,
            day,
            time,
            offset,
        })
    }

    fn clock(&self) -> (i64, i64, i64, i64) {
        let us = self.time.unwrap_or(0);
        let s = us / 1_000_000;
        (s / 3600, s / 60 % 60, s % 60, us % 1_000_000)
    }

    /// The text the library keeps, which is what Python's `str` gives.
    pub(crate) fn text(&self) -> String {
        let mut out = format!("{:04}-{:02}-{:02}", self.year, self.month, self.day);
        if self.time.is_some() {
            let (h, m, s, us) = self.clock();
            out.push_str(&format!(" {h:02}:{m:02}:{s:02}"));
            if us > 0 {
                out.push_str(&format!(".{us:06}"));
            }
            if let Some(far) = self.offset {
                out.push_str(&offset_text(far, ":"));
            }
        }
        out
    }
}

fn offset_text(far: i64, between: &str) -> String {
    let sign = if far < 0 { '-' } else { '+' };
    let far = far.abs();
    format!("{sign}{:02}{between}{:02}", far / 3600, far / 60 % 60)
}

pub(crate) fn strftime(text: &str, format: &str) -> Result<String, LangError> {
    let m = Moment::read(text)?;
    let (hour, minute, second, us) = m.clock();
    let weekday = (m.days() + 3).rem_euclid(7);
    let of_year = m.days() - crate::pysys::days_from_civil(m.year, 1, 1) + 1;
    let month = MONTHS[(m.month - 1) as usize];
    let day = DAYS[weekday as usize];
    let mut out = String::new();
    let mut c = format.chars();
    while let Some(ch) = c.next() {
        if ch != '%' {
            out.push(ch);
            continue;
        }
        let Some(code) = c.next() else {
            out.push('%');
            break;
        };
        // `%-d`: without the zero in front.
        let (code, bare) = if code == '-' {
            (c.next().unwrap_or('-'), true)
        } else {
            (code, false)
        };
        let twelve = if hour % 12 == 0 { 12 } else { hour % 12 };
        let mut two = |n: i64| {
            out.push_str(&if bare {
                n.to_string()
            } else {
                format!("{n:02}")
            })
        };
        match code {
            'd' => two(m.day),
            'm' => two(m.month),
            'y' => two(m.year % 100),
            'H' => two(hour),
            'I' => two(twelve),
            'M' => two(minute),
            'S' => two(second),
            'Y' => out.push_str(&m.year.to_string()),
            'G' | 'V' => {
                let (y, w, _) = iso_week(&m);
                if code == 'G' {
                    out.push_str(&y.to_string());
                } else {
                    two(w);
                }
            }
            'U' => two((of_year + 6 - (weekday + 1) % 7) / 7),
            'W' => two((of_year + 6 - weekday) / 7),
            'j' => out.push_str(&if bare {
                of_year.to_string()
            } else {
                format!("{of_year:03}")
            }),
            'f' => out.push_str(&format!("{us:06}")),
            'p' => out.push_str(if hour < 12 { "AM" } else { "PM" }),
            'B' => out.push_str(month),
            'b' | 'h' => out.push_str(&month[..3]),
            'A' => out.push_str(day),
            'a' => out.push_str(&day[..3]),
            'w' => out.push_str(&((weekday + 1) % 7).to_string()),
            'u' => out.push_str(&(weekday + 1).to_string()),
            'z' => out.push_str(&m.offset.map(|f| offset_text(f, "")).unwrap_or_default()),
            'Z' => out.push_str(&match m.offset {
                None => String::new(),
                Some(0) => "UTC".to_string(),
                Some(f) => format!("UTC{}", offset_text(f, ":")),
            }),
            'F' => out.push_str(&strftime(text, "%Y-%m-%d")?),
            'T' | 'X' => out.push_str(&strftime(text, "%H:%M:%S")?),
            'D' | 'x' => out.push_str(&strftime(text, "%m/%d/%y")?),
            'R' => out.push_str(&strftime(text, "%H:%M")?),
            'c' => {
                out.push_str(&strftime(text, "%a %b ")?);
                out.push_str(&format!("{:2} ", m.day));
                out.push_str(&strftime(text, "%H:%M:%S %Y")?);
            }
            's' => {
                let seconds = m.days() * 86_400 + m.time.unwrap_or(0) / 1_000_000;
                let far = m
                    .offset
                    .unwrap_or_else(|| crate::pysys::local_offset(seconds));
                out.push_str(&(seconds - far).to_string());
            }
            'n' => out.push('\n'),
            't' => out.push('\t'),
            '%' => out.push('%'),
            other => {
                return Err(err(format!(
                    "ValueError: the date format `%{other}` is not there"
                )))
            }
        }
    }
    Ok(out)
}

/// The year, the week and the weekday (1 is Monday) of the ISO calendar.
pub(crate) fn iso_week(m: &Moment) -> (i64, i64, i64) {
    let days = m.days();
    let weekday = (days + 3).rem_euclid(7);
    // The Thursday of the week says which year it belongs to.
    let thursday = days - weekday + 3;
    let (year, _, _) = crate::pysys::civil_from_days(thursday);
    let first = crate::pysys::days_from_civil(year, 1, 1);
    (year, (thursday - first) / 7 + 1, weekday + 1)
}

pub(crate) fn strptime(text: &str, format: &str) -> Result<String, LangError> {
    let bad = || {
        err(format!(
            "ValueError: time data '{text}' does not match format '{format}'"
        ))
    };
    // The formats that stand for several.
    let whole = format
        .replace("%T", "%H:%M:%S")
        .replace("%F", "%Y-%m-%d")
        .replace("%R", "%H:%M")
        .replace("%D", "%m/%d/%y");
    let s: Vec<char> = text.chars().collect();
    let mut i = 0;
    let mut m = Moment {
        year: 1900,
        month: 1,
        day: 1,
        ..Moment::default()
    };
    let (mut hour, mut minute, mut second, mut us) = (0, 0, 0, 0);
    let mut twelve: Option<bool> = None;
    let mut of_year = None;
    let digits = |i: &mut usize, most: usize| -> Option<i64> {
        let start = *i;
        while *i < s.len() && *i - start < most && s[*i].is_ascii_digit() {
            *i += 1;
        }
        s[start..*i].iter().collect::<String>().parse().ok()
    };
    let word = |i: &mut usize, words: &[&str], short: bool| -> Option<i64> {
        let rest: String = s[*i..].iter().collect::<String>().to_lowercase();
        for (k, w) in words.iter().enumerate() {
            let w = if short { &w[..3] } else { w }.to_lowercase();
            if rest.starts_with(&w) {
                *i += w.chars().count();
                return Some(k as i64 + 1);
            }
        }
        None
    };
    let mut c = whole.chars();
    while let Some(ch) = c.next() {
        if ch.is_whitespace() {
            while i < s.len() && s[i].is_whitespace() {
                i += 1;
            }
            continue;
        }
        if ch != '%' {
            if s.get(i) != Some(&ch) {
                return Err(bad());
            }
            i += 1;
            continue;
        }
        let code = c.next().ok_or_else(bad)?;
        let in_range = |n: Option<i64>, low: i64, high: i64| {
            n.filter(|n| (low..=high).contains(n)).ok_or_else(bad)
        };
        match code {
            'Y' => {
                let start = i;
                m.year = digits(&mut i, 4).ok_or_else(bad)?;
                if i - start != 4 {
                    return Err(bad());
                }
            }
            'y' => {
                let y = digits(&mut i, 2).ok_or_else(bad)?;
                m.year = if y < 69 { 2000 + y } else { 1900 + y };
            }
            'm' => m.month = in_range(digits(&mut i, 2), 1, 12)?,
            'd' => m.day = in_range(digits(&mut i, 2), 1, 31)?,
            'H' => hour = in_range(digits(&mut i, 2), 0, 23)?,
            'I' => {
                hour = in_range(digits(&mut i, 2), 1, 12)?;
                twelve = twelve.or(Some(false));
            }
            'M' => minute = in_range(digits(&mut i, 2), 0, 59)?,
            'S' => second = in_range(digits(&mut i, 2), 0, 59)?,
            'j' => of_year = Some(in_range(digits(&mut i, 3), 1, 366)?),
            'f' => {
                let start = i;
                let n = digits(&mut i, 6).ok_or_else(bad)?;
                us = n * 10i64.pow(6 - (i - start) as u32);
            }
            'p' => {
                twelve = Some(
                    word(&mut i, &["am ", "pm "].map(|w| &w[..2]), false).ok_or_else(bad)? == 2,
                )
            }
            'B' => m.month = word(&mut i, &MONTHS, false).ok_or_else(bad)?,
            'b' | 'h' => m.month = word(&mut i, &MONTHS, true).ok_or_else(bad)?,
            'A' => {
                word(&mut i, &DAYS, false).ok_or_else(bad)?;
            }
            'a' => {
                word(&mut i, &DAYS, true).ok_or_else(bad)?;
            }
            'z' => {
                if s.get(i) == Some(&'Z') {
                    i += 1;
                    m.offset = Some(0);
                } else {
                    let sign = match s.get(i) {
                        Some('+') => 1,
                        Some('-') => -1,
                        _ => return Err(bad()),
                    };
                    i += 1;
                    let h = digits(&mut i, 2).ok_or_else(bad)?;
                    if s.get(i) == Some(&':') {
                        i += 1;
                    }
                    let min = digits(&mut i, 2).ok_or_else(bad)?;
                    m.offset = Some(sign * (h * 3600 + min * 60));
                }
            }
            '%' => {
                if s.get(i) != Some(&'%') {
                    return Err(bad());
                }
                i += 1;
            }
            other => {
                return Err(err(format!(
                    "ValueError: the date format `%{other}` is not there"
                )))
            }
        }
    }
    if i != s.len() {
        let rest: String = s[i..].iter().collect();
        return Err(err(format!("ValueError: unconverted data remains: {rest}")));
    }
    if let Some(after_noon) = twelve {
        hour = hour % 12 + if after_noon { 12 } else { 0 };
    }
    m.time = Some(((hour * 60 + minute) * 60 + second) * 1_000_000 + us);
    if let Some(n) = of_year {
        m = Moment::at(
            crate::pysys::days_from_civil(m.year, 1, 1) + n - 1,
            m.time,
            m.offset,
        )?;
    }
    crate::pysys::check_date(m.year, m.month, m.day)?;
    Ok(m.text())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f(v: Value, spec: &str) -> String {
        format(&v, spec).unwrap_or_else(|e| e.to_string())
    }

    #[test]
    fn numbers_as_python_formats_them() {
        for (v, spec, want) in [
            (Value::Int(1_234_567), ",", "1,234,567"),
            (Value::Int(-1234), "_d", "-1_234"),
            (Value::Int(1234), "010,", "00,001,234"),
            (Value::Int(5), "+d", "+5"),
            (Value::Int(255), "#x", "0xff"),
            (Value::Int(255), "08b", "11111111"),
            (Value::Float(1234.5), ",.2f", "1,234.50"),
            (Value::Float(0.256), ".1%", "25.6%"),
            (Value::Float(1500.0), ".2e", "1.50e+03"),
            (Value::Float(0.0001), "g", "0.0001"),
            (Value::Float(1e20), "g", "1e+20"),
            (Value::Float(-2.5), ">8.1f", "    -2.5"),
            (Value::Float(-2.5), "08.1f", "-00002.5"),
        ] {
            assert_eq!(f(v, spec), want, "{spec}");
        }
    }

    #[test]
    fn dates_are_written_and_read() {
        let t = "2026-03-01 09:05:07";
        assert_eq!(
            strftime(t, "%d %b %Y %-I:%M %p %a %j W%V").unwrap(),
            "01 Mar 2026 9:05 AM Sun 060 W09"
        );
        assert_eq!(
            strptime("01/03/26 9PM", "%d/%m/%y %I%p").unwrap(),
            "2026-03-01 21:00:00"
        );
        assert!(strptime("2026-02-30", "%Y-%m-%d").is_err());
        assert_eq!(
            Moment::read("2026-03-01T10:00:00.5+03:00").unwrap().text(),
            "2026-03-01 10:00:00.500000+03:00"
        );
    }
}
