//! What the library of a Python-style program (`pylib.py`, docs/DESIGN_V64.md) cannot say in
//! the language itself: the file system, other programs, the environment, the clock, digests,
//! CSV fields and Python's random numbers.
//!
//! Two internal functions, each with the name of an operation and a list of its arguments:
//! [`SYS_FN`] reaches outside the program and needs file access (a tool run, the gateway,
//! `--sandbox` and the browser refuse all of it); [`LIB_FN`] works on values alone, but for
//! the clock and the random numbers.

use crate::pyfmt::Moment;
use crate::{LangError, Value};
use std::cell::RefCell;

pub(crate) const SYS_FN: &str = "__py_sys";
pub(crate) const LIB_FN: &str = "__py_lib";

fn err(msg: impl Into<String>) -> LangError {
    LangError::RuntimeError(msg.into())
}

fn string(s: impl AsRef<str>) -> Value {
    Value::Str(crate::Text::from(s.as_ref()))
}

fn at(args: &[Value], i: usize) -> &Value {
    args.get(i).unwrap_or(&Value::Unit)
}

fn text<'a>(args: &'a [Value], i: usize, what: &str) -> Result<&'a str, LangError> {
    match at(args, i) {
        Value::Str(s) => Ok(s),
        Value::Secret(_) => Err(LangError::SecretLeak(format!(
            "Cannot pass secret value to `{what}`"
        ))),
        other => Err(err(format!(
            "TypeError: `{what}` needs a text, found {}",
            crate::stdlib::type_name(other)
        ))),
    }
}

/// The bytes of an argument: those of a text, or bytes themselves.
fn raw<'a>(
    args: &'a [Value],
    i: usize,
    what: &str,
) -> Result<std::borrow::Cow<'a, [u8]>, LangError> {
    match crate::pybytes::of(at(args, i)) {
        Some(data) => Ok(data.into()),
        None => Ok(text(args, i, what)?.as_bytes().into()),
    }
}

/// [`raw`], where Python takes bytes and no text.
fn only_bytes<'a>(
    args: &'a [Value],
    i: usize,
    what: &str,
    fault: &str,
) -> Result<std::borrow::Cow<'a, [u8]>, LangError> {
    if matches!(at(args, i), Value::Str(s) if !s.is_empty()) && crate::dict::python_rules_running()
    {
        return Err(err(format!("TypeError: {fault}")));
    }
    raw(args, i, what)
}

/// Bytes by Python's rules; the text they hold in a program of Ahsare's.
fn bytes_or_text(data: Vec<u8>) -> Result<Value, LangError> {
    if crate::dict::python_rules_running() {
        return Ok(crate::pybytes::value(&data));
    }
    String::from_utf8(data).map(string).map_err(|_| {
        err("ValueError: the decoded bytes are not UTF-8 text; an Ahsare text holds UTF-8")
    })
}

fn int(args: &[Value], i: usize, what: &str) -> Result<i64, LangError> {
    match at(args, i) {
        Value::Int(n) => Ok(*n),
        Value::Bool(b) => Ok(i64::from(*b)),
        other => Err(err(format!(
            "TypeError: `{what}` needs a whole number, found {}",
            crate::stdlib::type_name(other)
        ))),
    }
}

fn float(args: &[Value], i: usize, what: &str) -> Result<f64, LangError> {
    match at(args, i) {
        Value::Int(n) => Ok(*n as f64),
        Value::Float(x) => Ok(*x),
        other => Err(err(format!(
            "TypeError: `{what}` needs a number, found {}",
            crate::stdlib::type_name(other)
        ))),
    }
}

fn flag(args: &[Value], i: usize) -> bool {
    matches!(at(args, i), Value::Bool(true))
}

/// Every order of `r` of the items of `pool`, as tuples, in the order Python gives them:
/// a row of positions and a count per place, one swap or one turn of a tail per order.
fn permutations(pool: &[Value], r: usize) -> Result<Vec<Value>, LangError> {
    let n = pool.len();
    if r > n {
        return Ok(Vec::new());
    }
    let tuple = |at: &[usize]| {
        Value::List(
            crate::value::List::new(at[..r].iter().map(|&i| pool[i].clone()).collect())
                .into_tuple(true),
        )
    };
    let mut at: Vec<usize> = (0..n).collect();
    let mut cycles: Vec<usize> = (0..r).map(|i| n - i).collect();
    let mut out = vec![tuple(&at)];
    if n == 0 {
        return Ok(out);
    }
    'next: loop {
        for i in (0..r).rev() {
            cycles[i] -= 1;
            if cycles[i] == 0 {
                at[i..].rotate_left(1);
                cycles[i] = n - i;
            } else {
                let j = n - cycles[i];
                at.swap(i, j);
                if out.len() >= crate::stdlib::MAX_BUILT_LEN {
                    return Err(err(format!(
                        "List would exceed {} elements",
                        crate::stdlib::MAX_BUILT_LEN
                    )));
                }
                out.push(tuple(&at));
                continue 'next;
            }
        }
        return Ok(out);
    }
}

/// Every choice of `r` of the items of `pool`, as tuples, in the order Python gives them.
fn combinations(pool: &[Value], r: usize) -> Result<Vec<Value>, LangError> {
    let n = pool.len();
    if r > n {
        return Ok(Vec::new());
    }
    let tuple = |at: &[usize]| {
        Value::List(
            crate::value::List::new(at.iter().map(|&i| pool[i].clone()).collect())
                .into_tuple(true),
        )
    };
    let mut at: Vec<usize> = (0..r).collect();
    let mut out = vec![tuple(&at)];
    loop {
        let Some(i) = (0..r).rev().find(|&i| at[i] != i + n - r) else {
            return Ok(out);
        };
        at[i] += 1;
        for j in i + 1..r {
            at[j] = at[j - 1] + 1;
        }
        if out.len() >= crate::stdlib::MAX_BUILT_LEN {
            return Err(err(format!(
                "List would exceed {} elements",
                crate::stdlib::MAX_BUILT_LEN
            )));
        }
        out.push(tuple(&at));
    }
}

fn items(v: &Value) -> Vec<Value> {
    match v {
        Value::List(xs) => xs.to_vec(),
        _ => Vec::new(),
    }
}

/// The operation and its arguments of a call of one of the two functions.
fn parts(args: &[Value]) -> Result<(&str, Vec<Value>), LangError> {
    match args {
        [Value::Str(op), list] => Ok((op, items(list))),
        _ => Err(err("internal: a library call without an operation")),
    }
}

#[cold]
#[inline(never)]
pub(crate) fn call(name: &str, args: &[Value]) -> Result<Value, LangError> {
    if args.iter().any(Value::contains_secret) {
        return Err(LangError::SecretLeak(
            "Cannot pass a secret value to a library function".into(),
        ));
    }
    let (op, args) = parts(args)?;
    if name == LIB_FN {
        return pure(op, &args);
    }
    let shown = match args.first() {
        Some(Value::Str(s)) => s.to_string(),
        _ => op.to_string(),
    };
    crate::tools::files_allowed(op, &shown)?;
    #[cfg(target_arch = "wasm32")]
    return Err(err(format!("`{op}`: the browser has no files or programs")));
    #[cfg(not(target_arch = "wasm32"))]
    {
        use crate::tape::Ask;
        let kind = match op {
            "listdir" | "split_dir" | "exists" | "isfile" | "isdir" | "islink" | "stat"
            | "lstat" | "readlink" | "read" | "read_b" | "digest" => Ask::Look,
            "run" => Ask::Command,
            "chdir" => Ask::Stand,
            "mark" | "release" | "rollback" | "mkdtemp" | "mkstemp" => {
                crate::tape::stop();
                return outside::call(op, &args);
            }
            // Told anew each time: another answer shows in what the program asks next.
            "getcwd" | "abspath" | "realpath" | "home" | "environ" | "which" | "tempdir" => {
                return outside::call(op, &args)
            }
            _ => Ask::Change,
        };
        crate::tape::around(kind, op, &args, || outside::call(op, &args))
    }
}

/// Does a change of the disk that was given back once more (`tape.rs`).
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn again(op: &str, args: &[Value]) -> Result<Value, LangError> {
    let (path, bytes) = (text(args, 0, op)?, || raw(args, 1, op));
    let io = |r: std::io::Result<()>| r.map(|()| Value::Unit).map_err(|e| err(e.to_string()));
    match op {
        "append" => io(crate::disk::append(std::path::Path::new(path), &bytes()?)),
        "file_write" => io(crate::disk::write(std::path::Path::new(path), &bytes()?)),
        _ => outside::call(op, args),
    }
}

/// [`crate::tape::around`] for what the clock and the keyboard say.
pub(crate) fn told(
    op: &str,
    args: &[Value],
    ask: impl FnOnce() -> Result<Value, LangError>,
) -> Result<Value, LangError> {
    #[cfg(not(target_arch = "wasm32"))]
    return crate::tape::around(crate::tape::Ask::Told, op, args, ask);
    #[cfg(target_arch = "wasm32")]
    {
        let _ = (op, args);
        ask()
    }
}

fn pure(op: &str, args: &[Value]) -> Result<Value, LangError> {
    match op {
        // `__file__`: the program, as a whole path.
        "program" => match crate::pyrt::program_path() {
            Some(p) => Ok(string(p)),
            None => Err(err("NameError: name '__file__' is not defined")),
        },
        "digest" => digest(
            text(args, 0, "hashlib")?,
            &only_bytes(args, 1, "hashlib", "Strings must be encoded before hashing")?,
        ),
        // `md5(s.encode()).hexdigest()` and `b64encode(s.encode()).decode()`: from the text
        // to the text, in built programs too.
        "digest_text" => digest(
            text(args, 0, "hashlib")?,
            text(args, 1, "encode")?.as_bytes(),
        ),
        "b64text" | "b64urltext" => {
            use base64::Engine;
            let data = text(args, 0, "encode")?;
            Ok(string(if op == "b64urltext" {
                base64::engine::general_purpose::URL_SAFE.encode(data)
            } else {
                base64::engine::general_purpose::STANDARD.encode(data)
            }))
        }
        "b64encode" | "b64url" => {
            use base64::Engine;
            let data = only_bytes(
                args,
                0,
                "base64",
                "a bytes-like object is required, not 'str'",
            )?;
            let shown = if op == "b64url" {
                base64::engine::general_purpose::URL_SAFE.encode(data)
            } else {
                base64::engine::general_purpose::STANDARD.encode(data)
            };
            bytes_or_text(shown.into_bytes())
        }
        "b64decode" | "b64urldecode" => {
            use base64::Engine;
            let data = raw(args, 0, "base64")?;
            let data = data.trim_ascii();
            let bytes = if op == "b64urldecode" {
                base64::engine::general_purpose::URL_SAFE.decode(data)
            } else {
                base64::engine::general_purpose::STANDARD.decode(data)
            }
            .map_err(|e| err(format!("ValueError: not base64: {e}")))?;
            bytes_or_text(bytes)
        }
        op if op.starts_with("b_") => crate::pybytes::library(op, args),
        "casefold" => Ok(string(casefold(text(args, 0, "casefold")?))),
        "utf8len" => Ok(Value::Int(match at(args, 0) {
            Value::Str(s) => s.len() as i64,
            Value::List(xs) => xs.len() as i64,
            _ => return Err(err("TypeError: `len` of bytes needs a text")),
        })),
        "csv_parse" => csv_parse(
            text(args, 0, "csv.reader")?,
            text(args, 1, "csv.reader")?,
            text(args, 2, "csv.reader")?,
        ),
        "csv_line" => csv_line(&args[0], text(args, 1, "csv.writer")?, int(args, 2, "csv")?),
        "fnmatch" => {
            let name: Vec<char> = text(args, 0, "fnmatch")?.chars().collect();
            let pattern: Vec<char> = text(args, 1, "fnmatch")?.chars().collect();
            Ok(Value::Bool(wildcard(&name, &pattern)))
        }
        "quote" => {
            let safe = text(args, 1, "quote")?;
            let mut out = String::new();
            for b in text(args, 0, "quote")?.bytes() {
                let c = b as char;
                if c.is_ascii_alphanumeric() || "_.-~".contains(c) || safe.contains(c) && b < 128 {
                    out.push(c);
                } else {
                    out.push_str(&format!("%{b:02X}"));
                }
            }
            Ok(string(out))
        }
        "unquote" => {
            let s = text(args, 0, "unquote")?.as_bytes();
            let mut out = Vec::with_capacity(s.len());
            let hex = |b: u8| (b as char).to_digit(16);
            let mut i = 0;
            while i < s.len() {
                let two = (s.get(i + 1).copied(), s.get(i + 2).copied());
                if let (b'%', (Some(a), Some(b))) = (s[i], two) {
                    if let (Some(a), Some(b)) = (hex(a), hex(b)) {
                        out.push((a * 16 + b) as u8);
                        i += 3;
                        continue;
                    }
                }
                out.push(s[i]);
                i += 1;
            }
            Ok(string(String::from_utf8_lossy(&out)))
        }
        "json" => {
            let indent = match at(args, 1) {
                Value::Int(n) => Some(" ".repeat((*n).clamp(0, 64) as usize)),
                Value::Str(s) => Some(s.to_string()),
                _ => None,
            };
            let (between, after_key) = match at(args, 4) {
                Value::List(two) if two.len() == 2 => {
                    let two = items(at(args, 4));
                    (
                        text(&two, 0, "json.dumps")?.to_string(),
                        text(&two, 1, "json.dumps")?.to_string(),
                    )
                }
                _ if indent.is_some() => (",".to_string(), ": ".to_string()),
                _ => (", ".to_string(), ": ".to_string()),
            };
            let style = JsonStyle {
                indent,
                sort: flag(args, 2),
                ascii: !matches!(at(args, 3), Value::Bool(false)),
                between,
                after_key,
            };
            let mut out = String::new();
            style.write(at(args, 0), 0, &mut out)?;
            Ok(string(out))
        }
        "fmt" => crate::pyfmt::format(at(args, 0), text(args, 1, "format")?).map(string),
        "percent" => crate::pyfmt::percent(text(args, 0, "%")?, at(args, 1)).map(string),
        "strftime" => {
            crate::pyfmt::strftime(text(args, 0, "strftime")?, text(args, 1, "strftime")?)
                .map(string)
        }
        "strptime" => {
            crate::pyfmt::strptime(text(args, 0, "strptime")?, text(args, 1, "strptime")?)
                .map(string)
        }
        // `[days since 1970, microseconds of the day, seconds ahead of UTC, parts..]`.
        "moment" => {
            let m = Moment::read(text(args, 0, "datetime")?)?;
            let or_none = |n: Option<i64>| n.map(Value::Int).unwrap_or(Value::Unit);
            Ok(Value::list(vec![
                Value::Int(m.days()),
                or_none(m.time),
                or_none(m.offset),
                Value::Int(m.year),
                Value::Int(m.month),
                Value::Int(m.day),
            ]))
        }
        "moment_text" => {
            let some = |i: usize| match at(args, i) {
                Value::Int(n) => Some(*n),
                _ => None,
            };
            Moment::at(int(args, 0, "date")?, some(1), some(2)).map(|m| string(m.text()))
        }
        "days" => {
            let (y, m, d) = (
                int(args, 0, "date")?,
                int(args, 1, "date")?,
                int(args, 2, "date")?,
            );
            check_date(y, m, d)?;
            Ok(Value::Int(days_from_civil(y, m, d)))
        }
        "isocalendar" => {
            let (y, w, d) = crate::pyfmt::iso_week(&Moment::read(text(args, 0, "date")?)?);
            Ok(Value::list(vec![
                Value::Int(y),
                Value::Int(w),
                Value::Int(d),
            ]))
        }
        // What an error's `__init__` set on `self`, found again by the error's message.
        "keep" => {
            let message = text(args, 0, "raise")?.to_string();
            KEPT.with(|k| {
                let mut k = k.borrow_mut();
                k.retain(|(m, _)| *m != message);
                // The settings of `logging` and `decimal` stay for the whole run.
                if k.len() >= 64 {
                    if let Some(at) = k.iter().position(|(m, _)| !m.starts_with('#')) {
                        k.remove(at);
                    }
                }
                k.push((message, at(args, 1).clone()));
            });
            Ok(Value::Unit)
        }
        "kept" | "kept_or" => {
            let message = text(args, 0, "except")?;
            let field = text(args, 1, "except")?;
            let found = KEPT.with(|k| {
                k.borrow()
                    .iter()
                    .find(|(m, _)| m == message)
                    .and_then(|(_, fields)| match fields {
                        Value::Map(m) => m.get(field).cloned(),
                        _ => None,
                    })
            });
            match found {
                Some(v) => Ok(v),
                None if op == "kept_or" => Ok(args[0].clone()),
                // `except SystemExit as e: e.code`.
                None if field == "code" => Ok(match message.parse::<i64>() {
                    Ok(n) => Value::Int(n),
                    Err(_) if message.is_empty() => Value::Unit,
                    Err(_) => string(message),
                }),
                None => Err(err(format!(
                    "AttributeError: this error has no attribute '{field}'; its text is {message:?}"
                ))),
            }
        }
        // `hasattr(x, name)`, `getattr(x, name)`, `getattr(x, name, other)`; the last argument
        // holds the names of methods, which are no values here.
        "hasattr" | "getattr" => {
            let name = text(args, 1, op)?.to_string();
            let found = match at(args, 0) {
                Value::Model(r) => r.get(&name).cloned(),
                Value::Map(m) => m.get(name.as_str()).cloned(),
                // A number, a text, a list or `None`: a name Python's type of it does not
                // have is no attribute, so `hasattr` is false and `getattr` gives its
                // default (docs/DESIGN_V201.md).
                other => match builtin_has(other, &name) {
                    Some(false) => {
                        return match op {
                            "hasattr" => Ok(Value::Bool(false)),
                            _ if args.len() == 4 => Ok(args[2].clone()),
                            _ => Err(err(format!(
                                "AttributeError: '{}' object has no attribute '{name}'",
                                py_type(other)
                            ))),
                        };
                    }
                    Some(true) if op == "hasattr" => return Ok(Value::Bool(true)),
                    _ => {
                        return Err(err(format!(
                            "`{op}` reads the objects of the program's own classes, found {}",
                            crate::stdlib::type_name(other)
                        )))
                    }
                },
            };
            let method = items(at(args, args.len() - 1))
                .iter()
                .any(|m| matches!(m, Value::Str(s) if s.as_str() == name.as_str()));
            match found {
                Some(_) if op == "hasattr" => Ok(Value::Bool(true)),
                Some(v) => Ok(v),
                None if method => Err(err(format!(
                    "`{op}` with the name of a method, `{name}`, is not there: call the method by its name"
                ))),
                None if op == "hasattr" => Ok(Value::Bool(false)),
                None if args.len() == 4 => Ok(args[2].clone()),
                None => Err(err(format!(
                    "AttributeError: '{}' object has no attribute '{name}'",
                    match at(args, 0) {
                        Value::Model(r) => r.name(),
                        _ => "Namespace",
                    }
                ))),
            }
        }
        // `order("Item", ["name", "price"])`: the fields of a class as it declares them.
        "order" => {
            let names = items(at(args, 1))
                .iter()
                .filter_map(|v| match v {
                    Value::Str(s) => Some(s.to_string()),
                    _ => None,
                })
                .collect();
            let class = text(args, 0, "class")?.to_string();
            crate::value::tell_apart(&class, at(args, 2));
            ORDERS.with(|o| o.borrow_mut().insert(class, names));
            Ok(Value::Unit)
        }
        // `e.args`: what the error was raised with.
        "args_of" => {
            let message = text(args, 0, "args")?.to_string();
            let kept = KEPT.with(|k| {
                k.borrow()
                    .iter()
                    .rev()
                    .find(|(m, _)| m.ends_with(&format!(": {message}")) || *m == message)
                    .and_then(|(_, v)| match v {
                        Value::Map(m) => m.get("args").cloned(),
                        _ => None,
                    })
            });
            Ok(kept.unwrap_or_else(|| {
                // A `KeyError` is shown as the key is written: `'k'`, `5`.
                let key = matches!(at(args, 1), Value::Str(k) if &**k == "KeyError")
                    .then(|| key_written(&message))
                    .flatten();
                let all = if let Some(key) = key {
                    vec![key]
                } else if message.is_empty() {
                    Vec::new()
                } else {
                    vec![string(&message)]
                };
                Value::List(crate::value::List::new(all).into_tuple(true))
            }))
        }
        // A whole number that is the same for equal values; a number is its own.
        "hash" => Ok(Value::Int(match at(args, 0) {
            Value::Int(n) => *n,
            Value::Bool(b) => i64::from(*b),
            other => {
                let key = crate::map_keys::key_of(other)?;
                match crate::map_keys::value_of(&key) {
                    Value::Int(n) => n,
                    _ => {
                        let digest = blake3::hash(key.as_bytes());
                        let mut eight = [0u8; 8];
                        eight.copy_from_slice(&digest.as_bytes()[..8]);
                        i64::from_le_bytes(eight) >> 2
                    }
                }
            }
        })),
        "holds_record" => Ok(Value::Bool(holds_record(at(args, 0)))),
        // `itertools.permutations(pool, r)`: every order of `r` items, in Python's order.
        "perm" => {
            let pool = items(at(args, 0));
            let n = pool.len();
            let r = match at(args, 1) {
                Value::Unit => n as i64,
                _ => int(args, 1, "permutations")?,
            };
            if r < 0 {
                return Err(err("ValueError: r must be non-negative"));
            }
            Ok(Value::list(permutations(&pool, r as usize)?))
        }
        // `itertools.combinations(pool, r)`: every choice of `r` items, in Python's order.
        "comb" => {
            let pool = items(at(args, 0));
            let r = int(args, 1, "combinations")?;
            if r < 0 {
                return Err(err("ValueError: r must be non-negative"));
            }
            Ok(Value::list(combinations(&pool, r as usize)?))
        }
        "copy" => Ok(duplicate(at(args, 0))),
        "deepcopy" => Ok(duplicate_deep(at(args, 0), &mut Default::default())),
        "asdict" => as_dict(at(args, 0)),
        // `int("ff", 16)`.
        "int" => {
            let (s, base) = (text(args, 0, "int")?, int(args, 1, "int")?);
            let bad = || {
                err(format!(
                    "ValueError: invalid literal for int() with base {base}: '{s}'"
                ))
            };
            let t = s.trim().to_lowercase().replace('_', "");
            let (sign, t) = match t.strip_prefix('-') {
                Some(rest) => ("-", rest.to_string()),
                None => ("", t.strip_prefix('+').unwrap_or(&t).to_string()),
            };
            let lead = |p: &str| t.strip_prefix(p).map(str::to_string);
            let (base, digits) = match base {
                0 => lead("0x")
                    .map(|d| (16, d))
                    .or_else(|| lead("0b").map(|d| (2, d)))
                    .or_else(|| lead("0o").map(|d| (8, d)))
                    .unwrap_or((10, t.clone())),
                16 => (16, lead("0x").unwrap_or(t.clone())),
                2 => (2, lead("0b").unwrap_or(t.clone())),
                8 => (8, lead("0o").unwrap_or(t.clone())),
                b if (2..=36).contains(&b) => (b as u32, t.clone()),
                _ => return Err(err("ValueError: int() base must be >= 2 and <= 36, or 0")),
            };
            if digits.is_empty() || !digits.chars().all(|c| c.is_digit(base)) {
                return Err(bad());
            }
            i64::from_str_radix(&format!("{sign}{digits}"), base)
                .map(Value::Int)
                .or_else(|_| {
                    // Past 64 bits: a whole number of any size (docs/DESIGN_V89.md).
                    use crate::bigint::Big;
                    let b = Big::from_i64(i64::from(base));
                    let mut n = Big::from_i64(0);
                    for c in digits.chars() {
                        let d = c.to_digit(base).unwrap_or(0);
                        n = n.mul(&b).add(&Big::from_i64(i64::from(d)));
                    }
                    Ok(if sign == "-" { n.neg() } else { n }.into_value())
                })
        }
        "inf" => Ok(Value::Float(f64::INFINITY)),
        "nan" => Ok(Value::Float(f64::NAN)),
        "cpus" => Ok(Value::Int(
            std::thread::available_parallelism().map_or(1, |n| n.get() as i64),
        )),
        "now_us" => told(op, args, || Ok(Value::Int(now_us()))),
        "local_offset" => Ok(Value::Int(local_offset(int(args, 0, "datetime")?))),
        "sleep" => {
            let seconds = float(args, 0, "time.sleep")?;
            if seconds.is_nan() || seconds < 0.0 {
                return Err(err("ValueError: sleep length must be non-negative"));
            }
            told(op, args, || {
                #[cfg(not(target_arch = "wasm32"))]
                std::thread::sleep(std::time::Duration::from_secs_f64(seconds.min(1e9)));
                Ok(Value::Unit)
            })
        }
        "isabs" => {
            let p = text(args, 0, "os.path.isabs")?;
            let drive = cfg!(windows) && p.get(1..3).is_some_and(|d| d == ":/" || d == ":\\");
            Ok(Value::Bool(p.starts_with('/') || drive))
        }
        "platform" => Ok(string(if cfg!(target_os = "windows") {
            "win32"
        } else if cfg!(target_os = "macos") {
            "darwin"
        } else {
            "linux"
        })),
        _ if op.starts_with("rnd_") => random(op, args),
        _ => Err(err(format!(
            "internal: the library has no operation `{op}`"
        ))),
    }
}

/// The fields of a record in the order its class declares them.
pub(crate) fn fields_in_order(record: &crate::value::Record) -> Vec<(String, Value)> {
    let mut out: Vec<(String, Value)> = record
        .fields()
        .map(|(k, v)| (k.to_string(), v.clone()))
        .collect();
    ORDERS.with(|o| {
        if let Some(order) = o.borrow().get(record.name()) {
            out.sort_by_key(|(k, _)| order.iter().position(|n| n == k).unwrap_or(order.len()));
        }
    });
    out
}

fn holds_record(v: &Value) -> bool {
    fn within(v: &Value, depth: usize) -> bool {
        match v {
            _ if depth > 200 => false,
            Value::Model(_) => true,
            Value::List(xs) if xs.is_plain() => false,
            Value::List(xs) => xs.iter().any(|x| within(&x, depth + 1)),
            Value::Map(m) => m.iter().any(|(k, x)| {
                within(x, depth + 1)
                    || !crate::map_keys::is_plain(k)
                        && within(&crate::map_keys::value_of(k), depth + 1)
            }),
            _ => false,
        }
    }
    within(v, 0)
}

/// `copy.copy(v)`: a collection of its own with the items of `v`.
fn duplicate(v: &Value) -> Value {
    match v {
        // A tuple and a frozenset never change: Python's copy is the same object.
        Value::List(xs) if xs.is_tuple() => v.clone(),
        Value::Map(m) if m.kind() == crate::dict::Kind::Frozen => v.clone(),
        Value::List(xs) => {
            Value::List(crate::value::List::from_items(xs.items().clone()).shaped(xs.shape()))
        }
        Value::Map(m) => Value::map((**m).clone()),
        Value::Model(r) => Value::Model(r.duplicate()),
        other => other.clone(),
    }
}

/// A copy of `v` that shares nothing with it.
pub(crate) fn fresh(v: &Value) -> Value {
    duplicate_deep(v, &mut Default::default())
}

/// `copy.deepcopy(v)`: every collection inside is copied once, however many names it has,
/// so what pointed back to its parent points to the parent's copy.
/// What `copy.deepcopy` counts as one object: a list (a list of plain numbers too), a map
/// or a record.
fn object_at(v: &Value) -> Option<usize> {
    match v {
        Value::List(xs) => Some(xs.address()),
        other => crate::value::address(other),
    }
}

fn duplicate_deep(v: &Value, made: &mut std::collections::HashMap<usize, Value>) -> Value {
    let at = object_at(v);
    if let Some(have) = at.and_then(|a| made.get(&a)) {
        return have.clone();
    }
    if let Value::List(xs) = v {
        if xs.is_tuple() {
            // Python's rule: the same tuple when every item's copy is that item.
            let old = xs.to_vec();
            let new: Vec<Value> = old.iter().map(|x| duplicate_deep(x, made)).collect();
            let kept = old
                .iter()
                .zip(&new)
                .all(|(a, b)| object_at(a).is_none() || object_at(a) == object_at(b));
            let out = if kept {
                v.clone()
            } else {
                Value::List(crate::value::List::new(new).into_tuple(true))
            };
            if let Some(a) = at {
                made.insert(a, out.clone());
            }
            return out;
        }
    }
    let mut own = match v {
        // A frozenset's deep copy is a new one, as Python makes it.
        Value::Map(m) => Value::map((**m).clone()),
        other => duplicate(other),
    };
    if let Some(a) = at {
        made.insert(a, own.clone());
    }
    match &mut own {
        Value::List(xs) if !xs.is_plain() => {
            for k in 0..xs.len() {
                if let Some(x) = xs.get(k) {
                    let new = duplicate_deep(&x, made);
                    xs.items_mut().set(k, new);
                }
            }
        }
        Value::Map(m) => {
            let old: Vec<(crate::Text, Value)> =
                m.iter().map(|(k, x)| (k.clone(), x.clone())).collect();
            for (k, x) in old {
                let new = duplicate_deep(&x, made);
                crate::value::to_change(m).insert(k, new);
            }
        }
        Value::Model(r) => {
            for k in 0..r.values().len() {
                let new = duplicate_deep(&r.values()[k].clone(), made);
                r.values_mut()[k] = new;
            }
        }
        _ => {}
    }
    own
}

fn as_dict(v: &Value) -> Result<Value, LangError> {
    Ok(match v {
        Value::Model(r) => {
            let mut m = crate::dict::Dict::new();
            for (k, x) in fields_in_order(r) {
                m.insert(k, as_dict(&x)?);
            }
            Value::map(m)
        }
        Value::List(xs) => Value::list(xs.iter().map(|x| as_dict(&x)).collect::<Result<_, _>>()?),
        Value::Map(old) => {
            let mut m = crate::dict::Dict::new();
            for (k, x) in old.iter() {
                m.insert(k.clone(), as_dict(x)?);
            }
            Value::map(m)
        }
        other => other.clone(),
    })
}

/// The key a `KeyError` was raised with, from its text: a text in quotes or a whole number.
fn key_written(message: &str) -> Option<Value> {
    if let Ok(n) = message.parse::<i64>() {
        return Some(Value::Int(n));
    }
    let quote = message.chars().next().filter(|c| matches!(c, '\'' | '"'))?;
    let inner = message.strip_prefix(quote)?.strip_suffix(quote)?;
    let mut out = String::new();
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        if c == quote {
            return None;
        }
        if c != '\\' {
            out.push(c);
            continue;
        }
        out.push(match chars.next()? {
            'n' => '\n',
            't' => '\t',
            'r' => '\r',
            'x' => {
                let two: String = chars.by_ref().take(2).collect();
                char::from(u8::from_str_radix(&two, 16).ok()?)
            }
            c => c,
        });
    }
    Some(string(out))
}

/// `s.casefold()`: Unicode's full folding, which is the small form of the large form but for
/// a few letters.
fn casefold(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            'A'..='Z' => out.push(c.to_ascii_lowercase()),
            '\0'..='\x7f' | '\u{131}' => out.push(c),
            '\u{1e9e}' => out.push_str("ss"),
            // Cherokee folds to its large letters.
            '\u{13a0}'..='\u{13f5}' => out.push(c),
            '\u{13f8}'..='\u{13fd}' | '\u{ab70}'..='\u{abbf}' => out.extend(c.to_uppercase()),
            c => out.extend(c.to_uppercase().flat_map(char::to_lowercase)),
        }
    }
    out
}

fn digest(kind: &str, b: &[u8]) -> Result<Value, LangError> {
    use sha2::Digest;
    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }
    Ok(string(match kind {
        "md5" => hex(&md5::Md5::digest(b)),
        "sha1" => hex(&sha1::Sha1::digest(b)),
        "sha224" => hex(&sha2::Sha224::digest(b)),
        "sha256" => hex(&sha2::Sha256::digest(b)),
        "sha384" => hex(&sha2::Sha384::digest(b)),
        "sha512" => hex(&sha2::Sha512::digest(b)),
        _ => {
            return Err(err(format!(
                "ValueError: unsupported hash type {kind}: md5, sha1, sha224, sha256, sha384 and sha512 are there"
            )))
        }
    }))
}

struct JsonStyle {
    indent: Option<String>,
    sort: bool,
    ascii: bool,
    between: String,
    after_key: String,
}

impl JsonStyle {
    fn line(&self, depth: usize, out: &mut String) {
        if let Some(step) = &self.indent {
            out.push('\n');
            for _ in 0..depth {
                out.push_str(step);
            }
        }
    }

    fn quote(&self, s: &str, out: &mut String) {
        if self.ascii {
            return crate::pyrt::json_quote(s, out);
        }
        out.push('"');
        for c in s.chars() {
            if (c as u32) < 0x20 || c == '"' || c == '\\' {
                let mut one = String::new();
                crate::pyrt::json_quote(&c.to_string(), &mut one);
                out.push_str(&one[1..one.len() - 1]);
            } else {
                out.push(c);
            }
        }
        out.push('"');
    }

    fn write(&self, v: &Value, depth: usize, out: &mut String) -> Result<(), LangError> {
        match v {
            Value::List(_) | Value::Map(_) => {
                crate::pyrt::once(v, || self.write_value(v, depth, out))
            }
            _ => self.write_value(v, depth, out),
        }
    }

    fn write_value(&self, v: &Value, depth: usize, out: &mut String) -> Result<(), LangError> {
        match v {
            Value::Str(s) => self.quote(s, out),
            Value::List(xs) if !xs.is_empty() => {
                out.push('[');
                for (i, x) in xs.iter().enumerate() {
                    if i > 0 {
                        out.push_str(&self.between);
                    }
                    self.line(depth + 1, out);
                    self.write(&x, depth + 1, out)?;
                }
                self.line(depth, out);
                out.push(']');
            }
            Value::Map(m) if !m.is_empty() => {
                let mut pairs: Vec<(String, &Value)> = m
                    .iter()
                    .map(|(k, x)| (crate::pyrt::json_key(k), x))
                    .collect();
                if self.sort {
                    pairs.sort_by(|a, b| a.0.cmp(&b.0));
                }
                out.push('{');
                for (i, (k, x)) in pairs.into_iter().enumerate() {
                    if i > 0 {
                        out.push_str(&self.between);
                    }
                    self.line(depth + 1, out);
                    self.quote(&k, out);
                    out.push_str(&self.after_key);
                    self.write(x, depth + 1, out)?;
                }
                self.line(depth, out);
                out.push('}');
            }
            other => crate::pyrt::python_json_value(other, out)?,
        }
        Ok(())
    }
}

/// The rows of a CSV text as Python's `csv.reader` gives them: quoted fields may hold the
/// separator, doubled quotes and line ends; an empty line is an empty row.
fn csv_parse(src: &str, delimiter: &str, quote: &str) -> Result<Value, LangError> {
    let one = |s: &str, what: &str| {
        let mut cs = s.chars();
        match (cs.next(), cs.next()) {
            (Some(c), None) => Ok(c),
            _ => Err(err(format!(
                "TypeError: \"{what}\" must be a 1-character string"
            ))),
        }
    };
    let (delimiter, quote) = (one(delimiter, "delimiter")?, one(quote, "quotechar")?);
    let mut rows = Vec::new();
    let mut row: Vec<Value> = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    // Whether anything of a row was read: an empty line gives a row of no fields.
    let mut started = false;
    let mut chars = src.chars().peekable();
    while let Some(c) = chars.next() {
        if quoted {
            if c == quote {
                if chars.peek() == Some(&quote) {
                    chars.next();
                    field.push(quote);
                } else {
                    quoted = false;
                }
            } else {
                field.push(c);
            }
        } else if c == quote && field.is_empty() {
            quoted = true;
            started = true;
        } else if c == delimiter {
            row.push(string(std::mem::take(&mut field)));
            started = true;
        } else if c == '\n' || c == '\r' {
            if c == '\r' && chars.peek() == Some(&'\n') {
                chars.next();
            }
            if started {
                row.push(string(std::mem::take(&mut field)));
            }
            rows.push(Value::list(std::mem::take(&mut row)));
            started = false;
        } else {
            field.push(c);
            started = true;
        }
    }
    if started {
        row.push(string(field));
        rows.push(Value::list(row));
    }
    Ok(Value::list(rows))
}

/// One row as `csv.writer` writes it, without the line end. `quoting`: 0 where needed,
/// 1 every field, 2 every field that is no number, 3 none.
fn csv_line(row: &Value, delimiter: &str, quoting: i64) -> Result<Value, LangError> {
    let fields = match row {
        Value::List(_) => items(row),
        other => {
            return Err(err(format!(
                "TypeError: a CSV row is a list, found {}",
                crate::stdlib::type_name(other)
            )))
        }
    };
    let only = fields.len() == 1;
    let mut out = String::new();
    for (i, f) in fields.iter().enumerate() {
        if i > 0 {
            out.push_str(delimiter);
        }
        let shown = match f {
            Value::Unit => String::new(),
            other => {
                let mut s = String::new();
                crate::pyrt::python_text(other, false, &mut s);
                s
            }
        };
        let number = matches!(f, Value::Int(_) | Value::Float(_));
        let needs = shown.contains(['"', '\n', '\r'])
            || shown.contains(delimiter)
            || (only && shown.is_empty());
        if quoting != 3 && (needs || quoting == 1 || (quoting == 2 && !number)) {
            out.push('"');
            out.push_str(&shown.replace('"', "\"\""));
            out.push('"');
        } else {
            out.push_str(&shown);
        }
    }
    Ok(string(out))
}

/// Shell-style wildcards over a whole name: `*`, `?`, `[abc]`, `[!a-z]`.
fn wildcard(name: &[char], pattern: &[char]) -> bool {
    let (mut n, mut p) = (0, 0);
    // Where the last `*` stands and how much of the name it took so far.
    let mut star: Option<(usize, usize)> = None;
    while n < name.len() {
        let step = match pattern.get(p) {
            Some('*') => {
                star = Some((p, n));
                p += 1;
                continue;
            }
            Some('?') => Some(p + 1),
            Some('[') => match set_end(pattern, p) {
                Some(end) => in_set(name[n], &pattern[p + 1..end]).then_some(end + 1),
                None => (name[n] == '[').then_some(p + 1),
            },
            Some(c) => (*c == name[n]).then_some(p + 1),
            None => None,
        };
        match (step, star) {
            (Some(next), _) => {
                p = next;
                n += 1;
            }
            (None, Some((sp, sn))) => {
                star = Some((sp, sn + 1));
                p = sp + 1;
                n = sn + 1;
            }
            (None, None) => return false,
        }
    }
    pattern[p..].iter().all(|c| *c == '*')
}

fn set_end(pattern: &[char], open: usize) -> Option<usize> {
    let mut k = open + 1;
    if pattern.get(k) == Some(&'!') {
        k += 1;
    }
    // A `]` right after the bracket is one of the set.
    k += 1;
    (k..pattern.len()).find(|i| pattern[*i] == ']')
}

fn in_set(c: char, set: &[char]) -> bool {
    let (negated, set) = match set.first() {
        Some('!') => (true, &set[1..]),
        _ => (false, set),
    };
    let mut found = false;
    let mut i = 0;
    while i < set.len() {
        if i + 2 < set.len() && set[i + 1] == '-' {
            found |= (set[i]..=set[i + 2]).contains(&c);
            i += 3;
        } else {
            found |= set[i] == c;
            i += 1;
        }
    }
    found != negated
}

/// Whether the calendar has the day.
pub(crate) fn check_date(y: i64, m: i64, d: i64) -> Result<(), LangError> {
    if !(1..=9999).contains(&y) {
        return Err(err(format!("ValueError: year {y} is out of range")));
    }
    if !(1..=12).contains(&m) {
        return Err(err("ValueError: month must be in 1..12"));
    }
    if d < 1 || d > month_days(y, m) {
        return Err(err("ValueError: day is out of range for month"));
    }
    Ok(())
}

fn month_days(y: i64, m: i64) -> i64 {
    match m {
        2 if y % 4 == 0 && (y % 100 != 0 || y % 400 == 0) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// Days from 1970-01-01 to a date of the Gregorian calendar.
pub(crate) fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let doy = (153 * ((m + 9) % 12) + 2) / 5 + d - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

pub(crate) fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z.saturating_add(719_468);
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m, doy - (153 * mp + 2) / 5 + 1)
}

/// Microseconds since 1970-01-01 UTC.
fn now_us() -> i64 {
    #[cfg(not(target_arch = "wasm32"))]
    return std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_micros() as i64)
        .unwrap_or(0);
    #[cfg(target_arch = "wasm32")]
    0
}

/// Seconds the local time is ahead of UTC at `seconds` since 1970.
pub(crate) fn local_offset(seconds: i64) -> i64 {
    #[cfg(not(target_arch = "wasm32"))]
    {
        use chrono::{Local, TimeZone};
        Local
            .timestamp_opt(seconds, 0)
            .earliest()
            .map(|t| i64::from(t.offset().local_minus_utc()))
            .unwrap_or(0)
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = seconds;
        0
    }
}

/// The Mersenne Twister of Python's `random`, so that a seeded program draws the numbers
/// it draws there.
struct Twister {
    state: [u32; 624],
    at: usize,
    /// The second number of the last pair `gauss` made.
    spare: Option<f64>,
}

impl Twister {
    fn plain(seed: u32) -> Self {
        let mut state = [0u32; 624];
        state[0] = seed;
        for i in 1..624 {
            state[i] = 1_812_433_253u32
                .wrapping_mul(state[i - 1] ^ (state[i - 1] >> 30))
                .wrapping_add(i as u32);
        }
        Twister {
            state,
            at: 624,
            spare: None,
        }
    }

    fn keyed(key: &[u32]) -> Self {
        let mut t = Self::plain(19_650_218);
        let s = &mut t.state;
        let (mut i, mut j) = (1, 0);
        for _ in 0..key.len().max(624) {
            s[i] = (s[i] ^ (s[i - 1] ^ (s[i - 1] >> 30)).wrapping_mul(1_664_525))
                .wrapping_add(key[j])
                .wrapping_add(j as u32);
            i += 1;
            j += 1;
            if i >= 624 {
                s[0] = s[623];
                i = 1;
            }
            if j >= key.len() {
                j = 0;
            }
        }
        for _ in 0..623 {
            s[i] = (s[i] ^ (s[i - 1] ^ (s[i - 1] >> 30)).wrapping_mul(1_566_083_941))
                .wrapping_sub(i as u32);
            i += 1;
            if i >= 624 {
                s[0] = s[623];
                i = 1;
            }
        }
        s[0] = 0x8000_0000;
        t
    }

    /// `random.seed(n)`: the words of the number, lowest first.
    fn from_int(n: u64) -> Self {
        let (low, high) = (n as u32, (n >> 32) as u32);
        if high == 0 {
            Self::keyed(&[low])
        } else {
            Self::keyed(&[low, high])
        }
    }

    /// `random.seed("text")`: the text and its SHA-512, read as one large number.
    fn from_text(s: &str) -> Self {
        use sha2::Digest;
        let mut bytes = s.as_bytes().to_vec();
        bytes.extend_from_slice(&sha2::Sha512::digest(s.as_bytes()));
        bytes.reverse();
        let mut key: Vec<u32> = bytes
            .chunks(4)
            .map(|c| {
                c.iter()
                    .rev()
                    .fold(0u32, |acc, b| (acc << 8) | u32::from(*b))
            })
            .collect();
        while key.len() > 1 && key.last() == Some(&0) {
            key.pop();
        }
        Self::keyed(&key)
    }

    fn next(&mut self) -> u32 {
        if self.at >= 624 {
            for k in 0..624 {
                let y = (self.state[k] & 0x8000_0000) | (self.state[(k + 1) % 624] & 0x7fff_ffff);
                let mut v = self.state[(k + 397) % 624] ^ (y >> 1);
                if y & 1 == 1 {
                    v ^= 0x9908_b0df;
                }
                self.state[k] = v;
            }
            self.at = 0;
        }
        let mut y = self.state[self.at];
        self.at += 1;
        y ^= y >> 11;
        y ^= (y << 7) & 0x9d2c_5680;
        y ^= (y << 15) & 0xefc6_0000;
        y ^ (y >> 18)
    }

    fn unit(&mut self) -> f64 {
        let a = f64::from(self.next() >> 5);
        let b = f64::from(self.next() >> 6);
        (a * 67_108_864.0 + b) / 9_007_199_254_740_992.0
    }

    fn bits(&mut self, k: u32) -> u64 {
        if k == 0 {
            0
        } else if k <= 32 {
            u64::from(self.next() >> (32 - k))
        } else {
            let low = u64::from(self.next());
            low | (u64::from(self.next() >> (64 - k)) << 32)
        }
    }

    /// A whole number from 0 to `n - 1`.
    fn below(&mut self, n: u64) -> u64 {
        let k = 64 - n.leading_zeros();
        loop {
            let r = self.bits(k);
            if r < n {
                return r;
            }
        }
    }
}

thread_local! {
    /// The attributes of the last errors raised, by their messages.
    static KEPT: RefCell<Vec<(String, Value)>> = const { RefCell::new(Vec::new()) };
    static ORDERS: RefCell<std::collections::HashMap<String, Vec<String>>> =
        RefCell::new(std::collections::HashMap::new());
    static RANDOM: RefCell<Option<Twister>> = const { RefCell::new(None) };
}

/// A new run draws new numbers until it calls `random.seed`.
pub(crate) fn reset() {
    RANDOM.with(|r| *r.borrow_mut() = None);
    KEPT.with(|k| k.borrow_mut().clear());
    ORDERS.with(|o| o.borrow_mut().clear());
    crate::value::set_kinds(Default::default());
}

fn fresh_seed() -> u64 {
    #[cfg(not(target_arch = "wasm32"))]
    let run = u64::from(std::process::id());
    #[cfg(target_arch = "wasm32")]
    let run = 1u64;
    let seed = (now_us() as u64) ^ run.wrapping_mul(0x9e37_79b9_7f4a_7c15);
    // A run that is resumed draws the numbers of the run before.
    match told("seed", &[], || Ok(Value::Int(seed as i64))) {
        Ok(Value::Int(n)) => n as u64,
        _ => seed,
    }
}

/// `random.random()` (`__py_random`).
pub(crate) fn random_unit() -> Result<Value, LangError> {
    RANDOM.with(|slot| {
        let mut slot = slot.borrow_mut();
        let rng = slot.get_or_insert_with(|| Twister::from_int(fresh_seed()));
        Ok(Value::Float(rng.unit()))
    })
}

/// A draw from 0 to `n - 1` (`__py_below`), as `rnd_below` draws it.
pub(crate) fn random_below(n: &Value) -> Result<Value, LangError> {
    if n.contains_secret() {
        return Err(LangError::SecretLeak(
            "Cannot pass a secret value to a library function".into(),
        ));
    }
    random("rnd_below", std::slice::from_ref(n))
}

fn random(op: &str, args: &[Value]) -> Result<Value, LangError> {
    RANDOM.with(|slot| {
        let mut slot = slot.borrow_mut();
        if op == "rnd_seed" {
            *slot = match at(args, 0) {
                Value::Int(n) => Some(Twister::from_int(n.unsigned_abs())),
                Value::Bool(b) => Some(Twister::from_int(u64::from(*b))),
                Value::Str(s) => Some(Twister::from_text(s)),
                Value::Unit => None,
                other => {
                    return Err(err(format!(
                        "TypeError: `random.seed` takes a whole number or a text, found {}",
                        crate::stdlib::type_name(other)
                    )))
                }
            };
            return Ok(Value::Unit);
        }
        let rng = slot.get_or_insert_with(|| Twister::from_int(fresh_seed()));
        match op {
            "rnd_random" => Ok(Value::Float(rng.unit())),
            "rnd_bits" => {
                let k = int(args, 0, "random.getrandbits")?;
                if !(0..=63).contains(&k) {
                    return Err(err("ValueError: `random.getrandbits` gives 0 to 63 bits"));
                }
                Ok(Value::Int(rng.bits(k as u32) as i64))
            }
            "rnd_below" => {
                let n = int(args, 0, "random")?;
                if n <= 0 {
                    return Err(err("ValueError: empty range for `random`"));
                }
                Ok(Value::Int(rng.below(n as u64) as i64))
            }
            "rnd_gauss" => {
                let (mu, sigma) = (
                    float(args, 0, "random.gauss")?,
                    float(args, 1, "random.gauss")?,
                );
                let z = match rng.spare.take() {
                    Some(z) => z,
                    None => {
                        let turn = rng.unit() * std::f64::consts::TAU;
                        let far = (-2.0 * (1.0 - rng.unit()).ln()).sqrt();
                        rng.spare = Some(turn.sin() * far);
                        turn.cos() * far
                    }
                };
                Ok(Value::Float(mu + z * sigma))
            }
            "rnd_shuffle" => {
                let mut xs = items(at(args, 0));
                for i in (1..xs.len()).rev() {
                    let j = rng.below(i as u64 + 1) as usize;
                    xs.swap(i, j);
                }
                Ok(Value::list(xs))
            }
            "rnd_sample" => {
                let xs = items(at(args, 0));
                let (n, k) = (xs.len(), int(args, 1, "random.sample")?);
                if k < 0 || k as usize > n {
                    return Err(err(
                        "ValueError: Sample larger than population or is negative",
                    ));
                }
                let k = k as usize;
                // Python keeps a list or a set of what is taken, by the sizes.
                let mut set_size = 21usize;
                if k > 5 {
                    let mut p = 1usize;
                    while p < k * 3 {
                        p *= 4;
                    }
                    set_size += p;
                }
                let mut out = Vec::with_capacity(k);
                if n <= set_size {
                    let mut pool = xs;
                    for i in 0..k {
                        let j = rng.below((n - i) as u64) as usize;
                        out.push(pool[j].clone());
                        pool[j] = pool[n - i - 1].clone();
                    }
                } else {
                    let mut taken = std::collections::HashSet::new();
                    for _ in 0..k {
                        let mut j = rng.below(n as u64) as usize;
                        while !taken.insert(j) {
                            j = rng.below(n as u64) as usize;
                        }
                        out.push(xs[j].clone());
                    }
                }
                Ok(Value::list(out))
            }
            _ => Err(err(format!(
                "internal: the library has no operation `{op}`"
            ))),
        }
    })
}

#[cfg(not(target_arch = "wasm32"))]
mod outside {
    use super::*;
    use crate::disk;
    use std::io::Write;
    use std::path::{Component, Path, PathBuf};

    /// An error of the file system as Python words it.
    fn os_error(e: &std::io::Error, path: &str) -> LangError {
        use std::io::ErrorKind::*;
        let (kind, text) = match e.kind() {
            NotFound => ("FileNotFoundError", "[Errno 2] No such file or directory"),
            PermissionDenied => ("PermissionError", "[Errno 13] Permission denied"),
            AlreadyExists => ("FileExistsError", "[Errno 17] File exists"),
            NotADirectory => ("NotADirectoryError", "[Errno 20] Not a directory"),
            IsADirectory => ("IsADirectoryError", "[Errno 21] Is a directory"),
            DirectoryNotEmpty => ("OSError", "[Errno 39] Directory not empty"),
            _ => return err(format!("OSError: {e}: '{path}'")),
        };
        err(format!("{kind}: {text}: '{path}'"))
    }

    /// A path as the library keeps it: with `/` between its parts on every system.
    fn name(p: &Path) -> Value {
        let shown = p.to_string_lossy();
        if !cfg!(windows) {
            return string(shown);
        }
        let shown = shown.replace('\\', "/");
        string(shown.strip_prefix("//?/").unwrap_or(&shown))
    }

    /// `.` and `..` settled in the text of the path alone, from the current folder.
    fn absolute(path: &str) -> Result<PathBuf, LangError> {
        let p = Path::new(path);
        let whole = if p.is_absolute() {
            p.to_path_buf()
        } else {
            std::env::current_dir()
                .map_err(|e| os_error(&e, "."))?
                .join(p)
        };
        let mut out = PathBuf::new();
        for part in whole.components() {
            match part {
                Component::CurDir => {}
                Component::ParentDir => {
                    out.pop();
                }
                other => out.push(other),
            }
        }
        Ok(out)
    }

    fn name_len(p: &Path) -> i64 {
        p.as_os_str().len() as i64
    }

    pub(super) fn call(op: &str, args: &[Value]) -> Result<Value, LangError> {
        let path = || text(args, 0, op);
        let done = |r: std::io::Result<()>, p: &str| match r {
            Ok(()) => Ok(Value::Unit),
            Err(e) => Err(os_error(&e, p)),
        };
        match op {
            "listdir" => {
                let p = path()?;
                let names = disk::list(Path::new(p)).map_err(|e| os_error(&e, p))?;
                Ok(Value::list(
                    names.into_iter().map(|(n, _)| string(n)).collect(),
                ))
            }
            // The folders and the other names of a folder, for a walk; none when it cannot
            // be read, as `os.walk` goes on.
            "split_dir" => {
                let (mut dirs, mut files) = (Vec::new(), Vec::new());
                for (n, dir) in disk::list(Path::new(path()?)).unwrap_or_default() {
                    if dir { &mut dirs } else { &mut files }.push(string(n));
                }
                Ok(Value::list(vec![Value::list(dirs), Value::list(files)]))
            }
            "exists" => Ok(Value::Bool(disk::is_dir(Path::new(path()?)).is_some())),
            "isfile" => Ok(Value::Bool(disk::is_dir(Path::new(path()?)) == Some(false))),
            "isdir" => Ok(Value::Bool(disk::is_dir(Path::new(path()?)) == Some(true))),
            "islink" => Ok(Value::Bool(disk::is_link(Path::new(path()?)))),
            "stat" => {
                let p = path()?;
                let (len, mtime, mode) = disk::stat(Path::new(p)).map_err(|e| os_error(&e, p))?;
                Ok(Value::list(vec![
                    Value::Int(len as i64),
                    Value::Float(mtime),
                    Value::Int(i64::from(mode)),
                ]))
            }
            // Of a link itself, not of what it leads to.
            "lstat" => {
                let p = path()?;
                if !disk::is_link(Path::new(p)) {
                    return call("stat", args);
                }
                let to = disk::link_target(Path::new(p)).map_err(|e| os_error(&e, p))?;
                let mtime = std::fs::symlink_metadata(p)
                    .and_then(|m| m.modified())
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map_or(0.0, |d| d.as_secs_f64());
                Ok(Value::list(vec![
                    Value::Int(name_len(&to)),
                    Value::Float(mtime),
                    Value::Int(0o120_777),
                ]))
            }
            "readlink" => {
                let p = path()?;
                match disk::link_target(Path::new(p)) {
                    Ok(to) => Ok(name(&to)),
                    Err(e) => Err(os_error(&e, p)),
                }
            }
            "chmod" => {
                let mode = int(args, 1, "os.chmod")? as u32;
                done(disk::chmod(Path::new(path()?), mode), path()?)
            }
            "mkdir" => done(disk::mkdir(Path::new(path()?)), path()?),
            "makedirs" => {
                let p = path()?;
                let there = disk::is_dir(Path::new(p));
                if there.is_some() && !(flag(args, 1) && there == Some(true)) {
                    return Err(os_error(&std::io::ErrorKind::AlreadyExists.into(), p));
                }
                done(disk::mkdir_all(Path::new(p)), p)
            }
            "remove" => done(disk::remove_file(Path::new(path()?)), path()?),
            "rmdir" => done(disk::remove_dir(Path::new(path()?)), path()?),
            "rmtree" => done(disk::remove_tree(Path::new(path()?)), path()?),
            "rename" => done(
                disk::rename(Path::new(path()?), Path::new(text(args, 1, op)?), false),
                path()?,
            ),
            "copy" => {
                let p = path()?;
                let mut to = PathBuf::from(text(args, 1, "shutil.copy")?);
                if disk::is_dir(&to) == Some(true) {
                    if let Some(file) = Path::new(p).file_name() {
                        to = to.join(file);
                    }
                }
                disk::copy_file(Path::new(p), &to).map_err(|e| {
                    let missing = if disk::is_dir(Path::new(p)).is_some() {
                        to.to_string_lossy().into_owned()
                    } else {
                        p.to_string()
                    };
                    os_error(&e, &missing)
                })?;
                Ok(name(&to))
            }
            "copytree" => {
                let (p, to) = (path()?, text(args, 1, "shutil.copytree")?);
                if disk::is_dir(Path::new(to)).is_some() && !flag(args, 2) {
                    return Err(os_error(&std::io::ErrorKind::AlreadyExists.into(), to));
                }
                if disk::is_dir(Path::new(p)).is_none() {
                    return Err(os_error(&std::io::ErrorKind::NotFound.into(), p));
                }
                disk::copy_tree(Path::new(p), Path::new(to)).map_err(|e| os_error(&e, p))?;
                Ok(string(to))
            }
            "move" => {
                let p = path()?;
                let mut to = PathBuf::from(text(args, 1, "shutil.move")?);
                if disk::is_dir(&to) == Some(true) {
                    if let Some(file) = Path::new(p).file_name() {
                        to = to.join(file);
                    }
                }
                disk::rename(Path::new(p), &to, true).map_err(|e| os_error(&e, p))?;
                Ok(name(&to))
            }
            "touch" => done(disk::touch(Path::new(path()?)), path()?),
            // `with transaction():` (docs/DESIGN_V68.md).
            "mark" => Ok(Value::Int(disk::mark())),
            "release" => {
                disk::release(int(args, 0, op)?);
                Ok(Value::Unit)
            }
            "rollback" => done(disk::rollback(int(args, 0, op)?), "transaction"),
            "read" => {
                let p = path()?;
                let bytes = disk::read(Path::new(p)).map_err(|e| os_error(&e, p))?;
                match String::from_utf8(bytes) {
                    Ok(s) => Ok(string(s)),
                    // `errors="ignore"` / `errors="replace"`.
                    Err(e) => match at(args, 1) {
                        Value::Str(how) if &**how == "replace" => {
                            Ok(string(String::from_utf8_lossy(e.as_bytes())))
                        }
                        Value::Str(how) if &**how == "ignore" => {
                            let mut out = String::new();
                            for chunk in e.as_bytes().utf8_chunks() {
                                out.push_str(chunk.valid());
                            }
                            Ok(string(out))
                        }
                        _ => Err(err(format!(
                            "UnicodeDecodeError: '{p}' is not UTF-8 text; read it with errors=\"replace\" or errors=\"ignore\""
                        ))),
                    },
                }
            }
            "read_b" => {
                let p = path()?;
                bytes_or_text(disk::read(Path::new(p)).map_err(|e| os_error(&e, p))?)
            }
            // The digest of a file's bytes, whatever they are.
            "digest" => {
                let p = path()?;
                let bytes = disk::read(Path::new(p)).map_err(|e| os_error(&e, p))?;
                digest(text(args, 1, "hashlib")?, &bytes)
            }
            "write" => {
                let p = path()?;
                done(disk::write(Path::new(p), &raw(args, 1, "write_text")?), p)
            }
            "getcwd" => std::env::current_dir()
                .map(|p| name(&p))
                .map_err(|e| os_error(&e, ".")),
            "chdir" => {
                disk::elsewhere();
                done(std::env::set_current_dir(path()?), path()?)
            }
            "abspath" => Ok(name(&absolute(path()?)?)),
            // As far as the path exists its links are followed; the rest stays as written.
            "realpath" => {
                let whole = absolute(path()?)?;
                let mut tail = Vec::new();
                let mut head = whole.as_path();
                loop {
                    if let Ok(real) = head.canonicalize() {
                        let mut out = real;
                        out.extend(tail.iter().rev());
                        return Ok(name(&out));
                    }
                    match (head.parent(), head.file_name()) {
                        (Some(up), Some(last)) => {
                            tail.push(last.to_os_string());
                            head = up;
                        }
                        _ => return Ok(name(&whole)),
                    }
                }
            }
            "home" => Ok(name(Path::new(
                &std::env::var(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
                    .unwrap_or_else(|_| "/".into()),
            ))),
            "environ" => {
                let mut m = crate::dict::Dict::new();
                for (k, v) in std::env::vars_os() {
                    m.insert(
                        k.to_string_lossy().into_owned(),
                        string(v.to_string_lossy()),
                    );
                }
                Ok(Value::map(m))
            }
            "which" => {
                let p = path()?;
                if p.contains(['/', '\\']) {
                    let there = Path::new(p).is_file();
                    return Ok(if there { string(p) } else { Value::Unit });
                }
                for dir in std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()) {
                    for end in if cfg!(windows) {
                        &["", ".exe", ".cmd", ".bat"][..]
                    } else {
                        &[""][..]
                    } {
                        let file = dir.join(format!("{p}{end}"));
                        if runnable(&file) {
                            return Ok(name(&file));
                        }
                    }
                }
                Ok(Value::Unit)
            }
            "tempdir" => Ok(name(&std::env::temp_dir())),
            "mkdtemp" | "mkstemp" => {
                let (prefix, suffix) = (text(args, 0, op)?, text(args, 1, op)?);
                let base = match at(args, 2) {
                    Value::Str(s) => PathBuf::from(&**s),
                    _ => std::env::temp_dir(),
                };
                let mut seed = Twister::from_int(fresh_seed());
                for _ in 0..100 {
                    let mid: String = (0..8)
                        .map(|_| {
                            b"abcdefghijklmnopqrstuvwxyz0123456789_"[seed.below(37) as usize]
                                as char
                        })
                        .collect();
                    let p = base.join(format!("{prefix}{mid}{suffix}"));
                    let made = if op == "mkdtemp" {
                        private_dir(&p)
                    } else {
                        private_file(&p)
                    };
                    match made {
                        Ok(()) => {
                            disk::own(&p);
                            return Ok(name(&p));
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                        Err(e) => return Err(os_error(&e, &p.to_string_lossy())),
                    }
                }
                Err(err("OSError: no free name for a temporary file"))
            }
            "run" => run(args),
            _ => Err(err(format!(
                "internal: the library has no operation `{op}`"
            ))),
        }
    }

    #[cfg(unix)]
    fn private_dir(p: &Path) -> std::io::Result<()> {
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new().mode(0o700).create(p)
    }

    #[cfg(not(unix))]
    fn private_dir(p: &Path) -> std::io::Result<()> {
        std::fs::create_dir(p)
    }

    fn private_file(p: &Path) -> std::io::Result<()> {
        let mut o = std::fs::OpenOptions::new();
        o.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            o.mode(0o600);
        }
        o.open(p).map(|_| ())
    }

    fn runnable(p: &Path) -> bool {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        }
        #[cfg(not(unix))]
        {
            p.is_file()
        }
    }

    /// `run(command, shell, cwd, env, input, timeout, merge)`: `[status, out, err]`. The
    /// program's output is always collected: what the library does not hand back it writes
    /// where `print` writes, so the lines keep their order. A status of `None` is a command
    /// that ran past its time.
    fn run(args: &[Value]) -> Result<Value, LangError> {
        use std::process::{Command, Stdio};
        let shell = flag(args, 1);
        let words: Vec<String> =
            match at(args, 0) {
                Value::Str(s) => vec![s.to_string()],
                Value::List(_) => {
                    let list = items(at(args, 0));
                    (0..list.len())
                        .map(|i| text(&list, i, "subprocess").map(str::to_string))
                        .collect::<Result<_, _>>()?
                }
                _ => return Err(err(
                    "TypeError: `subprocess` takes a list of texts, or one text with shell=True",
                )),
            };
        let Some(first) = words.first() else {
            return Err(err("ValueError: `subprocess` was given an empty command"));
        };
        if !disk::command(&words.join(" ")) {
            return Err(err(format!(
                "This plan does not start other programs, so `{}` did not run and what follows it is not in the plan (`--commands` lets them run, on the real disk)",
                words.join(" ")
            )));
        }
        let mut cmd = if shell {
            let mut c = Command::new(if cfg!(windows) { "cmd" } else { "/bin/sh" });
            c.arg(if cfg!(windows) { "/C" } else { "-c" }).arg(first);
            c
        } else {
            let mut c = Command::new(first);
            c.args(&words[1..]);
            c
        };
        if let Value::Str(dir) = at(args, 2) {
            cmd.current_dir(&**dir);
        }
        if let Value::Map(env) = at(args, 3) {
            cmd.env_clear();
            for (k, v) in env.iter() {
                if let Value::Str(v) = v {
                    cmd.env(&**k, &**v);
                }
            }
        }
        let input = match at(args, 4) {
            Value::Unit => None,
            _ => Some(raw(args, 4, "input")?.into_owned()),
        };
        // Without `text=True` Python gives what the program wrote as bytes.
        let binary = flag(args, 6) && crate::dict::python_rules_running();
        cmd.stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::inherit()
        });
        cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = cmd.spawn().map_err(|e| {
            if let (Value::Str(dir), std::io::ErrorKind::NotFound) = (at(args, 2), e.kind()) {
                if !Path::new(&**dir).is_dir() {
                    return os_error(&e, dir);
                }
            }
            os_error(&e, first)
        })?;
        let feed = child.stdin.take().zip(input).map(|(mut pipe, s)| {
            std::thread::spawn(move || {
                // A program that ends before it read everything is no error.
                let _ = pipe.write_all(&s);
            })
        });
        fn collect<R: std::io::Read + Send + 'static>(
            pipe: Option<R>,
        ) -> std::thread::JoinHandle<Vec<u8>> {
            std::thread::spawn(move || {
                let mut all = Vec::new();
                if let Some(mut p) = pipe {
                    let _ = p.read_to_end(&mut all);
                }
                all
            })
        }
        let out = collect(child.stdout.take());
        let errs = collect(child.stderr.take());
        let mut late = false;
        let status = match at(args, 5) {
            Value::Unit => child.wait(),
            _ => {
                let limit = float(args, 5, "timeout")?.clamp(0.0, 1e9);
                let end = std::time::Instant::now() + std::time::Duration::from_secs_f64(limit);
                let mut pause = 1;
                loop {
                    match child.try_wait() {
                        Ok(Some(s)) => break Ok(s),
                        Ok(None) if std::time::Instant::now() >= end => {
                            late = true;
                            let _ = child.kill();
                            break child.wait();
                        }
                        Ok(None) => {
                            std::thread::sleep(std::time::Duration::from_millis(pause));
                            pause = (pause * 2).min(20);
                        }
                        Err(e) => break Err(e),
                    }
                }
            }
        }
        .map_err(|e| os_error(&e, first))?;
        if late {
            // Its own children may still hold the pipes: nothing waits for them.
            return Ok(Value::list(vec![Value::Unit, string(""), string("")]));
        }
        if let Some(f) = feed {
            let _ = f.join();
        }
        #[cfg(unix)]
        let code = {
            use std::os::unix::process::ExitStatusExt;
            status
                .code()
                .unwrap_or_else(|| -status.signal().unwrap_or(1))
        };
        #[cfg(not(unix))]
        let code = status.code().unwrap_or(1);
        let read = |h: std::thread::JoinHandle<Vec<u8>>| {
            let all = h.join().unwrap_or_default();
            if binary {
                return crate::pybytes::value(&all);
            }
            let s = String::from_utf8_lossy(&all).into_owned();
            string(if cfg!(windows) {
                s.replace("\r\n", "\n")
            } else {
                s
            })
        };
        Ok(Value::list(vec![
            Value::Int(i64::from(code)),
            read(out),
            read(errs),
        ]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_twister_draws_what_python_draws() {
        // `random.seed(42); random.random()` and two more in CPython.
        let mut t = Twister::from_int(42);
        assert_eq!(t.unit(), 0.6394267984578837);
        assert_eq!(t.unit(), 0.025010755222666936);
        assert_eq!(t.unit(), 0.27502931836911926);
    }

    #[test]
    fn dates_go_there_and_back() {
        for z in (-719_162..2_932_896).step_by(97) {
            let (y, m, d) = civil_from_days(z);
            assert_eq!(days_from_civil(y, m, d), z);
            assert!(d <= month_days(y, m));
        }
        assert_eq!(civil_from_days(0), (1970, 1, 1));
    }

    #[test]
    fn wildcards_match_whole_names() {
        let m = |n: &str, p: &str| {
            wildcard(
                &n.chars().collect::<Vec<_>>(),
                &p.chars().collect::<Vec<_>>(),
            )
        };
        assert!(m("a.txt", "*.txt") && m("abc", "a?c") && m("x1", "x[0-9]") && m("", "*"));
        assert!(!m("a.txt", "*.tx") && !m("x1", "x[!0-9]") && !m("ab", "a"));
        assert!(m("aXbXc", "a*X*c") && m("[a", "[a"));
    }
}

/// Whether Python's type of `v` has the attribute `name`: `None` for a value whose type is not
/// one of these, and for a name of the `__` kind, which this does not know.
fn builtin_has(v: &Value, name: &str) -> Option<bool> {
    const INT: &[&str] = &[
        "real", "imag", "numerator", "denominator", "conjugate", "bit_length", "bit_count",
        "to_bytes", "as_integer_ratio", "is_integer",
    ];
    const FLOAT: &[&str] = &["real", "imag", "conjugate", "is_integer", "hex", "as_integer_ratio"];
    const STR: &[&str] = &[
        "capitalize", "casefold", "center", "count", "encode", "endswith", "expandtabs", "find",
        "format", "format_map", "index", "isalnum", "isalpha", "isascii", "isdecimal",
        "isdigit", "isidentifier", "islower", "isnumeric", "isprintable", "isspace", "istitle",
        "isupper", "join", "ljust", "lower", "lstrip", "maketrans", "partition",
        "removeprefix", "removesuffix", "replace", "rfind", "rindex", "rjust", "rpartition",
        "rsplit", "rstrip", "split", "splitlines", "startswith", "strip", "swapcase", "title",
        "translate", "upper", "zfill",
    ];
    const LIST: &[&str] = &[
        "append", "clear", "copy", "count", "extend", "index", "insert", "pop", "remove",
        "reverse", "sort",
    ];
    const TUPLE: &[&str] = &["count", "index"];
    if name.starts_with("__") {
        return None;
    }
    let names: &[&str] = match v {
        Value::Int(_) | Value::Big(_) | Value::Bool(_) => INT,
        Value::Float(_) => FLOAT,
        Value::Str(_) => STR,
        Value::List(l) if l.is_tuple() => TUPLE,
        Value::List(l) if !l.shape().is_bytes() => LIST,
        Value::Unit => &[],
        _ => return None,
    };
    Some(names.contains(&name))
}

/// Python's name for the type of a value [`builtin_has`] knows.
fn py_type(v: &Value) -> &'static str {
    match v {
        Value::Int(_) | Value::Big(_) => "int",
        Value::Bool(_) => "bool",
        Value::Float(_) => "float",
        Value::Str(_) => "str",
        Value::List(l) if l.is_tuple() => "tuple",
        Value::List(_) => "list",
        Value::Unit => "NoneType",
        _ => "object",
    }
}
