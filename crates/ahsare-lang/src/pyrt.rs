//! What a program written the way Python is written reaches outside itself with
//! (docs/DESIGN_V22.md): a line that is written in pieces (`print(x, end="")`,
//! `sys.stdout.write`), the command line (`sys.argv`), standard input (`input()`,
//! `sys.stdin`), ending the run with a status (`sys.exit`), and a few values the library
//! had no function for (`ord`, `chr`, `time.time()`, `os.path.exists`).
//!
//! The functions here are internal: a program writes the Python spelling and
//! `habit_calls.rs` turns it into a call of one of them. Only the interpreter runs them; a
//! program that uses one is refused by `ahsare build` and the typed JIT by name, so
//! `ahsare run` answers from the interpreter.
//!
//! The command line and standard input belong to whoever started the run. A host that runs
//! a program for someone else (a tool run, the gateway, the browser) never calls
//! [`set_program_args`], and such a program finds no arguments and no input.

use crate::dict::Kind;
use crate::{LangError, Value};
use std::cell::Cell;

pub(crate) const OUT_FN: &str = "__py_out";
pub(crate) const ERR_FN: &str = "__py_err";
pub(crate) const ARGV_FN: &str = "__py_argv";
pub(crate) const EXIT_FN: &str = "__py_exit";
pub(crate) const STDIN_FN: &str = "__py_stdin";
pub(crate) const EXISTS_FN: &str = "__py_exists";
pub(crate) const ORD_FN: &str = "__py_ord";
pub(crate) const CHR_FN: &str = "__py_chr";
pub(crate) const NOW_FN: &str = "__py_now";
/// `__py_append(path, text)`: adds `text` to the end of a file, which it makes if needed.
pub(crate) const APPEND_FN: &str = "__py_append";
/// `__py_str(v)`, `__py_repr(v)`: a value as Python shows it, for a program read by
/// Python's rules (docs/DESIGN_V25.md): `True`, `None`, `3.0`, `['a', 'b']`, `P(x=1)`.
pub(crate) const STR_FN: &str = "__py_str";
pub(crate) const REPR_FN: &str = "__py_repr";
/// `__py_json(v)`: `json.dumps(v)` as Python writes it (`[1, 2]`, `{"a": true}`).
pub(crate) const JSON_FN: &str = "__py_json";
/// `__py_order()`: from here the program's maps are walked in the order their keys came in,
/// as Python's are (docs/DESIGN_V31.md). The first line of a program read by Python's rules.
pub(crate) const ORDER_FN: &str = "__py_order";
/// `a | b`, `a & b`, `a ^ b` (docs/DESIGN_V33.md): sets (lists of distinct values), maps
/// (`|` merges) and whole numbers (their bits).
pub(crate) const BOR_FN: &str = "__py_bor";
/// `xs[a:b] = ys` (docs/DESIGN_V33.md): the list with that part replaced.
pub(crate) const SETSLICE_FN: &str = "__py_setslice";
/// `xs[a:b:step] = ys`: the list with the elements at those places replaced.
pub(crate) const SETSTEP_FN: &str = "__py_setstep";
/// `__py_fill(xs, ys)`: the list `xs`, under all its names, holds what `ys` holds
/// (`xs.sort(key=..)`, `xs[a:b] = ys`; docs/DESIGN_V69.md).
pub(crate) const FILL_FN: &str = "__py_fill";
/// `__py_ddict(m, v)`: `m` as a `defaultdict` that gives a new `v` for a key it has not.
pub(crate) const DDICT_FN: &str = "__py_ddict";
/// `__py_ddnew(m, k)`: `[v]` when `m[k]` has to be made first, else `[]`.
pub(crate) const DDNEW_FN: &str = "__py_ddnew";
/// `a is b`: one object, or one value where values have no identity to speak of.
pub(crate) const IS_FN: &str = "__py_is";
pub(crate) const BAND_FN: &str = "__py_band";
/// `__py_set(xs)`: a set of the values of `xs` (docs/DESIGN_V71.md).
pub(crate) const SET_FN: &str = "__py_set";
/// `__py_tuple(xs)`: a tuple of the values of `xs`.
pub(crate) const TUPLE_FN: &str = "__py_tuple";
/// `__py_dictof(pairs)`: `dict(pairs)` of a list whose every element is a list of two or
/// more with a key first, in one step; `false` for anything else, which `__py_dict` then
/// works out as written.
pub(crate) const DICTOF_FN: &str = "__py_dictof";
/// `__py_zipdict(keys, values)`: `dict(zip(keys, values))` of two lists, with no pairs made;
/// `false` for anything else, or a key that cannot be one, which `__py_dictzip` then works
/// out as written.
pub(crate) const ZIPDICT_FN: &str = "__py_zipdict";
/// `__py_what(x)`: the kind of a value by Python's name for it.
pub(crate) const WHAT_FN: &str = "__py_what";
/// `__py_mark(m, kind)`: the map `m` as a `frozenset` or a `Counter`.
pub(crate) const MARK_FN: &str = "__py_mark";
/// A note of `ahsare why` (`why.rs`): the place, and a value.
pub(crate) const WHY_FN: &str = "__py_why";
/// Python's `re` (docs/DESIGN_V34.md), in `pyre.rs`.
pub(crate) const RX_FIND: &str = "__py_rx_find";
pub(crate) const RX_FINDALL: &str = "__py_rx_findall";
pub(crate) const RX_FINDITER: &str = "__py_rx_finditer";
pub(crate) const RX_SUB: &str = "__py_rx_sub";
pub(crate) const RX_SUBN: &str = "__py_rx_subn";
pub(crate) const RX_SPLIT: &str = "__py_rx_split";
pub(crate) const RX_COMPILE: &str = "__py_rx_compile";
pub(crate) const RX_ESCAPE: &str = "__py_rx_escape";
/// `format(x, spec)` and `f"{x:spec}"` of Python's format language (pyfmt.rs), called
/// without a list of its two arguments.
pub(crate) const FMT_FN: &str = "__py_fmt";
/// `random.random()` and a draw from 0 to n - 1, the steps of every function of `random`,
/// called without a list of arguments (pysys.rs keeps the generator).
pub(crate) const RANDOM_FN: &str = "__py_random";
/// `"%s has %d" % (name, n)` (pyfmt.rs `percent`), called without a list of its two arguments.
pub(crate) const PCT_FN: &str = "__py_pct";
pub(crate) const BELOW_FN: &str = "__py_below";
pub(crate) const RX_METHOD: &str = "__py_rx_m";
/// `m.group(g)` with one group: no list of its argument, no method name.
pub(crate) const RX_GROUP: &str = "__py_rx_g";
pub(crate) const BXOR_FN: &str = "__py_bxor";
/// `a ^= b`: of two sets, `a` itself changed (CPython's `set_symmetric_difference_update`;
/// docs/DESIGN_V136.md) and given back; anything else is `a ^ b`.
pub(crate) const IXOR_FN: &str = "__py_ixor";
/// `a &= b`: of two sets, `a` itself given the members both have (CPython's
/// `set_intersection_update`); anything else is `a & b`.
pub(crate) const IAND_FN: &str = "__py_iand";
/// The first key of a map, the one `next(iter(m))` gives, as a list of it alone (empty
/// for an empty map); the whole list of keys where the walk is not at hand
/// (docs/DESIGN_V141.md).
pub(crate) const FIRSTKEY_FN: &str = "__py_first_key";
/// `a << n`, `a >> n` on whole numbers.
pub(crate) const SHL_FN: &str = "__py_shl";
/// What a generator that never ends was asked for: taken by the generator (`pylib.rs`).
pub(crate) const GENB_FN: &str = "__py_genb";
/// Sets what the next generator that never ends is asked for.
pub(crate) const SETGENB_FN: &str = "__py_setgenb";
/// `a % b` with Python's sign (that of `b`) when `b` cannot be read twice.
pub(crate) const MOD_FN: &str = "__py_mod";
/// `a // b` with a `Float` on either side, worked out as CPython does (docs/DESIGN_V152.md).
pub(crate) const FDIV_FN: &str = "__py_fdiv";
pub(crate) const SHR_FN: &str = "__py_shr";
/// `__py_catchq(err, kinds, table)`: whether an `except` line naming `kinds` takes `err`,
/// worked out here when the error text starts with a kind's name: 1 yes, 0 no, 2 when only
/// `__py_caught` (habit_calls.rs), as written, can say (docs/DESIGN_V131.md).
pub(crate) const CATCHQ_FN: &str = "__py_catchq";
/// The key `@cache` keeps a result of two arguments under: `a * 2^31 + b` when both are
/// whole numbers in `0..2^31`, the list `[a, b]` otherwise (docs/DESIGN_V171.md).
pub(crate) const KEY2_FN: &str = "__py_key2";
/// The same of three arguments, each in `0..2^20`: `(a * 2^20 + b) * 2^20 + c`.
pub(crate) const KEY3_FN: &str = "__py_key3";
/// `s.strip(chars)`, `s.lstrip(chars)`, `s.rstrip(chars)`: `chars` is a text of the characters
/// to take off, or `()` for Python's whitespace (docs/DESIGN_V178.md).
pub(crate) const STRIP_FN: &str = "__py_strip";
pub(crate) const LSTRIP_FN: &str = "__py_lstrip";
pub(crate) const RSTRIP_FN: &str = "__py_rstrip";
/// `bisect_left(xs, v)`, `bisect_right(xs, v)` of a sorted list, by Python's `<`
/// (docs/DESIGN_V185.md).
pub(crate) const BISECTL_FN: &str = "__py_bisect_left";
pub(crate) const BISECTR_FN: &str = "__py_bisect_right";
/// `divmod(a, b)`: a tuple under Python's rules, a list otherwise.
pub(crate) const DIVMOD_FN: &str = "__py_divmod";
/// `s.partition(sep)`, `s.rpartition(sep)`: a tuple under Python's rules, a list otherwise.
pub(crate) const PARTITION_FN: &str = "__py_partition";
pub(crate) const RPARTITION_FN: &str = "__py_rpartition";
/// `s.replace(a, b, n)`.
pub(crate) const REPLACEN_FN: &str = "__py_replace_n";
/// `s.split(sep, n)`, `s.rsplit(sep, n)`: `sep` a text or `()` for whitespace.
pub(crate) const SPLITN_FN: &str = "__py_split";
pub(crate) const RSPLITN_FN: &str = "__py_rsplit";
/// `s.find(part, start, end)`, `s.count(part, start, end)`: `end` `()` when left out.
pub(crate) const FINDFROM_FN: &str = "__py_find_from";
pub(crate) const COUNTFROM_FN: &str = "__py_count_from";

/// Python's `a // b` of a divisor held in a name: the quotient rounded down, with Python's
/// errors (docs/DESIGN_V187.md).
pub(crate) const FLOORDIV_FN: &str = crate::habit_calls::FLOOR_DIV_FN;
/// `s.title()`, `s.swapcase()`, `s.capitalize()` of a text or of bytes (docs/DESIGN_V181.md).
pub(crate) const TITLE_FN: &str = "__py_title";
pub(crate) const SWAPCASE_FN: &str = "__py_swapcase";
pub(crate) const CAPITALIZE_FN: &str = "__py_capitalize";
/// `s.istitle()`: every upper or title-case letter after an uncased character, every lower
/// one after a cased character, and at least one cased character.
pub(crate) const ISTITLE_FN: &str = "__py_istitle";
/// `s.zfill(n)`, `s.center(n, c)`, `s.ljust(n, c)`, `s.rjust(n, c)` of a text or of bytes.
pub(crate) const ZFILL_FN: &str = "__py_zfill";
pub(crate) const CENTER_FN: &str = "__py_center";
pub(crate) const LJUST_FN: &str = "__py_ljust";
pub(crate) const RJUST_FN: &str = "__py_rjust";

/// Whether a function of this file reads or changes files: it needs `uses FS`.
pub(crate) fn needs_files(name: &str) -> bool {
    name == EXISTS_FN || name == APPEND_FN || name == crate::pysys::SYS_FN
}

/// How the error starts that ends a run on the program's own wish. No `try` takes it.
pub(crate) const EXIT_PREFIX: &str = "The program ended itself with status ";

/// A generator that never ends, used where no number of values is asked of it.
pub(crate) const ENDLESS_UNASKED: &str = "This generator never ends, and this use of it would take all its values: walk it with `for` and `break`, or take a part with `islice(g(), n)` or `next(g())`";

thread_local! {
    /// What the next generator that never ends is asked for; 0 for nothing.
    static GEN_BUDGET: std::cell::Cell<i64> = const { std::cell::Cell::new(0) };
}

thread_local! {
    /// Whether the last printed line is still open: written without its end.
    static LINE_OPEN: Cell<bool> = const { Cell::new(false) };
}

/// The command line of the run, when the run is a person's own command. One for the
/// process: `ahsare run` may interpret the program on a thread of its own.
static ARGS: std::sync::RwLock<Option<Vec<String>>> = std::sync::RwLock::new(None);

fn program_args() -> Option<Vec<String>> {
    ARGS.read().ok().and_then(|a| a.clone())
}

/// Standard input read ahead by the host (`ahsare run` reads it once when the interpreter and
/// a built program both may run the program): what is left, from the position kept beside it.
static STDIN_COPY: std::sync::Mutex<Option<(Vec<u8>, usize)>> = std::sync::Mutex::new(None);

/// Gives the program `bytes` as its standard input in place of this process's; `None` gives
/// it this process's standard input again.
pub fn set_program_stdin(bytes: Option<Vec<u8>>) {
    if let Ok(mut slot) = STDIN_COPY.lock() {
        *slot = bytes.map(|b| (b, 0));
    }
}

/// The command line the program was given (see [`set_program_args`]).
pub fn program_args_now() -> Option<Vec<String>> {
    program_args()
}

#[cfg(not(target_arch = "wasm32"))]
/// Reads from [`STDIN_COPY`] when the host gave one: all that is left (`whole`) or one line
/// with its end. `None` when there is no copy.
fn read_copy(whole: bool) -> Option<Result<String, String>> {
    let mut slot = STDIN_COPY.lock().ok()?;
    let (bytes, at) = slot.as_mut()?;
    let rest = &bytes[*at..];
    let n = if whole {
        rest.len()
    } else {
        rest.iter()
            .position(|&b| b == b'\n')
            .map_or(rest.len(), |i| i + 1)
    };
    let piece = rest[..n].to_vec();
    *at += n;
    Some(String::from_utf8(piece).map_err(|_| "stream did not contain valid UTF-8".to_string()))
}

/// Gives the program its command line (`sys.argv`: the program's path, then the arguments)
/// and with it the standard input of this process. `None` takes both away again.
pub fn set_program_args(args: Option<Vec<String>>) {
    if let Ok(mut slot) = PROGRAM.write() {
        *slot = args
            .as_ref()
            .and_then(|a| a.first())
            .filter(|p| std::path::Path::new(p).is_file())
            .and_then(|p| std::path::absolute(p).ok())
            .map(|p| p.display().to_string());
    }
    if let Ok(mut slot) = ARGS.write() {
        *slot = args;
    }
}

/// The program's file as a whole path, worked out when it started; `None` for one that is no
/// file.
pub(crate) fn program_path() -> Option<String> {
    PROGRAM.read().ok()?.clone()
}

static PROGRAM: std::sync::RwLock<Option<String>> = std::sync::RwLock::new(None);

/// Whether `name` is one of this file's functions, with its number of arguments.
pub(crate) fn arity(name: &str) -> Option<usize> {
    Some(match name {
        OUT_FN | ERR_FN | EXIT_FN | STDIN_FN | EXISTS_FN | ORD_FN | CHR_FN | STR_FN | REPR_FN
        | JSON_FN => 1,
        ARGV_FN | NOW_FN | ORDER_FN | GENB_FN => 0,
        ZIPDICT_FN => 2,
        FIRSTKEY_FN => 1,
        DDICT_FN | DDNEW_FN | APPEND_FN | FILL_FN | IS_FN | BOR_FN | BAND_FN | BXOR_FN
        | IXOR_FN | IAND_FN | SHL_FN | SHR_FN | MARK_FN | WHY_FN | MOD_FN | FDIV_FN | KEY2_FN => 2,
        STRIP_FN | LSTRIP_FN | RSTRIP_FN => 2,
        BISECTL_FN | BISECTR_FN | DIVMOD_FN | PARTITION_FN | RPARTITION_FN => 2,
        SPLITN_FN | RSPLITN_FN => 3,
        REPLACEN_FN | FINDFROM_FN | COUNTFROM_FN => 4,
        FLOORDIV_FN => 2,
        TITLE_FN | SWAPCASE_FN | CAPITALIZE_FN | ISTITLE_FN => 1,
        ZFILL_FN => 2,
        CENTER_FN | LJUST_FN | RJUST_FN => 3,
        SET_FN | TUPLE_FN | WHAT_FN | SETGENB_FN | DICTOF_FN => 1,
        SETSLICE_FN => 4,
        RX_ESCAPE => 1,
        FMT_FN | PCT_FN => 2,
        RANDOM_FN => 0,
        BELOW_FN => 1,
        RX_COMPILE => 2,
        RX_FINDALL | RX_METHOD | CATCHQ_FN | KEY3_FN => 3,
        RX_GROUP => 2,
        RX_FIND | RX_FINDITER | RX_SPLIT => 4,
        RX_SUB | RX_SUBN => 5,
        SETSTEP_FN => 5,
        crate::pysys::SYS_FN | crate::pysys::LIB_FN => 2,
        _ => return None,
    })
}

pub(crate) fn is_builtin(name: &str) -> bool {
    name.starts_with("__py_") && arity(name).is_some()
}

/// Whether Python's `str.isspace` holds for `c`: Unicode's white space and the four
/// separators `\x1c` to `\x1f`.
pub(crate) fn python_space(c: char) -> bool {
    c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c)
}

/// [`STRIP_FN`], [`LSTRIP_FN`], [`RSTRIP_FN`] on the text `s`.
fn strip(name: &str, s: &Value, chars: &Value) -> Result<Value, LangError> {
    let method = name.strip_prefix("__py_").unwrap_or(name);
    if let Value::List(l) = s {
        if l.shape().is_bytes() {
            return strip_bytes(name, l, chars);
        }
    }
    let Value::Str(text) = s else {
        return Err(err(format!(
            "AttributeError: '{}' object has no attribute '{method}'",
            kind_name(s)
        )));
    };
    let t = text.as_str();
    let cut = |keep: &dyn Fn(char) -> bool| match name {
        LSTRIP_FN => t.trim_start_matches(|c| !keep(c)),
        RSTRIP_FN => t.trim_end_matches(|c| !keep(c)),
        _ => t.trim_matches(|c| !keep(c)),
    };
    let out = match chars {
        Value::Unit => cut(&|c| !python_space(c)),
        Value::Str(set) => {
            let set = set.as_str();
            if set.is_ascii() {
                let bytes = set.as_bytes();
                cut(&|c| !(c.is_ascii() && bytes.contains(&(c as u8))))
            } else {
                cut(&|c| !set.contains(c))
            }
        }
        _ => return Err(err(format!("TypeError: {method} arg must be None or str"))),
    };
    Ok(if out.len() == t.len() {
        s.clone()
    } else {
        Value::Str(crate::Text::from(out))
    })
}

/// [`strip`] of `bytes` or a `bytearray`: the bytes of `chars`, or Python's ASCII whitespace.
fn strip_bytes(name: &str, l: &crate::list::List, chars: &Value) -> Result<Value, LangError> {
    let drop: Vec<i64> = match chars {
        Value::Unit => vec![9, 10, 11, 12, 13, 32],
        Value::List(c) if c.shape().is_bytes() => c
            .iter()
            .filter_map(|v| match v {
                Value::Int(n) => Some(n),
                _ => None,
            })
            .collect(),
        other => {
            return Err(err(format!(
                "TypeError: a bytes-like object is required, not '{}'",
                kind_name(other)
            )))
        }
    };
    let items: Vec<i64> = l
        .iter()
        .map(|v| match v {
            Value::Int(n) => n,
            _ => -1,
        })
        .collect();
    let gone = |b: &i64| drop.contains(b);
    let mut lo = 0;
    let mut hi = items.len();
    if name != RSTRIP_FN {
        while lo < hi && gone(&items[lo]) {
            lo += 1;
        }
    }
    if name != LSTRIP_FN {
        while hi > lo && gone(&items[hi - 1]) {
            hi -= 1;
        }
    }
    Ok(Value::List(
        crate::list::List::from_items(crate::list::Items::Int(items[lo..hi].to_vec()))
            .shaped(l.shape()),
    ))
}

/// [`TITLE_FN`], [`SWAPCASE_FN`], [`CAPITALIZE_FN`] of the text or bytes `s`. A letter of
/// `title` is in title case after a character that is not cased and lower after one that
/// is; `swapcase` changes a character with only a lower or only an upper mapping;
/// `capitalize` puts the first character in title case and the rest in lower. Bytes change only ASCII letters.
fn recase(name: &str, s: &Value) -> Result<Value, LangError> {
    // One ASCII letter as it comes out, given whether the character before was cased.
    // Which of the three, settled once and not at each letter.
    let (title, swap) = (name == TITLE_FN, name == SWAPCASE_FN);
    let ascii = |k: usize, b: u8, prev: bool| -> u8 {
        let (up, low) = (b.is_ascii_uppercase(), b.is_ascii_lowercase());
        let to_upper = if title {
            !prev
        } else if swap {
            low
        } else {
            k == 0
        };
        if to_upper && low {
            b - 32
        } else if !to_upper && up {
            b + 32
        } else {
            b
        }
    };
    if let Value::List(l) = s {
        if l.shape().is_bytes() {
            let mut prev = false;
            let items: Vec<i64> = l
                .iter()
                .enumerate()
                .map(|(k, v)| match v {
                    Value::Int(n @ 0..=255) => {
                        let b = n as u8;
                        let out = ascii(k, b, prev);
                        prev = b.is_ascii_alphabetic();
                        i64::from(out)
                    }
                    Value::Int(n) => n,
                    _ => -1,
                })
                .collect();
            return Ok(Value::List(
                crate::list::List::from_items(crate::list::Items::Int(items)).shaped(l.shape()),
            ));
        }
    }
    let Value::Str(text) = s else {
        return Err(err(format!(
            "AttributeError: '{}' object has no attribute '{}'",
            kind_name(s),
            name.strip_prefix("__py_").unwrap_or(name)
        )));
    };
    let t = text.as_str();
    if t.is_ascii() {
        let mut prev = false;
        let bytes: Vec<u8> = t
            .bytes()
            .enumerate()
            .map(|(k, b)| {
                let out = ascii(k, b, prev);
                prev = b.is_ascii_alphabetic();
                out
            })
            .collect();
        return Ok(Value::Str(crate::Text::from(
            String::from_utf8(bytes).unwrap_or_default(),
        )));
    }
    use crate::case_map::{is_cased, maps, push_lower_at, push_title, push_upper};
    let mut out = String::with_capacity(t.len());
    let mut prev = false;
    for (k, (i, c)) in t.char_indices().enumerate() {
        let to_upper = match name {
            TITLE_FN => Some(!prev),
            // `Σ` lowers by the final-sigma rule, outside the lower table.
            SWAPCASE_FN => match (maps(c, true), maps(c, false) || c == 'Σ') {
                (true, false) => Some(true),
                (false, true) => Some(false),
                _ => None,
            },
            _ => Some(k == 0),
        };
        match to_upper {
            Some(true) if name == SWAPCASE_FN => push_upper(&mut out, c),
            Some(true) => push_title(&mut out, c),
            Some(false) => push_lower_at(&mut out, t, i, c),
            None => out.push(c),
        }
        prev = is_cased(c);
    }
    Ok(Value::Str(crate::Text::from(out)))
}

/// [`ISTITLE_FN`] of the text or bytes `s`, as Python reads it.
fn istitle(s: &Value) -> Result<Value, LangError> {
    let mut cased = false;
    let mut prev = false;
    // One character, by whether it is upper or title case, lower case, or neither.
    let mut step = |up: bool, low: bool| -> bool {
        if up || low {
            if up == prev {
                return false;
            }
            prev = true;
            cased = true;
        } else {
            prev = false;
        }
        true
    };
    let ok = match s {
        Value::Str(t) => t.as_str().chars().all(|c| {
            step(
                c.is_uppercase() || crate::case_map::is_title(c),
                c.is_lowercase(),
            )
        }),
        Value::List(l) if l.shape().is_bytes() => l.iter().all(|v| match v {
            Value::Int(n @ 0..=255) => step(
                (n as u8).is_ascii_uppercase(),
                (n as u8).is_ascii_lowercase(),
            ),
            _ => step(false, false),
        }),
        _ => {
            return Err(err(format!(
                "AttributeError: '{}' object has no attribute 'istitle'",
                kind_name(s)
            )))
        }
    };
    Ok(Value::Bool(ok && cased))
}

/// [`ZFILL_FN`], [`CENTER_FN`], [`LJUST_FN`], [`RJUST_FN`]: `args` are the text or bytes, the
/// width and, but for `zfill`, the fill character, `()` when it was left out.
fn pad(name: &str, args: &[Value]) -> Result<Value, LangError> {
    let method = name.strip_prefix("__py_").unwrap_or(name);
    let bytes = matches!(&args[0], Value::List(l) if l.shape().is_bytes());
    if !bytes && !matches!(args[0], Value::Str(_)) {
        return Err(err(format!(
            "AttributeError: '{}' object has no attribute '{method}'",
            kind_name(&args[0])
        )));
    }
    let width = match &args[1] {
        Value::Int(n) => *n,
        Value::Bool(b) => i64::from(*b),
        other => {
            return Err(err(format!(
                "TypeError: '{}' object cannot be interpreted as an integer",
                kind_name(other)
            )))
        }
    };
    // How many fill characters go before and after `len` characters.
    let sides = |len: usize| -> Result<Option<(usize, usize)>, LangError> {
        let k = width.saturating_sub(len as i64);
        if k <= 0 {
            return Ok(None);
        }
        crate::stdlib::check_len(width as usize, method)?;
        let left = match name {
            LJUST_FN => 0,
            CENTER_FN => k / 2 + (k & width & 1),
            _ => k,
        };
        Ok(Some((left as usize, (k - left) as usize)))
    };
    if let Value::List(l) = &args[0] {
        if l.shape().is_bytes() {
            let fill = match args.get(2) {
                None => b'0',
                Some(Value::Unit) => b' ',
                Some(Value::List(f)) if f.shape().is_bytes() && f.len() == 1 => match f.get(0) {
                    Some(Value::Int(n)) => n as u8,
                    _ => b' ',
                },
                Some(other) => {
                    return Err(err(format!(
                    "TypeError: {method}() argument 2 must be a byte string of length 1, not {}",
                    kind_name(other)
                )))
                }
            };
            let items: Vec<i64> = l
                .iter()
                .map(|v| match v {
                    Value::Int(n) => n,
                    _ => -1,
                })
                .collect();
            let mut out = items.clone();
            if let Some((left, right)) = sides(items.len())? {
                let signed = name == ZFILL_FN && matches!(items.first(), Some(43 | 45));
                out = Vec::with_capacity(items.len() + left + right);
                if signed {
                    out.push(items[0]);
                }
                out.extend(std::iter::repeat_n(i64::from(fill), left));
                out.extend_from_slice(&items[usize::from(signed)..]);
                out.extend(std::iter::repeat_n(i64::from(fill), right));
            }
            return Ok(Value::List(
                crate::list::List::from_items(crate::list::Items::Int(out)).shaped(l.shape()),
            ));
        }
    }
    let Value::Str(text) = &args[0] else {
        return Err(err(format!(
            "AttributeError: '{}' object has no attribute '{method}'",
            kind_name(&args[0])
        )));
    };
    let fill = match args.get(2) {
        None => '0',
        // The fill character left out.
        Some(Value::Unit) => ' ',
        Some(Value::Str(f)) => {
            let mut cs = f.as_str().chars();
            match (cs.next(), cs.next()) {
                (Some(c), None) => c,
                _ => {
                    return Err(err(
                        "TypeError: The fill character must be exactly one character long"
                            .to_string(),
                    ))
                }
            }
        }
        Some(other) => {
            return Err(err(format!(
                "TypeError: The fill character must be a unicode character, not {}",
                kind_name(other)
            )))
        }
    };
    let t = text.as_str();
    let len = if t.is_ascii() {
        t.len()
    } else {
        t.chars().count()
    };
    let Some((left, right)) = sides(len)? else {
        return Ok(args[0].clone());
    };
    let signed = name == ZFILL_FN && (t.starts_with('-') || t.starts_with('+'));
    let mut out = String::with_capacity(t.len() + (left + right) * fill.len_utf8());
    if signed {
        out.push_str(&t[..1]);
    }
    // An ASCII fill goes in as bytes, a run at a time.
    let fill_with = |out: &mut String, n: usize| {
        if fill.is_ascii() {
            let run = [fill as u8; 32];
            let run = std::str::from_utf8(&run).unwrap_or_default();
            let mut n = n;
            while n > 0 {
                let k = n.min(run.len());
                out.push_str(&run[..k]);
                n -= k;
            }
        } else {
            out.extend(std::iter::repeat_n(fill, n));
        }
    };
    fill_with(&mut out, left);
    out.push_str(&t[usize::from(signed)..]);
    fill_with(&mut out, right);
    Ok(Value::Str(crate::Text::from(out)))
}

/// A list of values, or a tuple of them under Python's rules.
fn tuple_or_list(items: Vec<Value>) -> Value {
    Value::List(crate::value::List::new(items).into_tuple(crate::dict::python_rules_running()))
}

/// A whole number argument `what` of `method`, as Python reads it: a `Bool` is 0 or 1.
fn whole_arg(v: &Value) -> Result<i64, LangError> {
    match v {
        Value::Int(n) => Ok(*n),
        Value::Bool(b) => Ok(i64::from(*b)),
        other => Err(err(format!(
            "TypeError: '{}' object cannot be interpreted as an integer",
            kind_name(other)
        ))),
    }
}

/// The text a text method is called on.
fn text_of<'a>(v: &'a Value, method: &str) -> Result<&'a str, LangError> {
    match v {
        Value::Str(t) => Ok(t.as_str()),
        other => Err(err(format!(
            "AttributeError: '{}' object has no attribute '{method}'",
            kind_name(other)
        ))),
    }
}

/// [`BISECTL_FN`], [`BISECTR_FN`]: where `v` goes in the sorted list `xs`, before (`right`
/// false) or after the items equal to it.
fn bisect(right: bool, xs: &Value, v: &Value) -> Result<Value, LangError> {
    let Value::List(l) = xs else {
        return Err(err(format!(
            "TypeError: object of type '{}' has no len()",
            kind_name(xs)
        )));
    };
    match (l.items(), v) {
        (crate::list::Items::Int(ns), Value::Int(x)) => {
            return Ok(Value::Int(if right {
                ns.partition_point(|n| n <= x)
            } else {
                ns.partition_point(|n| n < x)
            } as i64));
        }
        (crate::list::Items::Float(fs), Value::Float(x)) if !x.is_nan() => {
            return Ok(Value::Int(if right {
                fs.partition_point(|f| x.partial_cmp(f) != Some(std::cmp::Ordering::Less))
            } else {
                fs.partition_point(|f| f < x)
            } as i64));
        }
        _ => {}
    }
    let less = |a: Value, b: Value| -> Result<bool, LangError> {
        Ok(matches!(
            crate::value::eval_cmp("<", a, b)?,
            Value::Bool(true)
        ))
    };
    let (mut lo, mut hi) = (0usize, l.len());
    while lo < hi {
        let mid = (lo + hi) / 2;
        let item = l.get(mid).unwrap_or(Value::Unit);
        let before = if right {
            !less(v.clone(), item)?
        } else {
            less(item, v.clone())?
        };
        if before {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    Ok(Value::Int(lo as i64))
}

/// [`DIVMOD_FN`]: Python's `(a // b, a % b)`.
fn divmod(a: &Value, b: &Value) -> Result<Value, LangError> {
    let number = |v: &Value| {
        matches!(
            v,
            Value::Int(_) | Value::Big(_) | Value::Float(_) | Value::Bool(_)
        )
    };
    if !number(a) || !number(b) {
        return Err(err(format!(
            "TypeError: unsupported operand type(s) for divmod(): '{}' and '{}'",
            kind_name(a),
            kind_name(b)
        )));
    }
    let whole = |v: &Value| match v {
        Value::Int(n) => Some(*n),
        Value::Bool(b) => Some(i64::from(*b)),
        _ => None,
    };
    if let (Some(x), Some(y)) = (whole(a), whole(b)) {
        if y == 0 {
            return Err(err(
                "ZeroDivisionError: integer division or modulo by zero".to_string()
            ));
        }
        if let (Some(q), Some(r)) = (x.checked_div(y), x.checked_rem(y)) {
            let (q, r) = if r != 0 && (r < 0) != (y < 0) {
                (q - 1, r + y)
            } else {
                (q, r)
            };
            return Ok(tuple_or_list(vec![Value::Int(q), Value::Int(r)]));
        }
    }
    let zero = |v: &Value| match v {
        Value::Float(f) => *f == 0.0,
        Value::Int(0) | Value::Bool(false) => true,
        _ => false,
    };
    let float = matches!(a, Value::Float(_)) || matches!(b, Value::Float(_));
    if zero(b) {
        return Err(err(if float {
            "ZeroDivisionError: float divmod()".to_string()
        } else {
            "ZeroDivisionError: integer division or modulo by zero".to_string()
        }));
    }
    // A whole number past 64 bits beside a Float is a Float, as Python makes it.
    let as_float = |v: &Value| match v {
        Value::Big(n) if float => crate::value::big_to_float(n).map(Value::Float),
        other => Ok(other.clone()),
    };
    let (a, b) = (&as_float(a)?, &as_float(b)?);
    let q = match (a, b) {
        (Value::Float(_), _) | (_, Value::Float(_)) => python_fdiv(a, b)?,
        _ => {
            let m = python_mod(a, b)?;
            crate::value::eval_arith("/", crate::value::eval_arith("-", a.clone(), m)?, b.clone())?
        }
    };
    Ok(tuple_or_list(vec![q, python_mod(a, b)?]))
}

/// The separator a text method takes: a text that is not empty.
fn separator(sep: &Value) -> Result<&str, LangError> {
    match sep {
        Value::Str(t) if t.as_str().is_empty() => {
            Err(err("ValueError: empty separator".to_string()))
        }
        Value::Str(t) => Ok(t.as_str()),
        other => Err(err(format!(
            "TypeError: must be str or None, not {}",
            kind_name(other)
        ))),
    }
}

/// [`PARTITION_FN`], [`RPARTITION_FN`]: the text before the first (last, `last`) `sep`, `sep`,
/// and the text after it.
fn partition(last: bool, s: &Value, sep: &Value) -> Result<Value, LangError> {
    let t = text_of(s, if last { "rpartition" } else { "partition" })?;
    let sep_text = match sep {
        Value::Str(_) => separator(sep)?,
        other => {
            return Err(err(format!(
                "TypeError: must be str, not {}",
                kind_name(other)
            )))
        }
    };
    let text = |x: &str| Value::Str(crate::Text::from(x));
    let at = if last {
        t.rfind(sep_text)
    } else {
        t.find(sep_text)
    };
    Ok(tuple_or_list(match at {
        Some(i) => vec![text(&t[..i]), sep.clone(), text(&t[i + sep_text.len()..])],
        None if last => vec![text(""), text(""), s.clone()],
        None => vec![s.clone(), text(""), text("")],
    }))
}

/// [`REPLACEN_FN`]: `args` are the text, the old part, the new part and the most changes
/// (all of them if below 0).
fn replace_n(args: &[Value]) -> Result<Value, LangError> {
    let t = text_of(&args[0], "replace")?;
    let part = |i: usize| match &args[i] {
        Value::Str(p) => Ok(p.as_str()),
        other => Err(err(format!(
            "TypeError: replace() argument {i} must be str, not {}",
            kind_name(other)
        ))),
    };
    let (old, new) = (part(1)?, part(2)?);
    let n = whole_arg(&args[3])?;
    let most = if n < 0 { usize::MAX } else { n as usize };
    if old.is_empty() {
        let mut out = String::new();
        let mut done = 0usize;
        for c in t.chars() {
            if done < most {
                out.push_str(new);
                done += 1;
            }
            out.push(c);
        }
        if done < most {
            out.push_str(new);
        }
        crate::stdlib::check_len(out.len(), "replace")?;
        return Ok(Value::Str(crate::Text::from(out)));
    }
    if most == 0 || !t.contains(old) {
        return Ok(args[0].clone());
    }
    let out = t.replacen(old, new, most);
    crate::stdlib::check_len(out.len(), "replace")?;
    Ok(Value::Str(crate::Text::from(out)))
}

/// [`SPLITN_FN`], [`RSPLITN_FN`]: `args` are the text, the separator (`()` for whitespace)
/// and the most splits (all of them if below 0), counted from the end when `from_end`.
fn split_n(from_end: bool, args: &[Value]) -> Result<Value, LangError> {
    let t = text_of(&args[0], if from_end { "rsplit" } else { "split" })?;
    let n = whole_arg(&args[2])?;
    let most = if n < 0 { usize::MAX } else { n as usize };
    let text = |x: &str| Value::Str(crate::Text::from(x));
    let mut parts: Vec<Value> = Vec::new();
    match &args[1] {
        Value::Unit => {
            if from_end {
                let mut rest = t.trim_end_matches(python_space);
                while !rest.is_empty() {
                    if parts.len() == most {
                        parts.push(text(rest));
                        break;
                    }
                    match rest.rfind(python_space) {
                        Some(i) => {
                            let space = rest[i..].chars().next().map_or(1, char::len_utf8);
                            parts.push(text(&rest[i + space..]));
                            rest = rest[..i].trim_end_matches(python_space);
                        }
                        None => {
                            parts.push(text(rest));
                            break;
                        }
                    }
                }
                parts.reverse();
            } else {
                let mut rest = t.trim_start_matches(python_space);
                while !rest.is_empty() {
                    if parts.len() == most {
                        parts.push(text(rest));
                        break;
                    }
                    match rest.find(python_space) {
                        Some(i) => {
                            parts.push(text(&rest[..i]));
                            rest = rest[i..].trim_start_matches(python_space);
                        }
                        None => {
                            parts.push(text(rest));
                            break;
                        }
                    }
                }
            }
        }
        sep => {
            let sep = separator(sep)?;
            if from_end {
                let mut pieces: Vec<&str> = t.rsplitn(most.saturating_add(1), sep).collect();
                pieces.reverse();
                parts = pieces.into_iter().map(text).collect();
            } else {
                parts = t.splitn(most.saturating_add(1), sep).map(text).collect();
            }
        }
    }
    Ok(Value::List(crate::value::List::new(parts)))
}

/// [`FINDFROM_FN`], [`COUNTFROM_FN`]: `args` are the text, the part, the start and the end
/// (`()` for the end of the text), places counted in characters as Python counts them.
fn find_from(count: bool, args: &[Value]) -> Result<Value, LangError> {
    let method = if count { "count" } else { "find" };
    if let (true, Value::List(_)) = (count, &args[0]) {
        return Err(err(format!(
            "TypeError: {}.count() takes exactly one argument ({} given)",
            kind_name(&args[0]),
            if matches!(args[3], Value::Unit) { 2 } else { 3 }
        )));
    }
    let t = text_of(&args[0], method)?;
    let Value::Str(part) = &args[1] else {
        return Err(err(format!(
            "TypeError: must be str, not {}",
            kind_name(&args[1])
        )));
    };
    let part = part.as_str();
    let ascii = t.is_ascii();
    let n = if ascii { t.len() } else { t.chars().count() } as i64;
    let place = |v: &Value, default: i64| -> Result<i64, LangError> {
        let p = match v {
            Value::Unit => return Ok(default),
            other => whole_arg(other)?,
        };
        Ok(if p < 0 {
            (p + n).max(0)
        } else {
            p.min(n.max(p))
        })
    };
    let a = place(&args[2], 0)?;
    let b = place(&args[3], n)?.min(n);
    if a > n || (count && !part.is_empty() && a > b) {
        return Ok(Value::Int(if count { 0 } else { -1 }));
    }
    if b < a {
        return Ok(Value::Int(if count { 0 } else { -1 }));
    }
    // The byte where character `k` starts.
    let byte = |k: i64| -> usize {
        if ascii {
            k as usize
        } else {
            t.char_indices().nth(k as usize).map_or(t.len(), |(i, _)| i)
        }
    };
    let (from, to) = (byte(a), byte(b));
    let within = &t[from..to];
    if count {
        if part.is_empty() {
            return Ok(Value::Int(b - a + 1));
        }
        return Ok(Value::Int(within.matches(part).count() as i64));
    }
    Ok(Value::Int(match within.find(part) {
        Some(i) if ascii => a + i as i64,
        Some(i) => a + within[..i].chars().count() as i64,
        None => -1,
    }))
}

/// [`KEY2_FN`], [`KEY3_FN`]: one number for small whole numbers, the list of the
/// arguments for anything else. Arguments Python counts as different give different keys
/// either way, and `True` or `2.0` the key of `1` or `2`, as Python's `==` has it.
fn cache_key(args: &[Value]) -> Value {
    let bits = if args.len() == 2 { 31 } else { 20 };
    let mut packed: i64 = 0;
    for a in args {
        // `True` and `2.0` are the keys `1` and `2` are, as Python finds them.
        let n = match a {
            Value::Int(n) => *n,
            Value::Bool(b) => *b as i64,
            Value::Float(f) if f.fract() == 0.0 && *f >= 0.0 && *f < (1i64 << bits) as f64 => {
                *f as i64
            }
            _ => -1,
        };
        if !(0..1i64 << bits).contains(&n) {
            return Value::list(args.to_vec());
        }
        packed = (packed << bits) | n;
    }
    Value::Int(packed)
}

/// A new run starts with no open line.
pub(crate) fn reset() {
    LINE_OPEN.with(|o| o.set(false));
    crate::dict::set_insertion_order(false);
    crate::pysys::reset();
    crate::value::note_secret(false);
    SHOWING.with(|s| s.borrow_mut().clear());
}

/// Whether the run left its last line open, and forgets it.
pub(crate) fn take_line_open() -> bool {
    LINE_OPEN.with(|o| o.replace(false))
}

/// `print` found the last line open: `text` goes on it and ends it. `false` when no line is
/// open and `print` adds a line as always.
#[cold]
#[inline(never)]
pub(crate) fn close_line(logs: &mut [String], text: &str) -> bool {
    if !LINE_OPEN.with(|o| o.replace(false)) {
        return false;
    }
    match logs.last_mut() {
        Some(last) => {
            last.push_str(text);
            true
        }
        None => false,
    }
}

#[inline]
pub(crate) fn line_open() -> bool {
    LINE_OPEN.with(|o| o.get())
}

/// Writes `text` where `print` writes, without ending the line.
fn write(logs: &mut Vec<String>, text: &str) {
    if text.is_empty() {
        return;
    }
    let mut open = LINE_OPEN.with(|o| o.get()) && !logs.is_empty();
    let mut pieces = text.split('\n').peekable();
    while let Some(piece) = pieces.next() {
        let last = pieces.peek().is_none();
        if open {
            if let Some(line) = logs.last_mut() {
                line.push_str(piece);
            }
            open = false;
        } else if !(last && piece.is_empty()) {
            logs.push(piece.to_string());
        }
    }
    LINE_OPEN.with(|o| o.set(!text.ends_with('\n')));
}

fn err(msg: String) -> LangError {
    LangError::RuntimeError(msg)
}

fn text<'a>(v: &'a Value, what: &str) -> Result<&'a str, LangError> {
    match v {
        Value::Str(s) => Ok(s),
        Value::Secret(_) => Err(LangError::SecretLeak(format!(
            "Cannot pass secret value to `{what}`"
        ))),
        other => Err(err(format!(
            "`{what}` needs a text, found {}",
            crate::stdlib::type_name(other)
        ))),
    }
}

fn no_input(what: &str) -> LangError {
    err(format!(
        "`{what}`: this run has no standard input (a tool run, the browser, or a host of its own); read a file or take the value as a parameter"
    ))
}

/// The status a run that ended with `error` asked for, when it ended itself.
pub(crate) fn exit_status(error: &LangError) -> Option<i32> {
    match error {
        LangError::RuntimeError(msg) => msg.strip_prefix(EXIT_PREFIX)?.parse().ok(),
        // `sys.exit(..)` in a program with a handler for it (`__py_leave`), and none took it.
        LangError::Raised(msg) if crate::dict::python_rules_running() => {
            let told = msg.strip_prefix("SystemExit")?;
            if told.is_empty() {
                return Some(0);
            }
            let told = told.strip_prefix(": ")?;
            match told.parse::<i64>() {
                Ok(n) => Some((n & 0xff) as i32),
                Err(_) => {
                    #[cfg(not(target_arch = "wasm32"))]
                    eprintln!("{told}");
                    Some(1)
                }
            }
        }
        _ => None,
    }
}

#[cold]
#[inline(never)]
/// `want` is the name's arity, as [`arity`] gives it.
pub(crate) fn call_with_arity(
    name: &str,
    want: usize,
    args: &[Value],
    logs: &mut Vec<String>,
) -> Result<Value, LangError> {
    if args.len() != want {
        return Err(err(format!(
            "Function `{name}` expects {want} argument(s), got {}",
            args.len()
        )));
    }
    match name {
        JSON_FN => {
            let mut out = String::new();
            python_json(&args[0], &mut out)?;
            Ok(Value::Str(crate::Text::from(out)))
        }
        STR_FN | REPR_FN => {
            if args[0].contains_secret() {
                args[0].to_observable_string(name)?;
            }
            let mut out = String::new();
            python_text(&args[0], name == REPR_FN, &mut out);
            Ok(Value::Str(crate::Text::from(out)))
        }
        OUT_FN => {
            match crate::pybytes::of(&args[0]) {
                // What another program printed, passed on.
                Some(data) => write(logs, &String::from_utf8_lossy(&data)),
                None => write(logs, text(&args[0], "sys.stdout.write")?),
            }
            Ok(Value::Unit)
        }
        ERR_FN => {
            let data = crate::pybytes::of(&args[0]);
            let line = match &data {
                Some(data) => &data[..],
                None => text(&args[0], "sys.stderr.write")?.as_bytes(),
            };
            #[cfg(not(target_arch = "wasm32"))]
            {
                use std::io::Write;
                let _ = std::io::stderr().write_all(line);
                crate::disk::said();
            }
            let _ = line;
            Ok(Value::Unit)
        }
        ARGV_FN => Ok(Value::list(
            program_args()
                .unwrap_or_default()
                .into_iter()
                .map(|s| Value::Str(s.into()))
                .collect(),
        )),
        EXIT_FN => {
            let status = match &args[0] {
                Value::Unit => 0,
                Value::Int(n) => (*n & 0xff) as i32,
                Value::Bool(b) => i32::from(*b),
                // `sys.exit("message")`: the message on the error stream, status 1.
                other => {
                    let message = other.to_observable_string("sys.exit")?;
                    #[cfg(not(target_arch = "wasm32"))]
                    eprintln!("{message}");
                    let _ = message;
                    1
                }
            };
            Err(err(format!("{EXIT_PREFIX}{status}")))
        }
        STDIN_FN => {
            // 0: all that is left; 1: one line with its end (empty at the end of input);
            // 2: one line without its end, an error at the end of input (`input()`).
            let mode = match &args[0] {
                Value::Int(m) => *m,
                _ => 0,
            };
            let what = if mode == 2 { "input()" } else { "sys.stdin" };
            if program_args().is_none() {
                return Err(no_input(what));
            }
            crate::pysys::told("stdin", &args[..1], || read_stdin(mode, what))
        }
        EXISTS_FN => {
            let path = text(&args[0], "os.path.exists")?;
            crate::tools::files_allowed("os.path.exists", path)?;
            #[cfg(not(target_arch = "wasm32"))]
            return crate::tape::around(crate::tape::Ask::Look, "exists", &args[..1], || {
                let there = crate::disk::is_dir(std::path::Path::new(path)).is_some();
                Ok(Value::Bool(there))
            });
            #[cfg(target_arch = "wasm32")]
            Ok(Value::Bool(false))
        }
        APPEND_FN => {
            let path = text(&args[0], "write")?;
            let data = crate::pybytes::of(&args[1]);
            let added = match &data {
                Some(data) => &data[..],
                None => text(&args[1], "write")?.as_bytes(),
            };
            crate::tools::files_allowed("write", path)?;
            #[cfg(not(target_arch = "wasm32"))]
            crate::tape::around(crate::tape::Ask::Change, "append", &args[..2], || {
                crate::disk::append(std::path::Path::new(path), added)
                    .map(|()| Value::Unit)
                    .map_err(|e| err(format!("write failed for `{path}`: {e}")))
            })?;
            let _ = added;
            Ok(Value::Unit)
        }
        ORD_FN => {
            let s = text(&args[0], "ord")?;
            let mut chars = s.chars();
            match (chars.next(), chars.next()) {
                (Some(c), None) => Ok(Value::Int(c as i64)),
                _ => Err(err(format!(
                    "`ord` needs a text of one character, found one of {}",
                    s.chars().count()
                ))),
            }
        }
        CHR_FN => match &args[0] {
            Value::Int(n) => u32::try_from(*n)
                .ok()
                .and_then(char::from_u32)
                .map(|c| Value::Str(crate::Text::from(c)))
                .ok_or_else(|| err(format!("`chr`: {n} is not a character's number"))),
            other => Err(err(format!(
                "`chr` needs an Int, found {}",
                crate::stdlib::type_name(other)
            ))),
        },
        BOR_FN | BAND_FN | BXOR_FN => bits(name, &args[0], &args[1]),
        IXOR_FN => match (&args[0], &args[1]) {
            (Value::Map(a), Value::Map(b)) if a.is_set() && b.is_set() => {
                let mut held = args[0].clone();
                if let Value::Map(m) = &mut held {
                    let same = std::sync::Arc::ptr_eq(a, b);
                    crate::value::to_change(m).symmetric_difference_update(b, same);
                }
                Ok(held)
            }
            _ => bits(BXOR_FN, &args[0], &args[1]),
        },
        FIRSTKEY_FN => match &args[0] {
            Value::Map(m) => Ok(Value::list(
                m.first_walked()
                    .map(|k| crate::map_keys::value_of(k.as_str()))
                    .into_iter()
                    .collect(),
            )),
            other => Err(err(format!(
                "`{FIRSTKEY_FN}` needs a map, found {}",
                crate::stdlib::type_name(other)
            ))),
        },
        IAND_FN => match (&args[0], &args[1]) {
            (Value::Map(a), Value::Map(b)) if a.is_set() && b.is_set() => {
                let both = bits(BAND_FN, &args[0], &args[1])?;
                let mut held = args[0].clone();
                if let (Value::Map(m), Value::Map(both)) = (&mut held, &both) {
                    crate::value::to_change(m).take_body(both);
                }
                Ok(held)
            }
            _ => bits(BAND_FN, &args[0], &args[1]),
        },
        WHY_FN => Ok(crate::why::take(args, logs.len())),
        WHAT_FN => Ok(Value::Str(crate::Text::from(kind_name(&args[0])))),
        CATCHQ_FN => Ok(Value::Int(match (&args[0], &args[1], &args[2]) {
            (Value::Str(t), Value::Str(kinds), Value::Str(table)) => {
                catches(t.as_str(), kinds.as_str(), table.as_str())
            }
            _ => 2,
        })),
        DICTOF_FN => Ok(dict_of(&args[0]).map_or(Value::Bool(false), Value::map)),
        ZIPDICT_FN => Ok(zip_dict(&args[0], &args[1]).map_or(Value::Bool(false), Value::map)),
        TUPLE_FN => Ok(match &args[0] {
            Value::List(l) => Value::List(l.clone().into_tuple(true)),
            other => Value::List(
                crate::value::List::new(crate::stdlib::iteration_items(other.clone())?)
                    .into_tuple(true),
            ),
        }),
        SET_FN => {
            let mut set = crate::Dict::of_kind(Kind::Set);
            match &args[0] {
                Value::Map(m) if m.is_set() => set = m.set_copy(Kind::Set),
                Value::Map(m) => {
                    set.room_for(m);
                    m.keys().for_each(|k| set.put(k, Value::Bool(true)));
                }
                other => {
                    // Each key searched for once; one already there keeps its place.
                    let items = crate::stdlib::iteration_items(other.clone())?;
                    // Whole numbers that only go up (or only down), as from a `range`: no two
                    // are the same, so none is searched for.
                    if items.len() > 1 {
                        let ns: Option<Vec<i64>> = items
                            .iter()
                            .map(|v| match v {
                                Value::Int(n) => Some(*n),
                                _ => None,
                            })
                            .collect();
                        if let Some(ns) = ns {
                            let up = ns.windows(2).all(|w| w[0] < w[1]);
                            if up || ns.windows(2).all(|w| w[0] > w[1]) {
                                set.extend_new_ints(&ns, Value::Bool(true));
                                return Ok(Value::Map(std::sync::Arc::new(set)));
                            }
                        }
                    }
                    set.reserve_empty(items.len());
                    for v in items {
                        match v {
                            Value::Int(n) => set.put_int(n, Value::Bool(true)),
                            v => set.put(&crate::map_keys::key_text(&v)?, Value::Bool(true)),
                        }
                    }
                }
            }
            Ok(Value::Map(std::sync::Arc::new(set)))
        }
        MARK_FN => match (&args[0], &args[1]) {
            (Value::Map(m), Value::Str(kind)) => {
                let mut out = (**m).clone();
                out.set_kind(if kind.as_str() == "Counter" {
                    Kind::Counter
                } else {
                    Kind::Frozen
                });
                Ok(Value::Map(std::sync::Arc::new(out)))
            }
            (other, _) => Err(err(format!(
                "internal: {} is no map",
                crate::stdlib::type_name(other)
            ))),
        },
        IS_FN => Ok(Value::Bool(match (&args[0], &args[1]) {
            // A member of an Enum is made where it is named: each name of it is the one.
            (Value::Model(a), Value::Model(b)) => {
                a.same(b) || a.name() == "__pl_enum_Member" && a == b
            }
            (a @ (Value::List(_) | Value::Map(_)), b @ (Value::List(_) | Value::Map(_))) => {
                crate::interpreter::same_collection(a, b)
            }
            (a, b) => a == b,
        })),
        DDICT_FN => match &args[0] {
            Value::Map(m) => {
                let mut out = (**m).clone();
                out.set_default(args[1].clone());
                Ok(Value::Map(std::sync::Arc::new(out)))
            }
            other => Err(err(format!(
                "TypeError: `defaultdict` starts from a dict, found {}",
                crate::stdlib::type_name(other)
            ))),
        },
        DDNEW_FN => Ok(Value::list(match &args[0] {
            Value::Map(m) if m.kind() == Kind::Dict => {
                let key = crate::map_keys::key_of(&args[1])?;
                match m.contains_key(&key) {
                    true => Vec::new(),
                    false => m.made().into_iter().collect(),
                }
            }
            _ => Vec::new(),
        })),
        FILL_FN => match (&args[0], &args[1]) {
            (Value::List(xs), Value::List(ys)) => {
                let new = ys.items().clone();
                // The argument is one more name of the list the program holds.
                *xs.clone().items_mut() = new;
                Ok(Value::Unit)
            }
            (other, _) => Err(err(format!(
                "Only a list can be sorted or changed in part, found {}",
                crate::stdlib::type_name(other)
            ))),
        },
        SETSLICE_FN => set_slice(&args[0], &args[1], &args[2], &args[3]),
        RX_FIND => crate::pyre::find(&args[0], &args[1], &args[2], &args[3]),
        RX_FINDALL => crate::pyre::findall(&args[0], &args[1], &args[2]),
        RX_FINDITER => crate::pyre::finditer(&args[0], &args[1], &args[2], &args[3]),
        RX_SUB | RX_SUBN => crate::pyre::sub(
            &args[0],
            &args[1],
            &args[2],
            &args[3],
            &args[4],
            name == RX_SUBN,
        ),
        RX_SPLIT => crate::pyre::split(&args[0], &args[1], &args[2], &args[3]),
        RX_COMPILE => crate::pyre::compile(&args[0], &args[1]),
        RX_ESCAPE => crate::pyre::escape(&args[0]),
        FMT_FN => match &args[1] {
            Value::Str(spec) => {
                if args[0].contains_secret() {
                    return Err(LangError::SecretLeak(
                        "Cannot pass a secret value to a library function".into(),
                    ));
                }
                crate::pyfmt::format(&args[0], spec).map(|s| Value::Str(crate::Text::from(s)))
            }
            other => Err(err(format!(
                "TypeError: `format` needs a text, found {}",
                crate::stdlib::type_name(other)
            ))),
        },
        PCT_FN => match &args[0] {
            Value::Str(text) => {
                if args[1].contains_secret() {
                    return Err(LangError::SecretLeak(
                        "Cannot pass a secret value to a library function".into(),
                    ));
                }
                crate::pyfmt::percent(text.as_str(), &args[1])
                    .map(|s| Value::Str(crate::Text::from(s)))
            }
            other => Err(err(format!(
                "TypeError: `%` needs a text, found {}",
                crate::stdlib::type_name(other)
            ))),
        },
        RANDOM_FN => crate::pysys::random_unit(),
        BELOW_FN => crate::pysys::random_below(&args[0]),
        RX_METHOD => crate::pyre::match_method(&args[0], &args[1], &args[2]),
        RX_GROUP => crate::pyre::match_group(&args[0], &args[1]),
        SETSTEP_FN => set_step(&args[0], &args[1], &args[2], &args[3], &args[4]),
        MOD_FN => python_mod(&args[0], &args[1]),
        KEY2_FN | KEY3_FN => Ok(cache_key(args)),
        STRIP_FN | LSTRIP_FN | RSTRIP_FN => strip(name, &args[0], &args[1]),
        BISECTL_FN | BISECTR_FN => bisect(name == BISECTR_FN, &args[0], &args[1]),
        DIVMOD_FN => divmod(&args[0], &args[1]),
        PARTITION_FN | RPARTITION_FN => partition(name == RPARTITION_FN, &args[0], &args[1]),
        REPLACEN_FN => replace_n(args),
        SPLITN_FN | RSPLITN_FN => split_n(name == RSPLITN_FN, args),
        FINDFROM_FN | COUNTFROM_FN => find_from(name == COUNTFROM_FN, args),
        FLOORDIV_FN => python_floordiv(&args[0], &args[1]),
        TITLE_FN | SWAPCASE_FN | CAPITALIZE_FN => recase(name, &args[0]),
        ISTITLE_FN => istitle(&args[0]),
        ZFILL_FN | CENTER_FN | LJUST_FN | RJUST_FN => pad(name, args),
        FDIV_FN => python_fdiv(&args[0], &args[1]),
        GENB_FN => GEN_BUDGET.with(|b| match b.replace(0) {
            0 => Err(err(ENDLESS_UNASKED.to_string())),
            n => Ok(Value::Int(n)),
        }),
        SETGENB_FN => {
            if let Value::Int(n) = args[0] {
                GEN_BUDGET.with(|b| b.set(n.max(1)));
            }
            Ok(Value::Unit)
        }
        SHL_FN | SHR_FN => match (&args[0], &args[1]) {
            (Value::Int(a), Value::Int(n)) if (0..64).contains(n) => {
                Ok(Value::Int(if name == SHL_FN {
                    match a.checked_shl(*n as u32).filter(|r| r >> *n == *a) {
                        Some(r) => r,
                        None => return big_shift(name, &args[0], *n),
                    }
                } else {
                    a >> n
                }))
            }
            (Value::Big(_), Value::Int(n)) if *n >= 0 => big_shift(name, &args[0], *n),
            (Value::Int(_), Value::Int(n)) if *n >= 64 => {
                if name == SHL_FN {
                    big_shift(name, &args[0], *n)
                } else {
                    Ok(Value::Int(if let Value::Int(a) = &args[0] {
                        if *a < 0 {
                            -1
                        } else {
                            0
                        }
                    } else {
                        0
                    }))
                }
            }
            (a, n) => Err(LangError::RuntimeError(format!(
                "`{}` takes a whole number and a count that is not negative, found {} and {}",
                if name == SHL_FN { "<<" } else { ">>" },
                crate::stdlib::type_name(a),
                crate::stdlib::type_name(n)
            ))),
        },
        crate::pysys::SYS_FN | crate::pysys::LIB_FN => crate::pysys::call(name, args),
        ORDER_FN => {
            crate::dict::set_insertion_order(true);
            Ok(Value::Unit)
        }
        NOW_FN => crate::pysys::told("now", &[], || {
            #[cfg(not(target_arch = "wasm32"))]
            let seconds = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs_f64())
                .unwrap_or(0.0);
            #[cfg(target_arch = "wasm32")]
            let seconds = 0.0;
            Ok(Value::Float(seconds))
        }),
        _ => Err(LangError::UnknownSymbol(name.to_string())),
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn read_stdin(mode: i64, what: &str) -> Result<Value, LangError> {
    use std::io::{BufRead, Read};
    let mut out = String::new();
    let n = match read_copy(mode == 0) {
        Some(Ok(text)) => {
            out = text;
            out.len()
        }
        Some(Err(e)) => return Err(err(format!("`{what}` could not read standard input: {e}"))),
        None => {
            let stdin = std::io::stdin();
            let read = if mode == 0 {
                stdin.lock().read_to_string(&mut out)
            } else {
                stdin.lock().read_line(&mut out)
            };
            read.map_err(|e| err(format!("`{what}` could not read standard input: {e}")))?
        }
    };
    if mode == 2 {
        if n == 0 {
            return Err(err(
                "`input()`: standard input has no more lines (EOFError)".to_string(),
            ));
        }
        if out.ends_with('\n') {
            out.pop();
            if out.ends_with('\r') {
                out.pop();
            }
        }
    }
    Ok(Value::Str(crate::Text::from(out)))
}

#[cfg(target_arch = "wasm32")]
fn read_stdin(_mode: i64, what: &str) -> Result<Value, LangError> {
    Err(no_input(what))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_written_in_pieces_is_one_line() {
        reset();
        let mut logs = Vec::new();
        write(&mut logs, "a");
        write(&mut logs, "b\n");
        write(&mut logs, "c\nd\n");
        write(&mut logs, "\n");
        write(&mut logs, "e");
        assert_eq!(logs, ["ab", "c", "d", "", "e"]);
        assert!(close_line(&mut logs, "f"));
        assert_eq!(logs.last().map(String::as_str), Some("ef"));
        assert!(!close_line(&mut logs, "g"));
        assert!(!take_line_open());
    }

    #[test]
    fn the_status_of_a_run_that_ended_itself_is_read_back() {
        let e = call_with_arity(EXIT_FN, 1, &[Value::Int(3)], &mut Vec::new()).unwrap_err();
        assert_eq!(exit_status(&e), Some(3));
        assert_eq!(exit_status(&err("other".into())), None);
    }
}

/// `v` as Python's `str` (or with `repr`, Python's `repr`) shows it.
pub(crate) fn python_text(v: &Value, repr: bool, out: &mut String) {
    use std::fmt::Write;
    // A list that holds itself, a child that knows its parent: shown once.
    if let Some(at) = crate::value::address(v) {
        let inside = SHOWING.with(|s| {
            let mut s = s.borrow_mut();
            let inside = s.contains(&at);
            s.push(at);
            inside
        });
        if inside {
            match v {
                Value::List(l) if l.is_tuple() => out.push_str("(...)"),
                Value::List(_) => out.push_str("[...]"),
                Value::Map(_) => out.push_str("{...}"),
                Value::Model(r) => {
                    let _ = write!(out, "{}(...)", r.name());
                }
                _ => {}
            }
        } else {
            python_shown(v, repr, out);
        }
        SHOWING.with(|s| s.borrow_mut().pop());
        return;
    }
    python_shown(v, repr, out);
}

thread_local! {
    /// The collections being written, outermost first.
    static SHOWING: std::cell::RefCell<Vec<usize>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Begins to write the collection kept at `at`; `false` when it is being written already.
pub(crate) fn showing(at: usize) -> bool {
    SHOWING.with(|s| {
        let mut s = s.borrow_mut();
        let new = !s.contains(&at);
        if new {
            s.push(at);
        }
        new
    })
}

/// The collection begun last is written.
pub(crate) fn shown_whole() {
    SHOWING.with(|s| {
        s.borrow_mut().pop();
    });
}

fn python_shown(v: &Value, repr: bool, out: &mut String) {
    use std::fmt::Write;
    match v {
        Value::Bool(true) => out.push_str("True"),
        Value::Bool(false) => out.push_str("False"),
        Value::Unit => out.push_str("None"),
        Value::Int(n) => {
            let _ = write!(out, "{n}");
        }
        Value::Float(x) => out.push_str(&python_float(*x)),
        Value::Str(s) if repr => python_quote(s, out),
        Value::Str(s) => out.push_str(s),
        Value::List(items) if items.shape().is_bytes() => crate::pybytes::show(items, out),
        Value::List(items) => {
            out.push(if items.is_tuple() { '(' } else { '[' });
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                python_text(&item, true, out);
            }
            if items.is_tuple() && items.len() == 1 {
                out.push(',');
            }
            out.push(if items.is_tuple() { ')' } else { ']' });
        }
        Value::Map(map) if map.is_set() => {
            let frozen = map.kind() == Kind::Frozen;
            if frozen {
                out.push_str("frozenset(");
            }
            if !map.is_empty() {
                out.push('{');
                for (i, k) in map.keys().enumerate() {
                    if i > 0 {
                        out.push_str(", ");
                    }
                    python_text(&crate::map_keys::value_of(k), true, out);
                }
                out.push('}');
            } else if !frozen {
                out.push_str("set()");
            }
            if frozen {
                out.push(')');
            }
        }
        Value::Map(map) if map.kind() == Kind::Counter => {
            // The most common first, as `Counter` shows itself.
            let mut entries: Vec<_> = map.iter().collect();
            entries.sort_by(|a, b| match (b.1, a.1) {
                (Value::Int(x), Value::Int(y)) => x.cmp(y),
                _ => std::cmp::Ordering::Equal,
            });
            out.push_str("Counter(");
            if !entries.is_empty() {
                out.push('{');
                for (i, (k, item)) in entries.into_iter().enumerate() {
                    if i > 0 {
                        out.push_str(", ");
                    }
                    python_text(&crate::map_keys::value_of(k), true, out);
                    out.push_str(": ");
                    python_text(item, true, out);
                }
                out.push('}');
            }
            out.push(')');
        }
        Value::Map(map) => {
            out.push('{');
            for (i, (k, item)) in map.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                if crate::map_keys::is_plain(k) {
                    python_quote(k, out);
                } else {
                    python_text(&crate::map_keys::value_of(k), true, out);
                }
                out.push_str(": ");
                python_text(item, true, out);
            }
            out.push('}');
        }
        Value::Model(record) => {
            out.push_str(record.name());
            out.push('(');
            for (i, (k, item)) in crate::pysys::fields_in_order(record).iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                out.push_str(k);
                out.push('=');
                python_text(item, true, out);
            }
            out.push(')');
        }
        other => {
            let _ = write!(out, "{other}");
        }
    }
}

/// `v` as Python's `json.dumps` writes it: `, ` and `: ` between items, every character
/// outside ASCII as `\uXXXX`.
pub(crate) fn python_json(v: &Value, out: &mut String) -> Result<(), LangError> {
    once(v, || python_json_value(v, out))
}

/// Runs `write` for a collection that is not being written already.
pub(crate) fn once(
    v: &Value,
    write: impl FnOnce() -> Result<(), LangError>,
) -> Result<(), LangError> {
    let Some(at) = crate::value::address(v) else {
        return write();
    };
    let inside = SHOWING.with(|s| {
        let mut s = s.borrow_mut();
        let inside = s.contains(&at);
        s.push(at);
        inside
    });
    let done = if inside {
        Err(err("ValueError: Circular reference detected".to_string()))
    } else {
        write()
    };
    SHOWING.with(|s| s.borrow_mut().pop());
    done
}

pub(crate) fn python_json_value(v: &Value, out: &mut String) -> Result<(), LangError> {
    use std::fmt::Write;
    match v {
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Unit => out.push_str("null"),
        Value::Int(n) => {
            let _ = write!(out, "{n}");
        }
        Value::Big(b) => {
            let _ = write!(out, "{b}");
        }
        Value::Float(x) if x.is_nan() => out.push_str("NaN"),
        Value::Float(x) if x.is_infinite() => {
            out.push_str(if *x > 0.0 { "Infinity" } else { "-Infinity" })
        }
        Value::Float(x) => out.push_str(&python_float(*x)),
        Value::Str(s) => json_quote(s, out),
        Value::Map(m) if m.is_set() => {
            return Err(err(format!(
                "TypeError: Object of type {} is not JSON serializable",
                kind_name(v)
            )))
        }
        Value::List(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                python_json(&item, out)?;
            }
            out.push(']');
        }
        Value::Map(map) => {
            out.push('{');
            for (i, (k, item)) in map.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                json_quote(&json_key(k), out);
                out.push_str(": ");
                python_json(item, out)?;
            }
            out.push('}');
        }
        other => {
            return Err(err(format!(
                "json.dumps cannot write a value of type {}",
                crate::stdlib::type_name(other)
            )))
        }
    }
    Ok(())
}

/// A map's key as `json.dumps` writes it: `true`, `null`, numbers as text.
pub(crate) fn json_key(k: &crate::Text) -> String {
    if crate::map_keys::is_plain(k) {
        return k.to_string();
    }
    match crate::map_keys::value_of(k) {
        Value::Bool(b) => b.to_string(),
        Value::Unit => "null".to_string(),
        other => {
            let mut shown = String::new();
            python_text(&other, false, &mut shown);
            shown
        }
    }
}

pub(crate) fn json_quote(s: &str, out: &mut String) {
    use std::fmt::Write;
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 || (c as u32) > 0x7e => {
                let mut units = [0u16; 2];
                for unit in c.encode_utf16(&mut units) {
                    let _ = write!(out, "\\u{unit:04x}");
                }
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

/// A text as Python's `repr` writes it: in single quotes unless it holds one and no double.
fn python_quote(s: &str, out: &mut String) {
    let quote = if s.contains('\'') && !s.contains('"') {
        '"'
    } else {
        '\''
    };
    out.push(quote);
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            c if c == quote => {
                out.push('\\');
                out.push(c);
            }
            c if (c as u32) < 0x20 || c as u32 == 0x7f => {
                out.push_str(&format!("\\x{:02x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push(quote);
}

/// Python's choice between two shortest spellings that read back the same: when `x` lies
/// exactly halfway between them, the one whose last digit is even. Rust's `{:e}` takes the
/// upper one (`1013309916158341.25` is `…341.3` there, `…341.2` in Python). Only an odd last
/// digit can be the wrong one, and only when the exact value of `x` has one digit more,
/// a 5 (`halfway_digits`).
fn to_even(a: f64, digits: &mut String, exp: i32) {
    let n = digits.len();
    let last = digits.as_bytes()[n - 1];
    if (last - b'0') % 2 == 0 || halfway_digits(a) != Some(n + 1) {
        return;
    }
    let mut lower = digits.clone().into_bytes();
    lower[n - 1] -= 1;
    let lower = String::from_utf8(lower).unwrap_or_default();
    let text = format!("{}.{}e{}", &lower[..1], &lower[1..], exp);
    if text.parse::<f64>().ok() == Some(a) {
        *digits = lower;
    }
}

/// How many significant digits the exact value of `a` (finite, positive) has, when it has at
/// most 19 and the last of them is a 5; `None` otherwise. `a = m × 2^e` with `m` odd: below
/// one its exact value is `m × 5^-e` over a power of ten, a whole number gets its digits
/// without the trailing zeros. Values past 2^127 are not looked at (none of them is halfway
/// between two numbers of 18 digits or fewer that a double can tell apart).
fn halfway_digits(a: f64) -> Option<usize> {
    const LIMIT: u128 = 10_000_000_000_000_000_000;
    let bits = a.to_bits();
    let exp_bits = ((bits >> 52) & 0x7ff) as i32;
    let frac = bits & ((1u64 << 52) - 1);
    let (mut m, mut e) = if exp_bits == 0 {
        (frac, -1074)
    } else {
        (frac | (1u64 << 52), exp_bits - 1075)
    };
    if m == 0 {
        return None;
    }
    let tz = m.trailing_zeros();
    m >>= tz;
    e += tz as i32;
    let mut v = u128::from(m);
    if e >= 0 {
        if 64 - m.leading_zeros() as i32 + e > 127 {
            return None;
        }
        v <<= e;
        while v % 10 == 0 {
            v /= 10;
        }
    } else {
        for _ in 0..-e {
            v = v.checked_mul(5).filter(|v| *v < LIMIT)?;
        }
    }
    if v >= LIMIT || v % 10 != 5 {
        return None;
    }
    Some(v.to_string().len())
}

/// A `Float` as Python's `repr` writes it: the shortest digits that read back the same, with
/// `.0` on a whole number, and powers of ten from `1e+16` and below `1e-04`.
pub(crate) fn python_float(x: f64) -> String {
    if x.is_nan() {
        return "nan".into();
    }
    if x.is_infinite() {
        return if x > 0.0 { "inf".into() } else { "-inf".into() };
    }
    if x == 0.0 {
        return if x.is_sign_negative() {
            "-0.0".into()
        } else {
            "0.0".into()
        };
    }
    // `{:e}` gives the shortest digits: `1.5e2`, `3e-1`, `-1.2345e20`.
    let sci = format!("{x:e}");
    let (mantissa, exp) = sci.split_once('e').unwrap_or((&sci, "0"));
    let exp: i32 = exp.parse().unwrap_or(0);
    let negative = mantissa.starts_with('-');
    let mut digits: String = mantissa.chars().filter(char::is_ascii_digit).collect();
    to_even(x.abs(), &mut digits, exp);
    let mut out = String::new();
    if negative {
        out.push('-');
    }
    if (-4..16).contains(&exp) {
        let point = exp + 1;
        if point <= 0 {
            out.push_str("0.");
            out.push_str(&"0".repeat((-point) as usize));
            out.push_str(&digits);
        } else if point as usize >= digits.len() {
            out.push_str(&digits);
            out.push_str(&"0".repeat(point as usize - digits.len()));
            out.push_str(".0");
        } else {
            out.push_str(&digits[..point as usize]);
            out.push('.');
            out.push_str(&digits[point as usize..]);
        }
    } else {
        out.push_str(&digits[..1]);
        if digits.len() > 1 {
            out.push('.');
            out.push_str(&digits[1..]);
        }
        out.push('e');
        out.push(if exp < 0 { '-' } else { '+' });
        out.push_str(&format!("{:02}", exp.abs()));
    }
    out
}

#[cfg(test)]
mod python_text_tests {
    use super::*;

    #[test]
    fn floats_and_texts_read_as_python_writes_them() {
        for (x, want) in [
            (3.0, "3.0"),
            (0.1 + 0.2, "0.30000000000000004"),
            (1e16, "1e+16"),
            (1e15, "1000000000000000.0"),
            (0.0001, "0.0001"),
            (0.00001, "1e-05"),
            (-2.5, "-2.5"),
            (123456.789, "123456.789"),
            (1.5e-7, "1.5e-07"),
            (-0.0, "-0.0"),
            (2e300, "2e+300"),
        ] {
            assert_eq!(python_float(x), want);
        }
        let mut out = String::new();
        python_text(
            &Value::list(vec![
                Value::Str("it's".into()),
                Value::Str("a\nb".into()),
                Value::Bool(true),
                Value::Unit,
                Value::Float(1.0),
            ]),
            false,
            &mut out,
        );
        assert_eq!(out, "[\"it's\", 'a\\nb', True, None, 1.0]");
    }
}

/// The keys of a set's values where they have one (texts, numbers, lists of those), for a
/// test of membership that does not walk the whole set.
fn keys_of(items: &[Value]) -> Option<std::collections::HashSet<String>> {
    items
        .iter()
        .map(|v| crate::map_keys::key_of(v).ok().map(|k| k.into_owned()))
        .collect()
}

fn member(v: &Value, items: &[Value], keys: &Option<std::collections::HashSet<String>>) -> bool {
    match (keys, crate::map_keys::key_of(v)) {
        (Some(keys), Ok(k)) => keys.contains(k.as_ref()),
        _ => items.iter().any(|x| x == v),
    }
}

/// `a | b`, `a & b`, `a ^ b`.
/// `xs[a:b] = ys`: bounds as Python reads them (`()` open, below 0 from the end, clamped).
fn set_slice(xs: &Value, a: &Value, b: &Value, ys: &Value) -> Result<Value, LangError> {
    let Value::List(list) = xs else {
        return Err(err(format!(
            "Only a list takes `xs[a:b] = ..`, found {}",
            crate::stdlib::type_name(xs)
        )));
    };
    let items = list.to_vec();
    let len = items.len() as i64;
    let bound = |v: &Value, open: i64| -> Result<usize, LangError> {
        let n = match v {
            Value::Unit => open,
            Value::Int(n) if *n < 0 => (len + n).max(0),
            Value::Int(n) => (*n).min(len),
            other => {
                return Err(err(format!(
                    "A slice bound must be an Int, found {}",
                    crate::stdlib::type_name(other)
                )))
            }
        };
        Ok(n as usize)
    };
    let start = bound(a, 0)?;
    let end = bound(b, len)?.max(start);
    let new = crate::stdlib::iteration_items(ys.clone())?;
    let mut out = Vec::with_capacity(items.len() - (end - start) + new.len());
    out.extend_from_slice(&items[..start]);
    out.extend(new);
    out.extend_from_slice(&items[end..]);
    Ok(Value::list(out))
}

/// `xs[a:b:step] = ys`: the places Python's slice takes, each given the next element.
fn set_step(
    xs: &Value,
    a: &Value,
    b: &Value,
    step: &Value,
    ys: &Value,
) -> Result<Value, LangError> {
    let step = match step {
        Value::Unit => 1,
        Value::Int(0) => return Err(err("A slice step cannot be 0".to_string())),
        Value::Int(n) => *n,
        other => {
            return Err(err(format!(
                "A slice step must be an Int, found {}",
                crate::stdlib::type_name(other)
            )))
        }
    };
    if step == 1 {
        return set_slice(xs, a, b, ys);
    }
    let Value::List(list) = xs else {
        return Err(err(format!(
            "Only a list takes `xs[a:b:step] = ..`, found {}",
            crate::stdlib::type_name(xs)
        )));
    };
    let mut items = list.to_vec();
    let len = items.len() as i64;
    let bound = |v: &Value, open: i64| -> Result<i64, LangError> {
        match v {
            Value::Unit => Ok(open),
            Value::Int(n) => {
                let n = if *n < 0 { n + len } else { *n };
                Ok(if step > 0 {
                    n.clamp(0, len)
                } else {
                    n.clamp(-1, len - 1)
                })
            }
            other => Err(err(format!(
                "A slice bound must be an Int, found {}",
                crate::stdlib::type_name(other)
            ))),
        }
    };
    let (start, stop) = if step > 0 {
        (bound(a, 0)?, bound(b, len)?)
    } else {
        (bound(a, len - 1)?, bound(b, -1)?)
    };
    let mut places = Vec::new();
    let mut i = start;
    while (step > 0 && i < stop) || (step < 0 && i > stop) {
        places.push(i as usize);
        i += step;
    }
    let new = crate::stdlib::iteration_items(ys.clone())?;
    if new.len() != places.len() {
        return Err(err(format!(
            "attempt to assign sequence of size {} to extended slice of size {}",
            new.len(),
            places.len()
        )));
    }
    for (at, v) in places.into_iter().zip(new) {
        items[at] = v;
    }
    Ok(Value::list(items))
}

/// `a % b` by Python's rules: the remainder takes the sign of `b`; a text on the left is a
/// format.
/// Python's `a // b` of two numbers, one of them a `Float`: CPython's `float_floor_div`,
/// whose result is a whole number however far `a - a % b` is from one in 64 bits.
fn python_fdiv(a: &Value, b: &Value) -> Result<Value, LangError> {
    let float = |v: &Value| match v {
        Value::Float(x) => Some(*x),
        Value::Int(n) => Some(*n as f64),
        Value::Bool(b) => Some(f64::from(u8::from(*b))),
        _ => None,
    };
    match (float(a), float(b)) {
        (Some(x), Some(y)) if matches!(a, Value::Float(_)) || matches!(b, Value::Float(_)) => {
            if y == 0.0 {
                return Err(err(
                    "ZeroDivisionError: float floor division by zero".to_string()
                ));
            }
            Ok(Value::Float(float_floor_div(x, y)))
        }
        _ => crate::value::eval_arith("/", a.clone(), b.clone()),
    }
}

/// [`FLOORDIV_FN`]: Python's `a // b`. Whole numbers divide with the quotient rounded down;
/// a Float on a side takes CPython's float floor division; a value Python cannot divide stops
/// with its `TypeError`; anything else (a library class) divides as the program's `/` does.
fn python_floordiv(a: &Value, b: &Value) -> Result<Value, LangError> {
    // An Ahsare program's `//` keeps Ahsare's words and kinds.
    let python = crate::dict::python_rules_running();
    let by_zero = |words: &str| {
        err(if python {
            format!("ZeroDivisionError: {words}")
        } else {
            "Division by zero".to_string()
        })
    };
    let whole = |v: &Value| match v {
        Value::Int(n) => Some(*n),
        Value::Bool(b) if python => Some(i64::from(*b)),
        _ => None,
    };
    if let (Some(x), Some(y)) = (whole(a), whole(b)) {
        if y == 0 {
            return Err(by_zero("integer division or modulo by zero"));
        }
        if let (Some(q), Some(r)) = (x.checked_div(y), x.checked_rem(y)) {
            return Ok(Value::Int(if r != 0 && (r < 0) != (y < 0) {
                q - 1
            } else {
                q
            }));
        }
    }
    let number = |v: &Value| {
        matches!(v, Value::Int(_) | Value::Big(_) | Value::Float(_))
            || (python && matches!(v, Value::Bool(_)))
    };
    if number(a) && number(b) {
        let float = matches!(a, Value::Float(_)) || matches!(b, Value::Float(_));
        let zero = match b {
            Value::Int(0) | Value::Bool(false) => true,
            Value::Float(f) => *f == 0.0,
            _ => false,
        };
        if zero {
            return Err(by_zero(if float {
                "float floor division by zero"
            } else {
                "integer division or modulo by zero"
            }));
        }
        if float {
            let as_float = |v: &Value| match v {
                Value::Big(n) => crate::value::big_to_float(n).map(Value::Float),
                other => Ok(other.clone()),
            };
            return python_fdiv(&as_float(a)?, &as_float(b)?);
        }
        // Whole numbers past 64 bits: `(a - a % b) / b` is exact.
        let m = python_mod(a, b)?;
        return crate::value::eval_arith(
            "/",
            crate::value::eval_arith("-", a.clone(), m)?,
            b.clone(),
        );
    }
    let plain = |v: &Value| {
        matches!(
            v,
            Value::Int(_)
                | Value::Big(_)
                | Value::Float(_)
                | Value::Bool(_)
                | Value::Str(_)
                | Value::List(_)
                | Value::Map(_)
                | Value::Unit
        )
    };
    if python && plain(a) && plain(b) {
        return Err(err(format!(
            "TypeError: unsupported operand type(s) for //: '{}' and '{}'",
            kind_name(a),
            kind_name(b)
        )));
    }
    // A class of the library (a `Decimal`): its `/`, rounded down as the prelude did.
    let q = crate::value::eval_arith("/", a.clone(), b.clone())?;
    if matches!(q, Value::Float(_)) {
        return python_fdiv(a, b);
    }
    let r = crate::value::eval_arith("%", a.clone(), b.clone())?;
    let below = |v: &Value| -> Result<bool, LangError> {
        Ok(matches!(
            crate::value::eval_cmp("<", v.clone(), Value::Int(0))?,
            Value::Bool(true)
        ))
    };
    let nonzero = matches!(
        crate::value::eval_cmp("!=", r, Value::Int(0))?,
        Value::Bool(true)
    );
    if nonzero && below(a)? != below(b)? {
        return crate::value::eval_arith("-", q, Value::Int(1));
    }
    Ok(q)
}

/// CPython's `_float_div_mod`, the quotient half.
pub(crate) fn float_floor_div(vx: f64, wx: f64) -> f64 {
    let m = vx % wx;
    let mut div = (vx - m) / wx;
    if m != 0.0 && (wx < 0.0) != (m < 0.0) {
        div -= 1.0;
    }
    if div != 0.0 {
        let mut fl = div.floor();
        if div - fl > 0.5 {
            fl += 1.0;
        }
        fl
    } else {
        0.0f64.copysign(vx / wx)
    }
}

fn python_mod(a: &Value, b: &Value) -> Result<Value, LangError> {
    if let Value::Str(t) = a {
        return crate::pyfmt::percent(t, b).map(|s| Value::Str(crate::Text::from(s)));
    }
    // Two values Python cannot take a remainder of: its words (docs/DESIGN_V187.md).
    let number = |v: &Value| {
        matches!(
            v,
            Value::Int(_) | Value::Big(_) | Value::Float(_) | Value::Bool(_)
        )
    };
    let plain = |v: &Value| {
        number(v)
            || matches!(
                v,
                Value::Str(_) | Value::List(_) | Value::Map(_) | Value::Unit
            )
    };
    if crate::dict::python_rules_running() && plain(a) && plain(b) && !(number(a) && number(b)) {
        return Err(err(format!(
            "TypeError: unsupported operand type(s) for %: '{}' and '{}'",
            kind_name(a),
            kind_name(b)
        )));
    }
    let r = crate::value::eval_arith("%", a.clone(), b.clone())?;
    let below = |v: &Value| match v {
        Value::Int(n) => Some(*n < 0),
        Value::Float(x) => Some(*x < 0.0),
        Value::Big(n) => Some(n.is_negative()),
        Value::Bool(_) => Some(false),
        _ => None,
    };
    let zero = matches!(r, Value::Int(0)) || matches!(r, Value::Float(x) if x == 0.0);
    match (below(&r), below(b)) {
        (Some(rn), Some(bn)) if !zero && rn != bn => crate::value::eval_arith("+", r, b.clone()),
        _ => Ok(match (r, b) {
            (Value::Float(_), Value::Float(y)) if zero => Value::Float(0f64.copysign(*y)),
            (Value::Float(_), Value::Int(y)) if zero => Value::Float(0f64.copysign(*y as f64)),
            (r, _) => r,
        }),
    }
}

/// `a << n` or `a >> n` past 64 bits: a whole number of any size (DESIGN_V89).
#[cold]
fn big_shift(name: &str, a: &Value, n: i64) -> Result<Value, LangError> {
    if !crate::dict::python_rules_running() {
        return Err(LangError::RuntimeError("Integer overflow".into()));
    }
    let a = crate::value::as_big(a).expect("a whole number");
    let n = n as u64;
    Ok(if name == SHL_FN {
        if a.is_zero() {
            crate::bigint::Big::from_i64(0)
        } else if n > 1 << 26 {
            return Err(LangError::RuntimeError("MemoryError".into()));
        } else {
            a.shl(n)
        }
    } else {
        a.shr(n)
    }
    .into_value())
}

pub(crate) fn both_counters(x: &crate::Dict, y: &crate::Dict) -> bool {
    x.kind() == Kind::Counter && y.kind() == Kind::Counter
}

/// `a + b`, `a - b`, `a | b`, `a & b` of two `Counter`s: what is counted more than zero times.
pub(crate) fn counters(sign: &str, x: &crate::Dict, y: &crate::Dict) -> Result<Value, LangError> {
    use crate::value::{eval_arith, eval_cmp};
    let more = |a: &Value, b: &Value| -> Result<bool, LangError> {
        Ok(matches!(
            eval_cmp(">", a.clone(), b.clone())?,
            Value::Bool(true)
        ))
    };
    let zero = Value::Int(0);
    let mut out = crate::Dict::of_kind(Kind::Counter);
    for (k, a) in x.iter() {
        let b = y.get(k).unwrap_or(&zero);
        let n = match sign {
            "+" | "-" => eval_arith(sign, a.clone(), b.clone())?,
            _ if more(a, b)? == (sign == "|") => a.clone(),
            _ => b.clone(),
        };
        if more(&n, &zero)? {
            out.put(k, n);
        }
    }
    if sign == "&" {
        return Ok(Value::Map(std::sync::Arc::new(out)));
    }
    for (k, b) in y.iter().filter(|(k, _)| !x.contains_key(k)) {
        let n = match sign {
            "-" => eval_arith("-", zero.clone(), b.clone())?,
            _ => b.clone(),
        };
        if more(&n, &zero)? {
            out.put(k, n);
        }
    }
    Ok(Value::Map(std::sync::Arc::new(out)))
}

fn bits(name: &str, a: &Value, b: &Value) -> Result<Value, LangError> {
    let sign = match name {
        BOR_FN => "|",
        BAND_FN => "&",
        _ => "^",
    };
    match (a, b) {
        (Value::Big(_), Value::Int(_) | Value::Big(_) | Value::Bool(_))
        | (Value::Int(_) | Value::Bool(_), Value::Big(_)) => {
            let (x, y) = (
                crate::value::as_big(a).expect("a whole number"),
                crate::value::as_big(b).expect("a whole number"),
            );
            Ok(x.bit_op(&y, sign.chars().next().unwrap_or('^'))
                .into_value())
        }
        (Value::Int(x), Value::Int(y)) => Ok(Value::Int(match sign {
            "|" => x | y,
            "&" => x & y,
            _ => x ^ y,
        })),
        (Value::Bool(x), Value::Bool(y)) => Ok(Value::Bool(match sign {
            "|" => *x | *y,
            "&" => *x & *y,
            _ => *x ^ *y,
        })),
        (Value::List(x), Value::List(y)) => {
            let xs = x.to_vec();
            let ys = y.to_vec();
            let in_x = keys_of(&xs);
            let in_y = keys_of(&ys);
            let mut out: Vec<Value> = Vec::new();
            match sign {
                "|" => {
                    out.extend(xs.iter().cloned());
                    out.extend(ys.iter().filter(|v| !member(v, &xs, &in_x)).cloned());
                }
                "&" => out.extend(xs.iter().filter(|v| member(v, &ys, &in_y)).cloned()),
                _ => {
                    out.extend(xs.iter().filter(|v| !member(v, &ys, &in_y)).cloned());
                    out.extend(ys.iter().filter(|v| !member(v, &xs, &in_x)).cloned());
                }
            }
            Ok(Value::list(out))
        }
        (Value::Map(x), Value::Map(y)) if x.is_set() && y.is_set() => {
            let mut out = crate::Dict::of_kind(x.kind());
            let on = || Value::Bool(true);
            // `s | s` and `s & s` are a copy.
            if std::sync::Arc::ptr_eq(x, y) && sign != "^" {
                return Ok(Value::Map(std::sync::Arc::new(x.set_copy(x.kind()))));
            }
            if sign == "&" {
                // The smaller one is walked, and asked of the other.
                let (few, many) = if x.len() < y.len() { (x, y) } else { (y, x) };
                if let Some(keys) = few.keys_hashed() {
                    // Each member once, with the hash it already has.
                    out.extend_absent(keys.filter(|&(k, h)| many.contains_hashed(k, h)), on());
                    return Ok(Value::Map(std::sync::Arc::new(out)));
                }
                for k in few.keys().filter(|k| many.contains_key(k)) {
                    out.put(k, on());
                }
                return Ok(Value::Map(std::sync::Arc::new(out)));
            }
            if sign == "^" {
                // A copy of `y` (CPython's `set_copy`), from which each member of `x` is
                // taken, or to which it is added.
                let mut out = if x.all_ints() {
                    y.set_copy(x.kind())
                } else {
                    y.set_copy_walked(x.kind())
                };
                if let Some(xs) = x.keys_hashed() {
                    // The same steps with the hashes the members already have.
                    for (k, h) in xs {
                        if out.remove_hashed(k, h).is_none() {
                            out.push_absent(k, h, on());
                        }
                    }
                    return Ok(Value::Map(std::sync::Arc::new(out)));
                }
                for k in x.keys() {
                    if out.remove(k).is_none() {
                        out.put(k, on());
                    }
                }
                return Ok(Value::Map(std::sync::Arc::new(out)));
            }
            // A copy of `x` (CPython's `set_copy`), to which the members of `y` are added
            // (`set_merge`).
            // Into an empty copy of `x`, `set_merge` copies `y` as `set_copy` does.
            if x.is_empty() {
                return Ok(Value::Map(std::sync::Arc::new(y.set_copy(x.kind()))));
            }
            let mut out = if y.all_ints() {
                x.set_copy(x.kind())
            } else {
                x.set_copy_walked(x.kind())
            };
            out.merge_room(y.len());
            match y.keys_hashed() {
                Some(keys) => {
                    out.extend_absent(keys.filter(|&(k, h)| !x.contains_hashed(k, h)), on());
                }
                None => {
                    for k in y.keys().filter(|k| !x.contains_key(k)) {
                        out.put(k, on());
                    }
                }
            }
            Ok(Value::Map(std::sync::Arc::new(out)))
        }
        (Value::Map(x), Value::Map(y)) if both_counters(x, y) => counters(sign, x, y),
        (Value::Map(x), Value::Map(y)) if sign == "|" && !x.is_set() && !y.is_set() => {
            let mut out = (**x).clone();
            for (k, v) in y.iter() {
                out.insert(k.clone(), v.clone());
            }
            Ok(Value::Map(std::sync::Arc::new(out)))
        }
        _ => Err(LangError::RuntimeError(format!(
            "`{sign}` takes two sets, two whole numbers or two Bools{}, found {} and {}",
            if sign == "|" { ", or two maps" } else { "" },
            crate::stdlib::type_name(a),
            crate::stdlib::type_name(b)
        ))),
    }
}

/// `a - b` on two sets: the members of `a` that are not in `b`.
pub(crate) fn set_difference(a: &crate::Dict, b: &crate::Dict) -> Value {
    let mut out = crate::Dict::of_kind(a.kind());
    // Few to take out: CPython copies the set (`set_copy`) and removes them, which leaves
    // their places taken in the table (docs/DESIGN_V135.md).
    if a.len() / 4 > b.len() {
        let mut out = a.set_copy(a.kind());
        match b.keys_hashed() {
            Some(keys) => keys.for_each(|(k, h)| {
                out.remove_hashed(k, h);
            }),
            None => b.keys().for_each(|k| {
                out.remove(k);
            }),
        }
        return Value::Map(std::sync::Arc::new(out));
    }
    if let Some(keys) = a.keys_hashed() {
        out.reserve_empty(a.len());
        out.extend_absent(
            keys.filter(|&(k, h)| !b.contains_hashed(k, h)),
            Value::Bool(true),
        );
        return Value::Map(std::sync::Arc::new(out));
    }
    for k in a.keys().filter(|k| !b.contains_key(k)) {
        out.put(k, Value::Bool(true));
    }
    Value::Map(std::sync::Arc::new(out))
}

/// The kind of a value by Python's name for it; an object by its class.
pub(crate) fn kind_name(v: &Value) -> &str {
    match v {
        Value::Int(_) | Value::Big(_) => "int",
        Value::Float(_) => "float",
        Value::Str(_) => "str",
        Value::Bool(_) => "bool",
        Value::Unit => "NoneType",
        Value::List(l) if l.is_tuple() => "tuple",
        Value::List(l) if l.shape() == crate::list::Shape::Bytes => "bytes",
        Value::List(l) if l.shape() == crate::list::Shape::ByteArray => "bytearray",
        Value::List(_) => "list",
        Value::Map(m) => match m.kind() {
            Kind::Set => "set",
            Kind::Frozen => "frozenset",
            Kind::Counter => "Counter",
            Kind::Dict => "dict",
        },
        // A class of the library, `__pl_decimal_Decimal`: `Decimal`.
        Value::Model(r) => match r
            .name()
            .strip_prefix("__pl_")
            .and_then(|n| n.split_once('_'))
        {
            Some((_, class)) => class.strip_prefix("parse_").unwrap_or(class),
            None => r.name(),
        },
        Value::Qty { .. } | Value::Secret(_) => crate::stdlib::type_name(v),
    }
}

/// [`DICTOF_FN`]: the map of `pairs`, if every element is a list of two or more whose first
/// item can be a key (`m[p[0]] = p[1]` for each, in order); else `None`, nothing changed.
fn dict_of(pairs: &Value) -> Option<crate::Dict> {
    let Value::List(pairs) = pairs else {
        return None;
    };
    let mut out = crate::Dict::new();
    for at in 0..pairs.len() {
        let Some(Value::List(p)) = pairs.get(at) else {
            return None;
        };
        if p.len() < 2 {
            return None;
        }
        let key = crate::map_keys::key_text(&p.get(0)?).ok()?;
        out.put(&key, p.get(1)?);
    }
    Some(out)
}

/// [`ZIPDICT_FN`]: the map of `keys[i]` to `values[i]` for every place both lists have, in
/// order; `None` (nothing made) for anything but two lists, or a key that cannot be one.
fn zip_dict(keys: &Value, values: &Value) -> Option<crate::Dict> {
    let (Value::List(keys), Value::List(values)) = (keys, values) else {
        return None;
    };
    let mut out = crate::Dict::new();
    for at in 0..keys.len().min(values.len()) {
        let key = crate::map_keys::key_text(&keys.get(at)?).ok()?;
        out.put(&key, values.get(at)?);
    }
    Some(out)
}

/// `__py_caught(err, kinds, table)` of habit_calls.rs for an error whose text starts with
/// a kind's name, as its lines work it out: 1 when one of `kinds` or a kind above the
/// error's takes it, 0 when none does, 2 when the text does not start with a name of a
/// kind (or has letters past ASCII), which the lines of `__py_kind` then read.
pub(crate) fn catches(text: &str, kinds: &str, table: &str) -> i64 {
    if kinds.is_empty() {
        return 1;
    }
    let head = text.split(": ").next().unwrap_or("");
    if !head.is_ascii() || !table.is_ascii() || !kinds.is_ascii() {
        return 2;
    }
    if !py_known(head, table) {
        return 2;
    }
    let wanted: Vec<&str> = kinds.split(',').collect();
    let mut kind = head;
    let mut steps = 0;
    while !kind.is_empty() && steps < 64 {
        if wanted.contains(&kind) {
            return 1;
        }
        kind = py_parent(kind, table);
        steps += 1;
    }
    0
}

/// `__py_known(word, table)` of habit_calls.rs, for an ASCII word.
fn py_known(word: &str, table: &str) -> bool {
    if word.is_empty() || word.contains(' ') || word.contains('`') {
        return false;
    }
    if matches!(
        word,
        "Exception"
            | "BaseException"
            | "KeyboardInterrupt"
            | "SystemExit"
            | "StopIteration"
            | "GeneratorExit"
    ) {
        return true;
    }
    let n = word.len();
    if word.as_bytes()[0].is_ascii_uppercase()
        && (n > 5 && word.ends_with("Error")
            || n > 7 && word.ends_with("Warning")
            || n > 9 && word.ends_with("Exception"))
    {
        return true;
    }
    if word == "InvalidOperation" || word == "DivisionByZero" {
        return true;
    }
    table
        .split(',')
        .any(|pair| pair.split('>').next() == Some(word))
}

/// `__py_parent(kind, table)` of habit_calls.rs.
fn py_parent<'a>(kind: &str, table: &'a str) -> &'a str {
    for pair in table.split(',') {
        let mut two = pair.split('>');
        if let (Some(a), Some(b), None) = (two.next(), two.next(), two.next()) {
            if a == kind {
                return b;
            }
        }
    }
    match kind {
        "KeyError" | "IndexError" => "LookupError",
        "DivisionByZero" => "ZeroDivisionError",
        "InvalidOperation" | "ZeroDivisionError" | "OverflowError" | "FloatingPointError" => {
            "ArithmeticError"
        }
        "FileNotFoundError" | "PermissionError" | "FileExistsError" | "IsADirectoryError"
        | "NotADirectoryError" | "TimeoutError" | "ConnectionError" => "OSError",
        "RecursionError" | "NotImplementedError" => "RuntimeError",
        "ModuleNotFoundError" => "ImportError",
        "UnicodeError" | "JSONDecodeError" => "ValueError",
        "UnicodeDecodeError" | "UnicodeEncodeError" => "UnicodeError",
        "Exception" | "KeyboardInterrupt" | "SystemExit" | "GeneratorExit" => "BaseException",
        "BaseException" => "",
        _ => "Exception",
    }
}
