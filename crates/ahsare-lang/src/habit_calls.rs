//! Calls written the way other languages write them (docs/DESIGN_V21.md): default and named
//! arguments of a program's own functions, `lambda` where a built-in takes a function
//! (`sorted(xs, key=lambda x: ..)`, `map`, `filter`, `min`, `max`), `range(n)`,
//! `isinstance`, `enumerate(xs, 1)`, `list(..)`, `m.get(key)` and a few methods.
//!
//! Everything here is rewritten into what the language already had before any later pass
//! sees the program, so the interpreter, the built programs and the browser run it without
//! knowing: a named argument becomes a positional one, a `lambda` becomes the body of a
//! comprehension, and what has no single expression (`a // b`, `range(a, b, step)`,
//! `del m[k]`) becomes a call of a small function written in Ahsare that is added to the
//! program only when it is used ([`PRELUDE`]).
//!
//! As in `habits.rs`, only programs that were errors before are read differently: a
//! program's own function or method of one of these names keeps its meaning.

use crate::ast::{BinOp, Expr, FnDecl, Program, Stmt, UnaryOp};
use crate::habit_lift::{self, ClassDecl, Classes, Nested};
use crate::pyrt;
use crate::LangError;
use ahsare_ast::CapabilityMask;
use std::collections::{BTreeSet, HashMap, HashSet};

/// The parameters of one function as its head wrote them.
#[derive(Clone, Debug)]
pub(crate) struct Signature {
    pub name: String,
    pub params: Vec<String>,
    /// The default of each parameter that has one.
    pub defaults: Vec<Option<Expr>>,
    /// Declared with `def`: a line that only calls it shows nothing.
    pub python: bool,
    /// `*name`: the parameter that takes the arguments past the others, as a list.
    pub rest: Option<String>,
    /// `**name`: the parameter that takes the named arguments no other takes, as a map.
    pub kw: Option<String>,
}

/// A named argument until its call is resolved: `__named("name", value)`.
pub(crate) const NAMED: &str = "__named";
/// A `lambda` until what takes it is resolved: `__lambda([params], body)`.
const LAMBDA: &str = "__lambda";

pub(crate) const FLOOR_DIV_FN: &str = "__py_floordiv";
pub(crate) const STEP_FN: &str = "__py_step";
pub(crate) const DEL_FN: &str = "__py_del";
pub(crate) const DICT_FN: &str = "__py_dict";
pub(crate) const UNIQUE_FN: &str = "__py_unique";
const RANGE_FN: &str = "__py_range";
const ENUMERATE_FN: &str = "__py_enumerate";
const LIST_FN: &str = "__py_list";
/// `__py_spaced([a, b])`: the values as `print` shows them, once all of them are there.
pub(crate) const SPACED: &str = "__py_spaced";
const COPY_FN: &str = "__py_copy";
const UPDATE_FN: &str = "__py_update";
const RFIND_FN: &str = "__py_rfind";
const CLEAR_FN: &str = "__py_clear";
pub(crate) const OPEN_FN: &str = "__py_open";
pub(crate) const FWRITE_FN: &str = "__py_fwrite";
/// Names the token pass writes for what has no single function behind it; [`Rewriter`]
/// turns each into the call that does it.
pub(crate) const NOP: &str = "__py_nop";
/// `threading.Thread(target=main)`: the function itself; `.start()` calls it.
pub(crate) const THREAD: &str = "__py_thread";
pub(crate) const STDIN_READ: &str = "__py_stdin_read";
pub(crate) const STDIN_LINE: &str = "__py_stdin_line";
pub(crate) const STDIN_LINES: &str = "__py_stdin_lines";
pub(crate) const JSON_LOAD: &str = "__py_json_load";
pub(crate) const JSON_DUMP: &str = "__py_json_dump";

/// The second half of the helper functions (docs/DESIGN_V22.md): files, sets, maps, heaps,
/// text checks and `%` formats.
const PRELUDE_FILES: &str = include_str!("habit_prelude.txt");

/// The helpers that are others in a program read by Python's rules, where tuples and sets
/// are kinds of their own (docs/DESIGN_V71.md).
const PRELUDE_PYTHON: &str = include_str!("habit_prelude_py.txt");
/// Before the name of such a helper in [`prelude_chunks`].
const OF_PYTHON: &str = "py:";

/// Helpers of that text which a program of Ahsare's gets too: they hold nothing of
/// Python's own kinds (docs/SHORT_FORMS.md).
const OF_BOTH: [&str; 3] = ["__py_split", "__py_replace_n", "__py_bit_length"];

/// The helper functions, in Ahsare. Each is added to a program that calls it; none calls
/// another. They are written with what every engine runs.
const PRELUDE: &str = r#"
fn __py_floordiv(a, b):
    q = a / b
    if type(q) == "Float":
        return __py_fdiv(a, b)
    if a % b != 0 and (a < 0) != (b < 0):
        return q - 1
    return q

fn __py_range(a, b, s):
    if s == 0:
        raise "range() needs a step other than 0"
    out = []
    i = a
    while (s > 0 and i < b) or (s < 0 and i > b):
        out.push(i)
        i += s
    return out

fn __py_seq(x):
    t = type(x)
    if t == "List":
        return x
    if t == "String":
        return x.chars
    if t == "Map":
        return x.keys
    return enumerate(x)

fn __py_enumerate(xs, start):
    return [[p[0] + start, p[1]] for p in enumerate(xs)]

fn __py_list(x):
    t = type(x)
    if t == "String":
        return x.chars
    if t == "Map":
        return x.keys
    return [v for v in x]

fn __py_rx_split_or(t, x):
    if type(t) == "Map":
        return __py_rx_split(t, x, 0, 0)
    return t.split(x)

fn __py_bytes(x):
    if type(x) == "Int":
        return [0] * x
    return [v for v in __py_list(x)]

fn __py_kwrest(m, taken):
    out = {}
    for k, v in m:
        if not (k in taken):
            out[k] = v
    return out

fn __py_zip_all(lists):
    out = []
    if len(lists) == 0:
        return out
    seqs = [__py_list(l) for l in lists]
    n = min([len(l) for l in seqs])
    i = 0
    while i < n:
        out.push([l[i] for l in seqs])
        i += 1
    return out

fn __py_unique(xs):
    out = []
    for v in __py_list(xs):
        if not (v in out):
            out.push(v)
    return out

fn __py_dict(pairs):
    m = {}
    if type(pairs) == "Map":
        for k, v in pairs:
            m[k] = v
        return m
    for p in pairs:
        m[p[0]] = p[1]
    return m

fn __py_del(c, k):
    if type(c) == "Map":
        c.remove(k)
    else:
        c.pop(k)

fn __py_copy(x):
    if type(x) == "Map":
        m = {}
        for k, v in x:
            m[k] = v
        return m
    return [v for v in x]

fn __py_update(m, other):
    if type(m) == "Map":
        for k, v in other:
            m[k] = v
    else:
        for v in __py_list(other):
            if not (v in m):
                m.push(v)

fn __py_rfind(s, part):
    n = len(part)
    i = len(s) - n
    while i >= 0:
        if s.slice(i, i + n) == part:
            return i
        i -= 1
    return -1

fn __py_clear(c):
    if type(c) == "Map":
        for k in c.keys():
            c.remove(k)
    else:
        while len(c) > 0:
            c.pop()

fn __py_step(xs, a, b, s):
    if s == 0:
        raise "A slice needs a step other than 0"
    text = type(xs) == "String"
    part = xs
    if a != () or b != ():
        if s < 0:
            raise "A slice with a start or an end and a negative step is not supported: reverse first (`xs[::-1]`), then slice"
        part = xs.slice(a, b)
    step = s
    if s < 0:
        part = reversed(part)
        step = -s
    out = []
    i = 0
    n = len(part)
    while i < n:
        out.push(part[i])
        i += step
    if text:
        return "".join(out)
    return out
fn __py_counter(xs):
    m = {}
    if type(xs) == "Map":
        for k, v in xs:
            m[k] = v
        return m
    return __tally(xs)

fn __py_most_common(c, n):
    items = [[k, c[k]] for k in c]
    items = items by -it[1]
    if n == ():
        return items
    return items.slice(0, n)

fn __py_counter_update(c, xs):
    if type(xs) == "Map":
        for k, v in xs:
            c[k] = (c[k] else 0) + v
        return ()
    for x in xs:
        c[x] = (c[x] else 0) + 1
    return ()

fn __py_counter_subtract(c, xs):
    if type(xs) == "Map":
        for k, v in xs:
            c[k] = (c[k] else 0) - v
        return ()
    for x in xs:
        c[x] = (c[x] else 0) - 1
    return ()

fn __py_counter_total(c):
    t = 0
    for k, v in c:
        t += v
    return t

fn __py_counter_elements(c):
    out = []
    for k, v in c:
        i = 0
        while i < v:
            out.push(k)
            i += 1
    return out

fn __py_op_error(t):
    names = {"Int": "int", "Float": "float", "String": "str", "Bool": "bool", "List": "list", "Map": "dict", "Unit": "NoneType"}
    parts = t.split("`")
    two = parts[2].slice(4, len(parts[2])).split(" and ")
    a = names[two[0]] if two[0] in names else two[0]
    b = names[two[1]] if two[1] in names else two[1]
    if parts[1] == "+" and a == "str":
        return "can only concatenate str (not \"" + b + "\") to str"
    return "unsupported operand type(s) for " + parts[1] + ": '" + a + "' and '" + b + "'"

fn __py_raised(kind, message):
    return kind + ": " + str(message)

fn __py_known(word, table):
    if word == "" or word.contains(" ") or word.contains("`"):
        return false
    if word == "Exception" or word == "BaseException" or word == "KeyboardInterrupt" or word == "SystemExit" or word == "StopIteration" or word == "GeneratorExit":
        return true
    n = word.len
    first = word[0..1]
    if first.upper == first and first.lower != first:
        if n > 5 and word[n - 5..n] == "Error":
            return true
        if n > 7 and word[n - 7..n] == "Warning":
            return true
        if n > 9 and word[n - 9..n] == "Exception":
            return true
    if word == "InvalidOperation" or word == "DivisionByZero":
        return true
    for pair in table.split(","):
        if pair.split(">")[0] == word:
            return true
    return false

fn __py_kind(err, table):
    t = str(err)
    head = t.split(": ")[0]
    if __py_known(head, table):
        return head
    if t.contains("by zero"):
        return "ZeroDivisionError"
    if t.ends_with("` of an empty list"):
        return "ValueError"
    if t.contains("out of bounds") or t.contains("from an empty list"):
        return "IndexError"
    if t.contains("JSON decoding failed"):
        return "JSONDecodeError"
    if t.contains("not found in map"):
        return "KeyError"
    if t.contains("Maximum call depth"):
        return "RecursionError"
    if t.contains("No such file"):
        return "FileNotFoundError"
    if t.contains("Permission denied"):
        return "PermissionError"
    if t.contains("Unit value") or t.contains("Cannot apply") or t.contains("Cannot compare") or t.contains("value of type") or t.contains(" of a "):
        return "TypeError"
    if (t.contains(" expects ") or t.starts_with("Expected ")) and t.contains(", found "):
        return "TypeError"
    if t.contains("Cannot convert") or t.contains("is not a character") or t.contains("extended slice") or t.contains("step cannot be 0"):
        return "ValueError"
    if t == "`min` of an empty list" or t == "`max` of an empty list" or t == "`.remove()`: value not found in list":
        return "ValueError"
    if t.contains("has no method") or t.contains("has no field") or __py_no_name(t) != "":
        return "AttributeError"
    if t.contains("unknown symbol") or t.contains("Unknown function"):
        return "NameError"
    if t.contains("Integer overflow"):
        return "OverflowError"
    return "Exception"

fn __py_kind_word(t):
    names = {"Int": "int", "Float": "float", "String": "str", "Bool": "bool", "List": "list", "Map": "dict", "Unit": "NoneType"}
    if t in names:
        return names[t]
    return t

fn __py_parent(kind, table):
    for pair in table.split(","):
        two = pair.split(">")
        if len(two) == 2 and two[0] == kind:
            return two[1]
    if kind == "KeyError" or kind == "IndexError":
        return "LookupError"
    if kind == "DivisionByZero":
        return "ZeroDivisionError"
    if kind == "InvalidOperation" or kind == "ZeroDivisionError" or kind == "OverflowError" or kind == "FloatingPointError":
        return "ArithmeticError"
    if kind == "FileNotFoundError" or kind == "PermissionError" or kind == "FileExistsError" or kind == "IsADirectoryError" or kind == "NotADirectoryError" or kind == "TimeoutError" or kind == "ConnectionError":
        return "OSError"
    if kind == "RecursionError" or kind == "NotImplementedError":
        return "RuntimeError"
    if kind == "ModuleNotFoundError":
        return "ImportError"
    if kind == "UnicodeError" or kind == "JSONDecodeError":
        return "ValueError"
    if kind == "UnicodeDecodeError" or kind == "UnicodeEncodeError":
        return "UnicodeError"
    if kind == "Exception" or kind == "KeyboardInterrupt" or kind == "SystemExit" or kind == "GeneratorExit":
        return "BaseException"
    if kind == "BaseException":
        return ""
    return "Exception"

fn __py_caught(err, kinds, table):
    if kinds == "":
        return true
    wanted = kinds.split(",")
    kind = __py_kind(err, table)
    steps = 0
    while kind != "" and steps < 64:
        if kind in wanted:
            return true
        kind = __py_parent(kind, table)
        steps += 1
    return false

fn __py_no_name(t):
    names = {"Int": "int", "Float": "float", "String": "str", "Str": "str", "Bool": "bool", "List": "list", "Map": "dict", "Unit": "NoneType"}
    kind = ""
    if t.starts_with("Type ") and t.contains(" has no method `."):
        kind = t.split(" ")[1]
    elif t.starts_with("String has no method `") or t.starts_with("List has no method `") or t.starts_with("Map has no method `"):
        kind = t.split(" ")[0]
    elif t.starts_with("Method `.") and t.contains("()` needs a List, found "):
        kind = t.split("found ")[1]
    elif t.starts_with("`.write()` needs a file") and t.contains("found "):
        kind = t.split("found ")[1].replace("a Map", "Map")
    elif t.starts_with("Cannot access field `") and t.contains("` on "):
        kind = t.split("` on ")[1]
    if kind == "":
        return ""
    if kind in names:
        kind = names[kind]
    name = t.split("`")[1]
    if name.starts_with("."):
        name = name.slice(1, name.len - 2)
    if name == "trim":
        name = "strip"
    return "'" + kind + "' object has no attribute '" + name + "'"

fn __py_message(err, table):
    t = str(err)
    head = t.split(": ")[0]
    if head != t and __py_known(head, table):
        if head == "KeyError":
            return __py_repr(t[head.len + 2..t.len])
        return t[head.len + 2..t.len]
    if __py_known(t, table):
        return ""
    if t.contains("not found in map") and t.starts_with("Key `"):
        return __py_repr(t[5..t.len - 18])
    if t.ends_with(" not found in map") and t.starts_with("Key "):
        return t[4..t.len - 17]
    if t == "`min` of an empty list" or t == "`max` of an empty list":
        return t[1..4] + "() iterable argument is empty"
    if t == "`.remove()`: value not found in list":
        return "list.remove(x): x not in list"
    if t.starts_with("Cannot compare ") and t.contains(" with `"):
        two = t[15..t.len].split(" with `")
        kinds = two[0].split(" and ")
        if len(kinds) == 2:
            return "'" + two[1].replace("`", "") + "' not supported between instances of '" + __py_kind_word(kinds[0]) + "' and '" + __py_kind_word(kinds[1]) + "'"
    if t.starts_with("List index ") and t.contains("out of bounds"):
        return "list index out of range"
    if t.starts_with("List assignment index ") and t.contains("out of bounds"):
        return "list assignment index out of range"
    if t.starts_with("Cannot convert \"") and t.ends_with("\" to Int"):
        return "invalid literal for int() with base 10: '" + t[16..t.len - 8] + "'"
    if t.starts_with("Cannot convert \"") and t.ends_with("\" to Float"):
        return "could not convert string to float: '" + t[16..t.len - 10] + "'"
    if t == "Division by zero":
        return "division by zero"
    if t.starts_with("`") and t.ends_with("` of an empty list"):
        return t[1..t.len - 18] + "() iterable argument is empty"
    if __py_no_name(t) != "":
        return __py_no_name(t)
    if t.starts_with("Cannot apply `") and t.contains("` to ") and t.contains(" and "):
        return __py_op_error(t)
    if t == "Modulo by zero":
        return "integer modulo by zero"
    if t.contains("from an empty list"):
        return "pop from empty list"
    if t.starts_with("Maximum call depth"):
        return "maximum recursion depth exceeded"
    if t.starts_with("file_read failed for `") and t.contains("No such file"):
        return "[Errno 2] No such file or directory: '" + t.split("`")[1] + "'"
    return t
"#;

/// A call of an operation of the library on values alone (`pysys.rs`).
pub(crate) fn library_call(op: &str, args: Vec<Expr>, line: usize) -> Expr {
    call(
        crate::pysys::LIB_FN,
        vec![Expr::StrLit(op.into(), line), Expr::ListLit(args, line)],
        line,
    )
}

pub(crate) fn named(name: String, value: Expr, line: usize) -> Expr {
    Expr::Call {
        name: NAMED.to_string(),
        args: vec![Expr::StrLit(name, line), value],
        line,
    }
}

pub(crate) fn lambda(params: Vec<Expr>, body: Expr, line: usize) -> Expr {
    Expr::Call {
        name: LAMBDA.to_string(),
        args: vec![Expr::ListLit(params, line), body],
        line,
    }
}

/// Whether a default value is one that means the same wherever it is written out: a call
/// that leaves the argument out gets a copy of it.
pub(crate) fn is_plain_default(e: &Expr) -> bool {
    match e {
        Expr::IntLit(..)
        | Expr::FloatLit(..)
        | Expr::BoolLit(..)
        | Expr::StrLit(..)
        | Expr::UnitLit(..) => true,
        Expr::Unary {
            op: UnaryOp::Neg,
            expr,
            ..
        } => matches!(**expr, Expr::IntLit(..) | Expr::FloatLit(..)),
        Expr::ListLit(items, _) => items.iter().all(is_plain_default),
        Expr::MapLit(pairs, _) => pairs
            .iter()
            .all(|(k, v)| matches!(k, Expr::StrLit(..)) && is_plain_default(v)),
        _ => false,
    }
}

/// The name and the value of a named argument, for the parser.
pub(crate) fn named_parts(e: &Expr) -> Option<(&str, &Expr)> {
    as_named(e)
}

fn as_named(e: &Expr) -> Option<(&str, &Expr)> {
    match e {
        Expr::Call { name, args, .. } if name == NAMED => match args.as_slice() {
            [Expr::StrLit(key, _), value] => Some((key.as_str(), value)),
            _ => None,
        },
        _ => None,
    }
}

/// `*xs` in a call until the call is resolved: `__spread(xs)`; `**m` is `__spread_kw(m)`.
pub(crate) const SPREAD: &str = "__spread";
pub(crate) const SPREAD_KW: &str = "__spread_kw";
/// `__py_apply_all(f, args, named)`: the call of the function value `f` with a list of
/// arguments and a map of named ones (docs/DESIGN_V33.md).
pub(crate) const APPLY_ALL: &str = "__py_apply_all";

/// `*value` (or `**value`) as an argument of a call.
pub(crate) fn spread(value: Expr, named: bool, line: usize) -> Expr {
    call(if named { SPREAD_KW } else { SPREAD }, vec![value], line)
}

/// The value after `*` (`false`) or `**` (`true`).
pub(crate) fn as_spread(e: &Expr) -> Option<(&Expr, bool)> {
    match e {
        Expr::Call { name, args, .. }
            if args.len() == 1 && (name == SPREAD || name == SPREAD_KW) =>
        {
            Some((&args[0], name == SPREAD_KW))
        }
        _ => None,
    }
}

/// Whether a call has an argument written with `*` or `**`.
/// The `x` of `iter(x)` (or of the list `iter` was already turned into), when `iter` is
/// Python's own: `next` of it is the first item of `x`.
fn fresh_iter(e: &Expr, r: &Rewriter<'_>) -> Option<Expr> {
    match e {
        Expr::Call { name, args, .. }
            if (name == "iter" && !r.user.contains_key("iter") || name == LIST_FN)
                && args.len() == 1
                && !has_spread(args)
                && as_named(&args[0]).is_none() =>
        {
            Some(args[0].clone())
        }
        _ => None,
    }
}

pub(crate) fn has_spread(args: &[Expr]) -> bool {
    args.iter().any(|a| as_spread(a).is_some())
}

/// A value that can be read twice without doing anything twice.
fn plain_place(e: &Expr) -> bool {
    match e {
        Expr::Var(..) | Expr::IntLit(..) | Expr::StrLit(..) => true,
        Expr::FieldAccess { target, .. } => plain_place(target),
        Expr::Index { target, index, .. } => plain_place(target) && plain_place(index),
        _ => false,
    }
}

/// The arguments without a name as one list (`*xs` spread into it) and the named ones as
/// one map (`**m` merged into it).
pub(crate) fn gather(args: Vec<Expr>, line: usize) -> (Expr, Expr) {
    let mut pieces: Vec<Expr> = Vec::new();
    let mut run: Vec<Expr> = Vec::new();
    let mut pairs: Vec<(Expr, Expr)> = Vec::new();
    let mut maps: Vec<Expr> = Vec::new();
    for arg in args {
        if let Some((key, value)) = as_named(&arg) {
            pairs.push((Expr::StrLit(key.into(), line), value.clone()));
            continue;
        }
        match as_spread(&arg) {
            Some((value, false)) => {
                if !run.is_empty() {
                    pieces.push(Expr::ListLit(std::mem::take(&mut run), line));
                }
                pieces.push(list_of(value.clone(), line));
            }
            Some((value, true)) => maps.push(value.clone()),
            None => run.push(arg),
        }
    }
    if !run.is_empty() || pieces.is_empty() {
        pieces.push(Expr::ListLit(run, line));
    }
    let list = join_all(pieces, line, |a, b| Expr::Binary {
        op: BinOp::Add,
        left: Box::new(a),
        right: Box::new(b),
        line,
    });
    let mut named = vec![Expr::MapLit(pairs, line)];
    named.extend(maps);
    let named = join_all(named, line, |a, b| call(pyrt::BOR_FN, vec![a, b], line));
    (list, named)
}

fn join_all(items: Vec<Expr>, line: usize, mut join: impl FnMut(Expr, Expr) -> Expr) -> Expr {
    let mut it = items.into_iter();
    let first = it.next().unwrap_or(Expr::ListLit(Vec::new(), line));
    // `[] + xs`: the empty list in front adds nothing but a copy.
    it.fold(first, |acc, x| match acc {
        Expr::ListLit(ref v, _) if v.is_empty() => x,
        Expr::MapLit(ref v, _) if v.is_empty() => join(acc, x),
        _ => join(acc, x),
    })
}

/// The parameters and the value of a `lambda`, for the pass that makes it a function.
pub(crate) fn lambda_parts(e: &Expr) -> Option<(Vec<String>, Expr)> {
    as_lambda(e).map(|(params, body)| {
        (
            params.into_iter().map(str::to_string).collect(),
            body.clone(),
        )
    })
}

/// A `lambda`'s plain parameters, those with a default (each with it), and its body.
pub(crate) type LambdaParts = (Vec<String>, Vec<(String, Expr)>, Expr);

/// A `lambda` with its plain parameters and the ones with a default, each with its default
/// (docs/DESIGN_V147.md).
pub(crate) fn lambda_with_defaults(e: &Expr) -> Option<LambdaParts> {
    let Expr::Call { name, args, .. } = e else {
        return None;
    };
    let [Expr::ListLit(params, _), body] = args.as_slice() else {
        return None;
    };
    if name != LAMBDA {
        return None;
    }
    let (mut plain, mut with) = (Vec::new(), Vec::new());
    for p in params {
        match p {
            Expr::Var(n, _) => plain.push(n.clone()),
            other => {
                let (n, v) = as_named(other)?;
                with.push((n.to_string(), v.clone()));
            }
        }
    }
    Some((plain, with, body.clone()))
}

fn as_lambda(e: &Expr) -> Option<(Vec<&str>, &Expr)> {
    match e {
        // One with a default is made a function of the program, which works the default out
        // where the lambda is written.
        Expr::Call { name, args, .. }
            if name == LAMBDA
                && matches!(args.first(), Some(Expr::ListLit(ps, _)) if ps.iter().any(|p| !matches!(p, Expr::Var(..)))) =>
        {
            None
        }
        Expr::Call { name, args, .. } if name == LAMBDA => match args.as_slice() {
            [Expr::ListLit(params, _), body] => Some((
                params
                    .iter()
                    .filter_map(|p| match p {
                        Expr::Var(n, _) => Some(n.as_str()),
                        _ => None,
                    })
                    .collect(),
                body,
            )),
            _ => None,
        },
        _ => None,
    }
}

/// `xs.sort(key=.., reverse=..)` as `xs = sorted(xs, key=.., reverse=..)`: the place that
/// is assigned and the value. A plain `xs.sort()` is the method it always was.
pub(crate) fn as_assignment(stmt: &Expr) -> Option<(Expr, Expr)> {
    let Expr::MethodCall {
        target,
        method,
        args,
        line,
    } = stmt
    else {
        return None;
    };
    // `xs.extend(ys)`: `xs = xs + ys`. The caller has made sure the program declares no
    // method of that name.
    if method == "extend" && args.len() == 1 && as_named(&args[0]).is_none() {
        return Some((
            (**target).clone(),
            Expr::Binary {
                op: BinOp::Add,
                left: target.clone(),
                right: Box::new(list_of(args[0].clone(), *line)),
                line: *line,
            },
        ));
    }
    if method != "sort" || args.is_empty() || !args.iter().all(|a| as_named(a).is_some()) {
        return None;
    }
    let mut call_args = vec![(**target).clone()];
    call_args.extend(args.iter().cloned());
    Some((
        (**target).clone(),
        Expr::Call {
            name: "sorted".to_string(),
            args: call_args,
            line: *line,
        },
    ))
}

pub(crate) fn call(name: &str, args: Vec<Expr>, line: usize) -> Expr {
    Expr::Call {
        name: name.to_string(),
        args,
        line,
    }
}

fn var(name: &str, line: usize) -> Expr {
    Expr::Var(name.to_string(), line)
}

fn parse_error<T>(line: usize, msg: String) -> Result<T, LangError> {
    Err(LangError::ParseError { line, msg })
}

struct Rewriter<'a> {
    user: HashMap<&'a str, &'a Signature>,
    fresh: usize,
    /// Names the program gives a map and never a list: `stock = {}`, `seen = dict()`.
    maps: HashSet<String>,
    /// What the classes of the program became.
    classes: &'a Classes,
    /// The method names and argument counts that need a function looking at the value.
    dispatch: BTreeSet<(String, usize)>,
    /// Set while the functions for those are read: a method there is a list's, a map's
    /// or a text's.
    plain_methods: bool,
    /// Set once a `threading.Thread(target=..)` is read: `.start()` calls the function.
    threads: bool,
    /// Set when a class of the program has `__str__` or `__repr__`.
    shown: bool,
    /// The program is read by Python's rules (docs/DESIGN_V25.md).
    python: bool,
    /// The program uses `re`: `.search(..)`, `.group(..)` and the like are a pattern's and a
    /// match's (docs/DESIGN_V34.md).
    re: bool,
    /// The program has to do with bytes: what may be one is asked before a text's method is
    /// called (docs/DESIGN_V90.md).
    bytes: bool,
}

/// The function behind `f"{x:spec}"` and `format(x, spec)` where a class has `__format__`.
const FORMATTED: &str = "__py_fmtd";

fn formatted(e: &mut Expr) {
    match e {
        Expr::Call { name, args, .. }
            if args.len() == 2
                && (name == pyrt::FMT_FN || name == crate::stdlib::FMT_FN || name == "format") =>
        {
            *name = FORMATTED.into();
        }
        Expr::StrInterp(parts, line) => {
            for p in parts {
                let crate::ast::InterpPart::Expr(x) = p else {
                    continue;
                };
                if matches!(x, Expr::StrLit(..) | Expr::IntLit(..) | Expr::FloatLit(..))
                    || matches!(x, Expr::Call { name, .. } if name == FORMATTED)
                {
                    continue;
                }
                let inner = std::mem::replace(x, Expr::UnitLit(*line));
                *x = call(
                    FORMATTED,
                    vec![inner, Expr::StrLit(String::new(), *line)],
                    *line,
                );
            }
        }
        _ => {}
    }
}

/// Whether bytes can come up in the program: a literal, `encode`, a file opened with "rb",
/// or a part of the library that gives them.
fn uses_bytes(program: &mut Program) -> bool {
    let mut found = false;
    crate::desugar::walk_program_exprs(program, &mut |e| {
        found |= match e {
            Expr::StrLit(s, _) => {
                s.starts_with("b_") || s.starts_with("b64") || s == "run" || s == "read_b"
            }
            Expr::MethodCall { method, .. } => method == "encode" || method == "to_bytes",
            Expr::Var(n, _) => n == "bytes" || n == "bytearray",
            Expr::Call { name, args, .. } => {
                name == "bytes"
                    || name == "bytearray"
                    || name == "open"
                        && args.iter().any(|a| {
                            let mode = as_named(a).map_or(a, |(_, v)| v);
                            matches!(mode, Expr::StrLit(m, _) if m.len() <= 3 && m.contains('b'))
                        })
            }
            _ => false,
        };
    });
    found
}

impl Rewriter<'_> {
    fn open_fn(&self, mode: &Expr) -> &'static str {
        if matches!(mode, Expr::StrLit(m, _) if m.contains('x')) {
            "__py_open_x"
        } else if self.bytes {
            "__py_b_open"
        } else {
            OPEN_FN
        }
    }

    fn fresh(&mut self) -> String {
        self.fresh += 1;
        format!("__h{}", self.fresh)
    }

    /// `f` applied to one element: the expression and the name the element has in it.
    /// `f` is a `lambda` of one parameter, a function's name, `str.lower`, or a bound
    /// method such as `counts.get`.
    fn applied(&mut self, f: &Expr, line: usize) -> Result<(Expr, String), LangError> {
        if let Some((params, body)) = as_lambda(f) {
            return match params.as_slice() {
                [one] => Ok((body.clone(), one.to_string())),
                _ => parse_error(
                    line,
                    format!(
                        "This `lambda` takes {} values where one element is given: write `lambda x: ..` and take the parts with `x[0]`, `x[1]`",
                        params.len()
                    ),
                ),
            };
        }
        let x = self.fresh();
        let element = var(&x, line);
        let applied = match f {
            // `map(str, xs)` in a program read by Python's rules: Python's text.
            Expr::Var(name, _)
                if name == "str" && self.python && !self.user.contains_key("str") =>
            {
                call(pyrt::STR_FN, vec![element], line)
            }
            Expr::Var(name, _) => call(name, vec![element], line),
            // `str.lower`, `str.upper`, `str.strip`: the method of each element.
            Expr::FieldAccess { target, field, .. } if matches!(&**target, Expr::Var(n, _) if n == "str") => {
                Expr::MethodCall {
                    target: Box::new(element),
                    method: if field == "strip" { "trim" } else { field }.to_string(),
                    args: Vec::new(),
                    line,
                }
            }
            // `counts.get`, `seen.contains`: a method of one value, asked for each element.
            Expr::FieldAccess { target, field, .. } => Expr::MethodCall {
                target: target.clone(),
                method: field.clone(),
                args: if field == "get" {
                    vec![element, Expr::UnitLit(line)]
                } else {
                    vec![element]
                },
                line,
            },
            // `key=operator.itemgetter(1)`: a call that gives the function.
            Expr::Call { .. } => call(habit_lift::APPLY, vec![f.clone(), element], line),
            _ => {
                return parse_error(
                    line,
                    "A function is given here by its name or as `lambda x: ..`".to_string(),
                )
            }
        };
        Ok((applied, x))
    }

    /// `[[key(x), x] for x in list]` in the order of the keys: equal keys keep their order.
    fn by(&mut self, key: &Expr, list: Expr, line: usize) -> Result<Expr, LangError> {
        let (applied, x) = self.applied(key, line)?;
        Ok(call(
            crate::stdlib::BY_FN,
            vec![Expr::ListComp {
                item: Box::new(Expr::ListLit(vec![applied, var(&x, line)], line)),
                vars: vec![x],
                iter: Box::new(list),
                cond: None,
                line,
            }],
            line,
        ))
    }

    fn sorted(
        &mut self,
        list: Expr,
        key: Option<&Expr>,
        reverse: Option<&Expr>,
        line: usize,
    ) -> Result<Expr, LangError> {
        let forward = |me: &mut Self, list: Expr| match key {
            None => Ok(call("sorted", vec![list], line)),
            Some(key) => me.by(key, list, line),
        };
        // Largest first, with equal keys in their first order: sort what is turned round,
        // then turn the result round.
        let backward = |me: &mut Self, list: Expr| -> Result<Expr, LangError> {
            let sorted = match key {
                // `[True, 1]` stays in that order: equal values keep their first order too.
                None => call(
                    "sorted",
                    vec![call("reversed", vec![list_of(list, line)], line)],
                    line,
                ),
                Some(key) => me.by(key, call("reversed", vec![list_of(list, line)], line), line)?,
            };
            Ok(call("reversed", vec![sorted], line))
        };
        match reverse {
            None | Some(Expr::BoolLit(false, _)) => forward(self, list),
            Some(Expr::BoolLit(true, _)) => backward(self, list),
            Some(flag) => Ok(Expr::Cond {
                cond: Box::new(flag.clone()),
                then_expr: Box::new(backward(self, list.clone())?),
                else_expr: Box::new(forward(self, list)?),
                line,
            }),
        }
    }

    /// Resolves the named arguments and the defaults of a call of the program's own function.
    fn bind(sig: &Signature, args: &mut Vec<Expr>, line: usize) -> Result<(), LangError> {
        if sig.rest.is_some() || sig.kw.is_some() || has_spread(args) {
            return match Self::bind_starred(sig, args, line)? {
                None => Ok(()),
                Some(_) => parse_error(
                    line,
                    format!(
                        "In the call of `{}` the list after `*` (or the map after `**`) must be a name: give it a name on the line before",
                        sig.name
                    ),
                ),
            };
        }
        let has_named = args.iter().any(|a| as_named(a).is_some());
        if !has_named && args.len() >= sig.params.len() {
            return Ok(());
        }
        let shown = || {
            sig.params
                .iter()
                .zip(&sig.defaults)
                .map(|(p, d)| {
                    if d.is_some() {
                        format!("{p} = ..")
                    } else {
                        p.clone()
                    }
                })
                .collect::<Vec<_>>()
                .join(", ")
        };
        let mut slots: Vec<Option<Expr>> = vec![None; sig.params.len()];
        let mut next = 0;
        let written = args.clone();
        for arg in args.drain(..) {
            match as_named(&arg) {
                None => {
                    if next >= slots.len() {
                        return parse_error(
                            line,
                            format!(
                                "Function `{}` takes {} argument(s): `{}({})`",
                                sig.name,
                                slots.len(),
                                sig.name,
                                shown()
                            ),
                        );
                    }
                    if has_named && slots[next..].iter().any(Option::is_some) {
                        return parse_error(
                            line,
                            format!(
                                "In the call of `{}` an argument without a name follows a named one: put the named arguments last",
                                sig.name
                            ),
                        );
                    }
                    slots[next] = Some(arg);
                    next += 1;
                }
                Some((key, value)) => {
                    let Some(at) = sig.params.iter().position(|p| p == key) else {
                        return parse_error(
                            line,
                            format!(
                                "Function `{}` has no parameter `{key}`: `{}({})`",
                                sig.name,
                                sig.name,
                                shown()
                            ),
                        );
                    };
                    if slots[at].is_some() {
                        return parse_error(
                            line,
                            format!("The call of `{}` gives `{key}` twice", sig.name),
                        );
                    }
                    slots[at] = Some(value.clone());
                }
            }
        }
        for (at, slot) in slots.into_iter().enumerate() {
            match slot.or_else(|| sig.defaults[at].clone()) {
                Some(value) => args.push(value),
                // Too few arguments with no name among them: the checker's own message.
                None if !has_named => {
                    *args = written;
                    return Ok(());
                }
                None => {
                    return parse_error(
                        line,
                        format!(
                            "The call of `{}` gives no `{}`: `{}({})`",
                            sig.name,
                            sig.params[at],
                            sig.name,
                            shown()
                        ),
                    )
                }
            }
        }
        Ok(())
    }

    /// [`Self::bind`] for a function with `*rest` or `**named` or a call with `*xs` or
    /// `**m` (docs/DESIGN_V33.md). `Some` gives the call through the function's value when
    /// a spread list cannot be read in place.
    fn bind_starred(
        sig: &Signature,
        args: &mut Vec<Expr>,
        line: usize,
    ) -> Result<Option<Expr>, LangError> {
        let is_star = |p: &String| Some(p) == sig.rest.as_ref() || Some(p) == sig.kw.as_ref();
        let rest_at = sig
            .rest
            .as_ref()
            .and_then(|r| sig.params.iter().position(|p| p == r));
        let kw_at = sig
            .kw
            .as_ref()
            .and_then(|r| sig.params.iter().position(|p| p == r));
        let positional: Vec<usize> = (0..sig.params.len())
            .filter(|&i| !is_star(&sig.params[i]) && rest_at.is_none_or(|r| i < r))
            .collect();
        let through_value = |args: &Vec<Expr>| {
            let (list, named) = gather(args.clone(), line);
            Ok(Some(call(
                APPLY_ALL,
                vec![Expr::Var(sig.name.clone(), line), list, named],
                line,
            )))
        };
        let too_many = || {
            parse_error(
                line,
                format!(
                    "Function `{}` takes {} argument(s) without a name",
                    sig.name,
                    positional.len()
                ),
            )
        };
        let mut slots: Vec<Option<Expr>> = vec![None; sig.params.len()];
        let mut rest_items: Vec<Expr> = Vec::new();
        let unnamed: Vec<&Expr> = args
            .iter()
            .filter(|a| as_named(a).is_none() && !matches!(as_spread(a), Some((_, true))))
            .collect();
        let mut next = 0;
        for (i, arg) in unnamed.iter().enumerate() {
            match as_spread(arg) {
                Some((value, _)) => {
                    if next >= positional.len() {
                        if sig.rest.is_none() {
                            return too_many();
                        }
                        rest_items.push((*arg).clone());
                        continue;
                    }
                    if !plain_place(value) {
                        return through_value(args);
                    }
                    let later = &unnamed[i + 1..];
                    let count = if sig.rest.is_some() {
                        positional.len() - next
                    } else {
                        if has_spread(&later.iter().map(|a| (*a).clone()).collect::<Vec<_>>()) {
                            return through_value(args);
                        }
                        (positional.len() - next).saturating_sub(later.len())
                    };
                    for k in 0..count {
                        slots[positional[next]] = Some(Expr::Index {
                            target: Box::new(value.clone()),
                            index: Box::new(Expr::IntLit(k as i64, line)),
                            line,
                        });
                        next += 1;
                    }
                    if sig.rest.is_some() {
                        let tail = Expr::MethodCall {
                            target: Box::new(value.clone()),
                            method: "slice".to_string(),
                            args: vec![Expr::IntLit(count as i64, line), Expr::UnitLit(line)],
                            line,
                        };
                        rest_items.push(spread(tail, false, line));
                    }
                }
                None => {
                    if next < positional.len() {
                        slots[positional[next]] = Some((*arg).clone());
                        next += 1;
                    } else if sig.rest.is_some() {
                        rest_items.push((*arg).clone());
                    } else {
                        return too_many();
                    }
                }
            }
        }
        let mut extra: Vec<Expr> = Vec::new();
        let mut kw_maps: Vec<&Expr> = Vec::new();
        for arg in args.iter() {
            if let Some((key, value)) = as_named(arg) {
                match sig.params.iter().position(|p| p == key && !is_star(p)) {
                    Some(at) if slots[at].is_some() => {
                        return parse_error(
                            line,
                            format!("The call of `{}` gives `{key}` twice", sig.name),
                        )
                    }
                    Some(at) => slots[at] = Some(value.clone()),
                    None if sig.kw.is_some() => extra.push(arg.clone()),
                    None => {
                        return parse_error(
                            line,
                            format!("Function `{}` has no parameter `{key}`", sig.name),
                        )
                    }
                }
            } else if let Some((value, true)) = as_spread(arg) {
                kw_maps.push(value);
            }
        }
        if kw_maps.len() > 1 || kw_maps.iter().any(|m| !plain_place(m)) {
            return through_value(args);
        }
        let mut fixed_names: Vec<Expr> = Vec::new();
        for (at, slot) in slots.iter_mut().enumerate() {
            let p = &sig.params[at];
            if is_star(p) {
                continue;
            }
            fixed_names.push(Expr::StrLit(p.as_str().into(), line));
            if slot.is_some() {
                continue;
            }
            *slot = match (kw_maps.first(), &sig.defaults.get(at).cloned().flatten()) {
                (Some(m), Some(default)) => Some(Expr::MethodCall {
                    target: Box::new((*m).clone()),
                    method: "get".to_string(),
                    args: vec![Expr::StrLit(p.as_str().into(), line), default.clone()],
                    line,
                }),
                (Some(m), None) => Some(Expr::Index {
                    target: Box::new((*m).clone()),
                    index: Box::new(Expr::StrLit(p.as_str().into(), line)),
                    line,
                }),
                (None, Some(default)) => Some(default.clone()),
                (None, None) => {
                    return parse_error(line, format!("The call of `{}` gives no `{p}`", sig.name))
                }
            };
        }
        if let Some(at) = rest_at {
            slots[at] = Some(gather(rest_items, line).0);
        }
        if let Some(at) = kw_at {
            let mut named = gather(extra, line).1;
            if let Some(m) = kw_maps.first() {
                let left = call(
                    "__py_kwrest",
                    vec![(*m).clone(), Expr::ListLit(fixed_names, line)],
                    line,
                );
                named = match named {
                    Expr::MapLit(ref v, _) if v.is_empty() => left,
                    other => call(pyrt::BOR_FN, vec![left, other], line),
                };
            }
            slots[at] = Some(named);
        }
        *args = slots.into_iter().flatten().collect();
        Ok(None)
    }

    /// `re.findall(p, s, flags=..)` and the rest (docs/DESIGN_V34.md): the call of the
    /// function of `pyre.rs` with every argument in its place.
    fn re_call(
        &self,
        name: &str,
        pos: &[Expr],
        named: &[(String, Expr)],
        line: usize,
    ) -> Result<Expr, LangError> {
        let word = &name["__py_re_".len()..];
        let flag = |n: i64| Ok(Expr::IntLit(n, line));
        match word {
            "flag_i" => return flag(crate::pyre::IGNORECASE),
            "flag_m" => return flag(crate::pyre::MULTILINE),
            "flag_s" => return flag(crate::pyre::DOTALL),
            "flag_x" => return flag(crate::pyre::VERBOSE),
            "flag_none" => return flag(0),
            _ => {}
        }
        // The parameters of each, in Python's order.
        let params: &[&str] = match word {
            "search" | "match" | "fullmatch" | "findall" | "finditer" => {
                &["pattern", "string", "flags"]
            }
            "sub" | "subn" => &["pattern", "repl", "string", "count", "flags"],
            "split" => &["pattern", "string", "maxsplit", "flags"],
            "compile" => &["pattern", "flags"],
            "escape" => &["pattern"],
            _ => return parse_error(line, format!("`re.{word}` is not there")),
        };
        let mut slots: Vec<Option<Expr>> = vec![None; params.len()];
        if pos.len() > params.len() {
            return parse_error(
                line,
                format!("`re.{word}` takes {} argument(s)", params.len()),
            );
        }
        for (k, v) in pos.iter().enumerate() {
            slots[k] = Some(v.clone());
        }
        for (key, v) in named {
            match params.iter().position(|p| p == key) {
                Some(k) => slots[k] = Some(v.clone()),
                None => {
                    return parse_error(
                        line,
                        format!("`re.{word}` takes no argument named `{key}`"),
                    )
                }
            }
        }
        let zero = || Expr::IntLit(0, line);
        let need = |k: usize| -> Result<Expr, LangError> {
            match &slots[k] {
                Some(v) => Ok(v.clone()),
                None => parse_error(line, format!("`re.{word}` needs `{}`", params[k])),
            }
        };
        let or_zero = |k: usize| slots[k].clone().unwrap_or_else(zero);
        Ok(match word {
            "search" | "match" | "fullmatch" => {
                let mode = match word {
                    "search" => 0,
                    "match" => 1,
                    _ => 2,
                };
                call(
                    pyrt::RX_FIND,
                    vec![need(0)?, need(1)?, or_zero(2), Expr::IntLit(mode, line)],
                    line,
                )
            }
            "findall" => call(pyrt::RX_FINDALL, vec![need(0)?, need(1)?, or_zero(2)], line),
            "finditer" => call(
                pyrt::RX_FINDITER,
                vec![need(0)?, need(1)?, or_zero(2), zero()],
                line,
            ),
            "sub" | "subn" => self.re_sub(
                need(0)?,
                need(1)?,
                need(2)?,
                or_zero(3),
                or_zero(4),
                word == "subn",
                line,
            ),
            "split" => call(
                pyrt::RX_SPLIT,
                vec![need(0)?, need(1)?, or_zero(2), or_zero(3)],
                line,
            ),
            "compile" => call(pyrt::RX_COMPILE, vec![need(0)?, or_zero(1)], line),
            _ => call(pyrt::RX_ESCAPE, vec![need(0)?], line),
        })
    }

    /// `re.sub(p, repl, s)`: with a text, the replacement is worked out in `pyre.rs`; with a
    /// function, the program calls it for each match first.
    #[allow(clippy::too_many_arguments)]
    fn re_sub(
        &self,
        pattern: Expr,
        repl: Expr,
        text: Expr,
        count: Expr,
        flags: Expr,
        subn: bool,
        line: usize,
    ) -> Expr {
        let which = if subn { pyrt::RX_SUBN } else { pyrt::RX_SUB };
        let with = |r: Expr| {
            call(
                which,
                vec![
                    pattern.clone(),
                    r,
                    text.clone(),
                    count.clone(),
                    flags.clone(),
                ],
                line,
            )
        };
        if matches!(repl, Expr::StrLit(..) | Expr::StrInterp(..)) {
            return with(repl);
        }
        let m = "__py_rm";
        let called = match &repl {
            Expr::Var(n, _) => call(n, vec![Expr::Var(m.into(), line)], line),
            other => call(
                habit_lift::APPLY,
                vec![other.clone(), Expr::Var(m.into(), line)],
                line,
            ),
        };
        let texts = Expr::ListComp {
            item: Box::new(called),
            vars: vec![m.to_string()],
            iter: Box::new(call(
                pyrt::RX_FINDITER,
                vec![pattern.clone(), text.clone(), flags.clone(), count.clone()],
                line,
            )),
            cond: None,
            line,
        };
        let function = matches!(&repl, Expr::Var(n, _) if self.user.contains_key(n.as_str()))
            || as_lambda(&repl).is_some();
        if function {
            return with(texts);
        }
        // A name that may hold a text or a function: settled when the program runs.
        Expr::Cond {
            cond: Box::new(Expr::Binary {
                op: BinOp::Eq,
                left: Box::new(call("type", vec![repl.clone()], line)),
                right: Box::new(Expr::StrLit("String".into(), line)),
                line,
            }),
            then_expr: Box::new(with(repl)),
            else_expr: Box::new(with(texts)),
            line,
        }
    }

    /// The methods of a pattern from `re.compile` and of a match.
    fn re_method(&self, target: &Expr, method: &str, args: &[Expr], line: usize) -> Option<Expr> {
        let t = target.clone();
        let zero = || Expr::IntLit(0, line);
        Some(match (method, args) {
            ("search" | "match" | "fullmatch", [s]) => {
                let mode = match method {
                    "search" => 0,
                    "match" => 1,
                    _ => 2,
                };
                call(
                    pyrt::RX_FIND,
                    vec![t, s.clone(), zero(), Expr::IntLit(mode, line)],
                    line,
                )
            }
            ("findall", [s]) => call(pyrt::RX_FINDALL, vec![t, s.clone(), zero()], line),
            ("finditer", [s]) => call(pyrt::RX_FINDITER, vec![t, s.clone(), zero(), zero()], line),
            ("sub" | "subn", [r, s]) => self.re_sub(
                t,
                r.clone(),
                s.clone(),
                zero(),
                zero(),
                method == "subn",
                line,
            ),
            ("sub" | "subn", [r, s, n]) => self.re_sub(
                t,
                r.clone(),
                s.clone(),
                n.clone(),
                zero(),
                method == "subn",
                line,
            ),
            ("split", [s]) if !matches!(s, Expr::StrLit(..)) => {
                call("__py_rx_split_or", vec![t, s.clone()], line)
            }
            ("group", [g]) => call(pyrt::RX_GROUP, vec![t, g.clone()], line),
            ("group" | "groups" | "groupdict" | "start" | "end" | "span", _) => call(
                pyrt::RX_METHOD,
                vec![
                    t,
                    Expr::StrLit(method.into(), line),
                    Expr::ListLit(args.to_vec(), line),
                ],
                line,
            ),
            _ => return None,
        })
    }

    /// What `hashlib` and `base64` are asked in a program with bytes. The digest and the
    /// base64 of a text's own bytes, wanted as a text, need no bytes in between: such lines
    /// are built into native programs too.
    fn bytes_call(&self, e: &mut Expr) -> bool {
        // The text behind `s.encode()` or `b"abc"`.
        fn encoded(e: &Expr) -> Option<&Expr> {
            let Expr::Call { name, args, .. } = e else {
                return None;
            };
            match args.as_slice() {
                [Expr::StrLit(op, _), Expr::ListLit(given, _)] if name == crate::pysys::LIB_FN => {
                    match (op.as_str(), given.as_slice()) {
                        ("b_encode", [text]) => Some(text),
                        ("b_lit", [text @ Expr::StrLit(s, _)]) if s.is_ascii() => Some(text),
                        ("b_data", [data]) => encoded(data),
                        _ => None,
                    }
                }
                _ => None,
            }
        }
        const KINDS: [&str; 6] = ["md5", "sha1", "sha224", "sha256", "sha384", "sha512"];
        let kind_of = |name: &str| {
            name.strip_prefix("__pl_hashlib_")
                .filter(|k| KINDS.contains(k))
                .map(str::to_string)
        };
        let new = match e {
            Expr::MethodCall {
                target,
                method,
                args,
                line,
            } if args.is_empty() => match (&**target, method.as_str()) {
                (Expr::Call { name, args, .. }, "hexdigest") => {
                    let (Some(kind), Some(text)) = (kind_of(name), args.first().and_then(encoded))
                    else {
                        return false;
                    };
                    let kind = Expr::StrLit(kind, *line);
                    library_call("digest_text", vec![kind, text.clone()], *line)
                }
                (Expr::Call { name, args, .. }, "decode") => {
                    let op = match name.as_str() {
                        "__pl_base64_b64encode" => "b64text",
                        "__pl_base64_urlsafe_b64encode" => "b64urltext",
                        _ => return false,
                    };
                    let Some(text) = args.first().and_then(encoded) else {
                        return false;
                    };
                    library_call(op, vec![text.clone()], *line)
                }
                (target, "digest")
                    if self.user.contains_key("__pl_hashlib_digest")
                        && !matches!(target, Expr::Var(n, _) if n == "self") =>
                {
                    call("__pl_hashlib_digest", vec![target.clone()], *line)
                }
                _ => return false,
            },
            Expr::Call { name, args, line } if kind_of(name).is_some() => {
                if let Some(data) = args.first_mut().filter(|a| as_named(a).is_none()) {
                    let given = std::mem::replace(data, Expr::UnitLit(*line));
                    *data = library_call("b_data", vec![given], *line);
                }
                // The defaults are still to be filled in.
                return false;
            }
            _ => return false,
        };
        *e = new;
        true
    }

    /// A method Ahsare has no method for, as a call of the helper that does it: files,
    /// sets, maps and texts (docs/DESIGN_V22.md). Every one of them was an error.
    fn method(&self, target: &Expr, method: &str, args: &[Expr], line: usize) -> Option<Expr> {
        let helper = |name: &str, rest: &[&Expr]| {
            let mut all = vec![target.clone()];
            all.extend(rest.iter().map(|e| (*e).clone()));
            Some(call(name, all, line))
        };
        let unit = Expr::UnitLit(line);
        let space = Expr::StrLit(" ".into(), line);
        match (method, args) {
            ("read", []) if self.bytes => helper("__py_b_fread", &[]),
            ("readline", []) if self.bytes => helper("__py_b_freadline", &[]),
            ("write", [data]) if self.bytes => helper("__py_b_fwrite", &[data]),
            ("read", []) => helper("__py_fread", &[]),
            ("readline", []) => helper("__py_freadline", &[]),
            ("readlines", []) => helper("__py_flines", &[]),
            ("write", [text]) => helper(FWRITE_FN, &[text]),
            ("close", []) => helper("__py_fclose", &[]),
            ("flush", []) => helper("__py_fflush", &[]),
            // Python's bytes are a kind of their own (docs/DESIGN_V90.md); a program of
            // Ahsare's keeps them as the text they hold (docs/DESIGN_V64.md).
            ("encode" | "decode", _) if self.python => {
                let mut all = vec![target.clone()];
                all.extend(args.iter().cloned());
                Some(library_call(&format!("b_{method}"), all, line))
            }
            ("hex", []) if self.bytes => Some(library_call("b_hex", vec![target.clone()], line)),
            ("to_bytes", _) if self.python => {
                let mut all = vec![target.clone()];
                all.extend(args.iter().cloned());
                Some(library_call("b_of_int", all, line))
            }
            ("from_bytes", _) if self.python && matches!(target, Expr::Var(n, _) if n == "int") => {
                Some(library_call("b_to_int", args.to_vec(), line))
            }
            ("fromhex", [text])
                if self.python && matches!(target, Expr::Var(n, _) if n == "bytes") =>
            {
                Some(library_call("b_fromhex", vec![text.clone()], line))
            }
            ("split" | "rsplit", [_, _])
            | ("strip" | "lstrip" | "rstrip" | "partition" | "rpartition", [_])
            | ("removeprefix" | "removesuffix", [_])
            | ("replace", [_, _, _])
            | ("lstrip" | "rstrip" | "splitlines" | "isdigit", [])
                if self.bytes && !matches!(target, Expr::StrLit(..)) =>
            {
                let name = format!("__py_b_{method}{}", args.len());
                helper(&name, &args.iter().collect::<Vec<_>>())
            }
            ("encode" | "decode", _) => Some(target.clone()),
            ("title", []) => helper("__py_title", &[]),
            ("swapcase", []) => helper("__py_swapcase", &[]),
            ("casefold", []) if self.python => {
                Some(library_call("casefold", vec![target.clone()], line))
            }
            ("casefold", []) => Some(Expr::MethodCall {
                target: Box::new(target.clone()),
                method: "lower".into(),
                args: Vec::new(),
                line,
            }),
            ("partition", [sep]) => helper("__py_partition", &[sep]),
            ("rpartition", [sep]) => helper("__py_rpartition", &[sep]),
            ("split", [Expr::UnitLit(_)]) => Some(Expr::MethodCall {
                target: Box::new(target.clone()),
                method: "split".into(),
                args: Vec::new(),
                line,
            }),
            ("split", [sep, n]) => helper("__py_split", &[sep, n]),
            ("replace", [a, b, n]) => helper("__py_replace_n", &[a, b, n]),
            ("translate", [table]) => helper("__py_translate", &[table]),
            ("popitem", []) => helper("__py_popitem", &[]),
            ("bit_length", []) => helper("__py_bit_length", &[]),
            ("writelines", [lines]) => helper("__py_writelines", &[lines]),
            ("maketrans", [a, b]) if matches!(target, Expr::Var(n, _) if n == "str") => {
                Some(call("__py_maketrans", vec![a.clone(), b.clone()], line))
            }
            ("fromkeys", [keys]) if matches!(target, Expr::Var(n, _) if n == "dict") => {
                Some(call("__py_fromkeys", vec![keys.clone(), unit], line))
            }
            ("fromkeys", [keys, v]) if matches!(target, Expr::Var(n, _) if n == "dict") => {
                Some(call("__py_fromkeys", vec![keys.clone(), v.clone()], line))
            }
            ("splitlines", [_]) => helper("__py_splitlines_kept", &[]),
            ("index", [part]) if self.python => helper("__py_index", &[part]),
            ("index", [part, from]) if self.python => {
                helper("__py_index_from", &[part, from, &Expr::UnitLit(line)])
            }
            ("index", [part, from, to]) if self.python => {
                helper("__py_index_from", &[part, from, to])
            }
            ("find", [part, from]) if self.python => {
                helper("__py_find_from", &[part, from, &Expr::UnitLit(line)])
            }
            ("find", [part, from, to]) if self.python => {
                helper("__py_find_from", &[part, from, to])
            }
            // `text.count(part, start[, end])`: a list's `count` takes one value only.
            ("count", [part, from]) if self.python => {
                helper("__py_count_from", &[part, from, &Expr::UnitLit(line)])
            }
            ("count", [part, from, to]) if self.python => {
                helper("__py_count_from", &[part, from, to])
            }
            ("rindex", [part]) => helper("__py_rindex", &[part]),
            ("isidentifier", []) => helper("__py_isidentifier", &[]),
            ("istitle", []) => helper("__py_istitle", &[]),
            ("rsplit", [sep, n]) => helper("__py_rsplit", &[sep, n]),
            ("rsplit", [] | [Expr::UnitLit(_)]) => Some(Expr::MethodCall {
                target: Box::new(target.clone()),
                method: "split".into(),
                args: vec![],
                line,
            }),
            ("rsplit", [sep]) => Some(Expr::MethodCall {
                target: Box::new(target.clone()),
                method: "split".into(),
                args: vec![sep.clone()],
                line,
            }),
            ("removeprefix", [p]) => helper("__py_removeprefix", &[p]),
            ("removesuffix", [p]) => helper("__py_removesuffix", &[p]),
            ("expandtabs", []) => helper("__py_expandtabs", &[&Expr::IntLit(8, line)]),
            ("expandtabs", [n]) => helper("__py_expandtabs", &[n]),
            ("issubset", [o]) => helper("__py_issubset", &[o]),
            ("issuperset", [o]) => {
                Some(call("__py_issubset", vec![o.clone(), target.clone()], line))
            }
            ("isdisjoint", [o]) => helper("__py_isdisjoint", &[o]),
            ("symmetric_difference", [o]) => helper("__py_symdiff", &[o]),
            ("splitlines", []) => helper("__py_splitlines", &[]),
            ("add", [v]) => match target {
                // `groups.setdefault(key, set()).add(v)`.
                Expr::Call { name, args: sd, .. } if name == "__py_setdefault" => {
                    let mut all = sd.clone();
                    all.push(v.clone());
                    Some(call("__py_sd_add", all, line))
                }
                _ => helper("__py_set_add", &[v]),
            },
            ("discard", [v]) => helper("__py_discard", &[v]),
            ("union", [o]) => helper("__py_union", &[o]),
            ("intersection", [o]) => helper("__py_intersection", &[o]),
            ("difference", [o]) => helper("__py_difference", &[o]),
            // The forms that change the set itself.
            ("difference_update", [o]) => helper("__py_isub_upd", &[o]),
            ("intersection_update", [o]) => helper("__py_iand_upd", &[o]),
            ("symmetric_difference_update", [o]) => helper("__py_ixor_upd", &[o]),
            ("setdefault", [k]) => helper("__py_setdefault", &[k, &unit]),
            ("setdefault", [k, d]) => helper("__py_setdefault", &[k, d]),
            // `groups.setdefault(key, []).append(v)`: the list that is in the map grows.
            ("append" | "push", [v]) => match target {
                Expr::Call { name, args: sd, .. } if name == "__py_setdefault" => {
                    let mut all = sd.clone();
                    all.push(v.clone());
                    Some(call("__py_sd_push", all, line))
                }
                _ => None,
            },
            ("pop", [k, d]) => helper("__py_pop_or", &[k, d]),
            // A list's `pop(i)` stays the list's: only a key that is a text, or a name
            // the program gives a map, makes it the map's.
            ("pop", [k]) => {
                // Any other `x.pop(k)` stays the list's call: under Python's rules a map that
                // gets it gives up the key when the line runs (stdlib.rs, `ahs_mm_pop_at`).
                let of_map = matches!(k, Expr::StrLit(..) | Expr::StrInterp(..))
                    || matches!(target, Expr::Var(n, _) if self.maps.contains(n));
                if of_map {
                    helper("__py_mpop", &[k])
                } else {
                    None
                }
            }
            ("popleft", []) => Some(Expr::MethodCall {
                target: Box::new(target.clone()),
                method: "pop".into(),
                args: vec![Expr::IntLit(0, line)],
                line,
            }),
            ("appendleft", [v]) => Some(Expr::MethodCall {
                target: Box::new(target.clone()),
                method: "insert".into(),
                args: vec![Expr::IntLit(0, line), v.clone()],
                line,
            }),
            ("isdigit" | "isnumeric" | "isdecimal", []) => helper("__py_isdigit", &[]),
            ("isalpha" | "isalnum" | "isspace" | "isupper" | "islower" | "capitalize", []) => {
                helper(&format!("__py_{method}"), &[])
            }
            ("isascii", []) if !self.python => helper("__py_isascii", &[]),
            ("zfill", [n]) => helper("__py_zfill", &[n]),
            ("rjust" | "ljust" | "center", [n]) => helper(&format!("__py_{method}"), &[n, &space]),
            ("rjust" | "ljust" | "center", [n, c]) => helper(&format!("__py_{method}"), &[n, c]),
            ("lstrip" | "rstrip", []) => helper(&format!("__py_{method}"), &[&unit]),
            ("lstrip" | "rstrip" | "strip", [chars]) => helper(&format!("__py_{method}"), &[chars]),
            _ => None,
        }
    }

    fn rewrite(&mut self, e: &mut Expr) -> Result<(), LangError> {
        if self.bytes && self.bytes_call(e) {
            return Ok(());
        }
        // A class with `__str__`: what is printed or made a text goes through it.
        if self.shown {
            let wrap = |x: &mut Expr, line: usize| {
                // In a program read by Python's rules the value is already on its way to
                // Python's text: the class's own `__str__` comes first.
                if let Expr::Call { name, args, .. } = x {
                    if (name == pyrt::STR_FN || name == pyrt::REPR_FN) && args.len() == 1 {
                        let inner = std::mem::replace(&mut args[0], Expr::UnitLit(line));
                        args[0] = call(habit_lift::SHOWN, vec![inner], line);
                        return;
                    }
                }
                if !matches!(
                    x,
                    Expr::StrLit(..) | Expr::IntLit(..) | Expr::FloatLit(..) | Expr::StrInterp(..)
                ) && as_named(x).is_none()
                {
                    let inner = std::mem::replace(x, Expr::UnitLit(line));
                    *x = call(habit_lift::SHOWN, vec![inner], line);
                }
            };
            match e {
                Expr::Call { name, args, .. }
                    if name == pyrt::REPR_FN
                        && args.len() == 1
                        && self.classes.methods.contains_key("__repr__") =>
                {
                    *name = "__py_reprd".into();
                }
                Expr::Call { name, args, line }
                    if (name == "str" || name == pyrt::STR_FN)
                        && args.len() == 1
                        && !self.user.contains_key(name.as_str()) =>
                {
                    if name == pyrt::STR_FN {
                        let inner = std::mem::replace(&mut args[0], Expr::UnitLit(*line));
                        args[0] = call(habit_lift::SHOWN, vec![inner], *line);
                    } else {
                        args.iter_mut().for_each(|x| wrap(x, *line));
                    }
                }
                Expr::StrInterp(parts, line) => {
                    for p in parts {
                        if let crate::ast::InterpPart::Expr(x) = p {
                            wrap(x, *line);
                        }
                    }
                }
                Expr::Call { name, args, line } if name == SPACED => {
                    if let Some(Expr::ListLit(all, _)) = args.first_mut() {
                        all.iter_mut().for_each(|x| wrap(x, *line));
                    }
                }
                Expr::Print { args, line } => {
                    args.iter_mut().for_each(|x| wrap(x, *line));
                }
                _ => {}
            }
        }
        match e {
            Expr::Call { name, .. }
                if name == NAMED || name == LAMBDA || name == SPREAD || name == SPREAD_KW =>
            {
                Ok(())
            }
            Expr::Call { name, args, line } => {
                let line = *line;
                // `heapq.heappush(h, v)` / `heapq.heappop(h)` on a name: the list method
                // itself, without the call of the prelude's helper around it.
                let heap = match (name.as_str(), args.len()) {
                    ("__py_heappush", 2) => Some(crate::stdlib::HEAP_PUSH),
                    ("__py_heappop", 1) => Some(crate::stdlib::HEAP_POP),
                    _ => None,
                };
                if let (Some(method), Some(Expr::Var(..))) = (heap, args.first()) {
                    let mut rest = std::mem::take(args);
                    let target = rest.remove(0);
                    *e = Expr::MethodCall {
                        target: Box::new(target),
                        method: method.to_string(),
                        args: rest,
                        line,
                    };
                    return Ok(());
                }
                if let Some(sig) = self.user.get(name.as_str()) {
                    if sig.rest.is_some() || sig.kw.is_some() || has_spread(args) {
                        if let Some(through) = Self::bind_starred(sig, args, line)? {
                            *e = through;
                        }
                        return Ok(());
                    }
                    return Self::bind(sig, args, line);
                }
                // `zip(*rows)`, `max(*xs)`: the spread list is what they take.
                if has_spread(args) && matches!(name.as_str(), "zip" | "max" | "min") {
                    let (list, _) = gather(std::mem::take(args), line);
                    *e = if name == "zip" {
                        call("__py_zip_all", vec![list], line)
                    } else {
                        call(name, vec![list], line)
                    };
                    return Ok(());
                }
                // `xs[::-1]`: the list or text reversed, in one step.
                if name == STEP_FN
                    && args.len() == 4
                    && matches!(args[1], Expr::UnitLit(_))
                    && matches!(args[2], Expr::UnitLit(_))
                    && is_minus_one(&args[3])
                    && !self.user.contains_key("reversed")
                {
                    let list = std::mem::replace(&mut args[0], Expr::UnitLit(line));
                    *e = call("reversed", vec![list], line);
                    return Ok(());
                }
                if name == FLOOR_DIV_FN && args.len() == 2 {
                    if let Some(fast) = habit_lift::floor_div(&args[0], &args[1], line) {
                        *e = fast;
                        return Ok(());
                    }
                }
                let named: Vec<(String, Expr)> = args
                    .iter()
                    .filter_map(|a| as_named(a).map(|(k, v)| (k.to_string(), v.clone())))
                    .collect();
                let pos: Vec<Expr> = args
                    .iter()
                    .filter(|a| as_named(a).is_none())
                    .cloned()
                    .collect();
                let get = |key: &str| named.iter().find(|(k, _)| k == key).map(|(_, v)| v);
                let only = |keys: &[&str]| named.iter().all(|(k, _)| keys.contains(&k.as_str()));
                let replacement = match (name.as_str(), pos.as_slice()) {
                    (n, _) if n.starts_with("__py_re_") => {
                        Some(self.re_call(n, &pos, &named, line)?)
                    }
                    ("sorted", [list]) if !named.is_empty() && only(&["key", "reverse"]) => {
                        Some(self.sorted(list.clone(), get("key"), get("reverse"), line)?)
                    }
                    // The first of the smallest or the largest key, in one pass.
                    ("min" | "max", [list]) if get("key").is_some() && only(&["key"]) => {
                        let pairs = self.by(get("key").unwrap_or(list), list.clone(), line)?;
                        let best = if name == "min" {
                            crate::stdlib::MINBY_FN
                        } else {
                            crate::stdlib::MAXBY_FN
                        };
                        match pairs {
                            Expr::Call { args, .. } => Some(call(best, args, line)),
                            other => Some(other),
                        }
                    }
                    ("map", [f, list]) if named.is_empty() => {
                        let (applied, x) = self.applied(f, line)?;
                        Some(Expr::ListComp {
                            item: Box::new(applied),
                            vars: vec![x],
                            iter: Box::new(list.clone()),
                            cond: None,
                            line,
                        })
                    }
                    ("sum", [list, start]) if self.python && named.is_empty() => Some(call(
                        "__py_sum_from",
                        vec![list.clone(), start.clone()],
                        line,
                    )),
                    // `map(f, xs, ys)`: a call for each group.
                    ("map", [f, lists @ ..]) if named.is_empty() && lists.len() > 1 => {
                        let (vars, item) = match lambda_parts(f) {
                            Some((vars, body)) if vars.len() == lists.len() => (vars, body),
                            _ => {
                                let vars: Vec<String> =
                                    lists.iter().map(|_| self.fresh()).collect();
                                let given: Vec<Expr> = vars.iter().map(|v| var(v, line)).collect();
                                let item = match f {
                                    Expr::Var(name, _) => call(name, given, line),
                                    other => {
                                        let mut all = vec![other.clone()];
                                        all.extend(given);
                                        call(habit_lift::APPLY, all, line)
                                    }
                                };
                                (vars, item)
                            }
                        };
                        Some(Expr::ListComp {
                            item: Box::new(item),
                            vars,
                            iter: Box::new(call(
                                "__py_zip_all",
                                vec![Expr::ListLit(lists.to_vec(), line)],
                                line,
                            )),
                            cond: None,
                            line,
                        })
                    }
                    ("filter", [f, list]) if named.is_empty() => {
                        // `filter(None, xs)`: what is not empty.
                        let (applied, x) = if matches!(f, Expr::UnitLit(_)) {
                            let x = self.fresh();
                            (var(&x, line), x)
                        } else {
                            self.applied(f, line)?
                        };
                        Some(Expr::ListComp {
                            item: Box::new(var(&x, line)),
                            vars: vec![x],
                            iter: Box::new(list.clone()),
                            cond: Some(Box::new(applied)),
                            line,
                        })
                    }
                    // `vars(args)`: what `parse_args` gives is a map; an object is its fields.
                    ("asdict" | "vars", [v]) if named.is_empty() => {
                        Some(library_call("asdict", vec![v.clone()], line))
                    }
                    ("range", [end]) if named.is_empty() => Some(Expr::Range {
                        start: Box::new(Expr::IntLit(0, line)),
                        end: Box::new(end.clone()),
                        line,
                    }),
                    ("range", [start, end]) if named.is_empty() => Some(Expr::Range {
                        start: Box::new(start.clone()),
                        end: Box::new(end.clone()),
                        line,
                    }),
                    ("range", [start, end, step]) if named.is_empty() => Some(call(
                        RANGE_FN,
                        vec![start.clone(), end.clone(), step.clone()],
                        line,
                    )),
                    ("enumerate", [list, start]) if named.is_empty() => {
                        Some(call(ENUMERATE_FN, vec![list.clone(), start.clone()], line))
                    }
                    ("enumerate", [list]) if get("start").is_some() && only(&["start"]) => {
                        let start = get("start").cloned().unwrap_or(Expr::IntLit(0, line));
                        Some(call(ENUMERATE_FN, vec![list.clone(), start], line))
                    }
                    ("frozenset", [])
                        if self.python
                            && named.is_empty()
                            && !self.user.contains_key("frozenset") =>
                    {
                        let none = Expr::ListLit(Vec::new(), line);
                        let set = call(pyrt::SET_FN, vec![none], line);
                        Some(call(
                            pyrt::MARK_FN,
                            vec![set, Expr::StrLit("frozenset".into(), line)],
                            line,
                        ))
                    }
                    ("frozenset", [value])
                        if self.python
                            && named.is_empty()
                            && !self.user.contains_key("frozenset") =>
                    {
                        let set = call(pyrt::SET_FN, vec![value.clone()], line);
                        Some(call(
                            pyrt::MARK_FN,
                            vec![set, Expr::StrLit("frozenset".into(), line)],
                            line,
                        ))
                    }
                    ("hash", [value])
                        if self.python && named.is_empty() && !self.user.contains_key("hash") =>
                    {
                        Some(library_call("hash", vec![value.clone()], line))
                    }
                    ("issubclass", [Expr::Var(a, _), Expr::Var(b, _)])
                        if self.python && self.classes.parents.contains_key(a.as_str()) =>
                    {
                        let below = self.classes.family(b).contains(&a.as_str());
                        Some(Expr::BoolLit(below, line))
                    }
                    ("isinstance", [value, kinds]) if named.is_empty() => {
                        Some(is_instance(value, kinds, self.classes, self.python, line)?)
                    }
                    ("tuple", [value]) if self.python && named.is_empty() => {
                        Some(call(pyrt::TUPLE_FN, vec![value.clone()], line))
                    }
                    ("tuple", []) if self.python && named.is_empty() => {
                        Some(Expr::ListLit(Vec::new(), crate::ast::tuple_line(line)))
                    }
                    (UNIQUE_FN, [Expr::ListLit(items, _)]) if self.python => {
                        let members = crate::habit_set::written_out(items.clone(), line);
                        Some(call(pyrt::SET_FN, vec![members], line))
                    }
                    ("set", []) if self.python && named.is_empty() => {
                        let none = Expr::ListLit(Vec::new(), line);
                        Some(call(pyrt::SET_FN, vec![none], line))
                    }
                    ("set", [value]) if self.python && named.is_empty() => {
                        Some(call(pyrt::SET_FN, vec![value.clone()], line))
                    }
                    ("list" | "tuple", [value]) if named.is_empty() => {
                        Some(list_of(value.clone(), line))
                    }
                    ("list" | "tuple" | "set", []) if named.is_empty() => {
                        Some(Expr::ListLit(Vec::new(), line))
                    }
                    ("bytes" | "bytearray", _)
                        if self.python && args.len() <= 2 && named.is_empty() =>
                    {
                        let op = if name == "bytes" {
                            "b_bytes"
                        } else {
                            "b_array"
                        };
                        Some(library_call(op, args.to_vec(), line))
                    }
                    ("str", [v, encoding]) if self.python && named.is_empty() => Some(
                        library_call("b_decode", vec![v.clone(), encoding.clone()], line),
                    ),
                    // `bytearray(n)`, `bytes(xs)`: lists of small numbers.
                    ("bytearray" | "bytes", [value]) if named.is_empty() => {
                        Some(call("__py_bytes", vec![value.clone()], line))
                    }
                    ("bytearray" | "bytes", []) if named.is_empty() => {
                        Some(Expr::ListLit(Vec::new(), line))
                    }
                    ("set", [value]) if named.is_empty() => {
                        Some(call(UNIQUE_FN, vec![value.clone()], line))
                    }
                    // `dict(zip(keys, values))`: no pairs made between the two.
                    (
                        "dict",
                        [Expr::Call {
                            name: zip,
                            args: two,
                            ..
                        }],
                    ) if named.is_empty()
                        && zip == "zip"
                        && two.len() == 2
                        && !has_spread(two)
                        && two.iter().all(|a| as_named(a).is_none())
                        && self.python
                        && !self.user.contains_key("zip") =>
                    {
                        Some(call("__py_dictzip", two.clone(), line))
                    }
                    // `dict(pairs)`, `dict(other)`.
                    ("dict", [value]) if named.is_empty() => {
                        Some(call(DICT_FN, vec![value.clone()], line))
                    }
                    // `dict()`, `dict(a=1, b=2)`.
                    ("dict", []) => Some(Expr::MapLit(
                        named
                            .iter()
                            .map(|(k, v)| (Expr::StrLit(k.clone(), line), v.clone()))
                            .collect(),
                        line,
                    )),
                    // `json.dumps(x, indent=2, sort_keys=True)`: as Python writes it.
                    ("json_encode", [v]) if !named.is_empty() && only(&JSON_NAMES) => {
                        Some(json_text(v, &get, line))
                    }
                    // `format(x, ",.2f")`.
                    ("format", [v, spec]) if named.is_empty() => {
                        Some(call(pyrt::FMT_FN, vec![v.clone(), spec.clone()], line))
                    }
                    ("iter", [v]) if named.is_empty() => Some(call(LIST_FN, vec![v.clone()], line)),
                    // `next(iter(s))`: the first member, without a list of them all.
                    ("next", [v]) if named.is_empty() => Some(match fresh_iter(v, self) {
                        Some(x) => call("__py_first", vec![x], line),
                        None => call("__py_next", vec![v.clone()], line),
                    }),
                    ("next", [v, d]) if named.is_empty() => Some(match fresh_iter(v, self) {
                        Some(x) => call("__py_first_or", vec![x, d.clone()], line),
                        None => call("__py_next_or", vec![v.clone(), d.clone()], line),
                    }),
                    ("hex", [v]) if named.is_empty() => Some(call(
                        pyrt::FMT_FN,
                        vec![v.clone(), Expr::StrLit("#x".into(), line)],
                        line,
                    )),
                    ("oct", [v]) if named.is_empty() => Some(call(
                        pyrt::FMT_FN,
                        vec![v.clone(), Expr::StrLit("#o".into(), line)],
                        line,
                    )),
                    ("bin", [v]) if named.is_empty() => Some(call(
                        pyrt::FMT_FN,
                        vec![v.clone(), Expr::StrLit("#b".into(), line)],
                        line,
                    )),
                    ("int", [v, base]) if named.is_empty() => {
                        Some(library_call("int", vec![v.clone(), base.clone()], line))
                    }
                    // Files, the command line and standard input (docs/DESIGN_V22.md).
                    ("open", [path]) if only(&["mode", "encoding", "newline", "errors"]) => {
                        let mode = get("mode")
                            .cloned()
                            .unwrap_or(Expr::StrLit("r".into(), line));
                        Some(call(self.open_fn(&mode), vec![path.clone(), mode], line))
                    }
                    ("open", [path, mode]) if only(&["encoding", "newline", "errors"]) => Some(
                        call(self.open_fn(mode), vec![path.clone(), mode.clone()], line),
                    ),
                    ("ord", [x]) if named.is_empty() => {
                        Some(call(pyrt::ORD_FN, vec![x.clone()], line))
                    }
                    ("chr", [x]) if named.is_empty() => {
                        Some(call(pyrt::CHR_FN, vec![x.clone()], line))
                    }
                    ("input", []) if named.is_empty() => {
                        Some(call(pyrt::STDIN_FN, vec![Expr::IntLit(2, line)], line))
                    }
                    ("input", [prompt]) if named.is_empty() => {
                        Some(call("__py_input", vec![prompt.clone()], line))
                    }
                    ("exit" | "quit" | pyrt::EXIT_FN, []) if named.is_empty() => {
                        Some(call(pyrt::EXIT_FN, vec![Expr::UnitLit(line)], line))
                    }
                    ("exit" | "quit", [status]) if named.is_empty() => {
                        Some(call(pyrt::EXIT_FN, vec![status.clone()], line))
                    }
                    // Stays a call until the lines that show a value are settled.
                    (NOP, [_, ..]) => Some(call(NOP, Vec::new(), line)),
                    (THREAD, []) if get("target").is_some() && only(&["target"]) => {
                        self.threads = true;
                        get("target").cloned()
                    }
                    (STDIN_READ, []) => {
                        Some(call(pyrt::STDIN_FN, vec![Expr::IntLit(0, line)], line))
                    }
                    (STDIN_LINE, []) => {
                        Some(call(pyrt::STDIN_FN, vec![Expr::IntLit(1, line)], line))
                    }
                    (STDIN_LINES, []) => Some(call(
                        "__py_keepends",
                        vec![call(pyrt::STDIN_FN, vec![Expr::IntLit(0, line)], line)],
                        line,
                    )),
                    (JSON_LOAD, [file]) if named.is_empty() => Some(call(
                        "json_decode",
                        vec![call("__py_fread", vec![file.clone()], line)],
                        line,
                    )),
                    (JSON_DUMP, [value, file]) if !named.is_empty() && only(&JSON_NAMES) => {
                        Some(call(
                            FWRITE_FN,
                            vec![file.clone(), json_text(value, &get, line)],
                            line,
                        ))
                    }
                    (JSON_DUMP, [value, file]) if named.is_empty() => Some(call(
                        FWRITE_FN,
                        vec![file.clone(), call("json_encode", vec![value.clone()], line)],
                        line,
                    )),
                    ("deque", []) if named.is_empty() => Some(Expr::ListLit(Vec::new(), line)),
                    ("deque", [value]) if named.is_empty() => Some(list_of(value.clone(), line)),
                    (
                        "bisect_left" | "bisect_right" | "bisect" | "insort" | "insort_left"
                        | "insort_right",
                        [list, v],
                    ) if named.is_empty() => {
                        let helper = match name.as_str() {
                            "bisect_left" => "__py_bisect_left",
                            "bisect_right" | "bisect" => "__py_bisect_right",
                            "insort_left" => "__py_insort_left",
                            _ => "__py_insort",
                        };
                        Some(call(helper, vec![list.clone(), v.clone()], line))
                    }
                    ("divmod", [a, b]) if named.is_empty() => {
                        Some(call("__py_divmod", vec![a.clone(), b.clone()], line))
                    }
                    // `max(a, b, c)`: the largest of a list of them.
                    ("max" | "min", [_, _, _, ..]) if named.is_empty() => {
                        Some(call(name, vec![Expr::ListLit(pos.clone(), line)], line))
                    }
                    ("max" | "min", [list]) if get("default").is_some() && only(&["default"]) => {
                        let default = get("default").cloned().unwrap_or(Expr::UnitLit(line));
                        let helper = if name == "max" {
                            "__py_max_or"
                        } else {
                            "__py_min_or"
                        };
                        Some(call(helper, vec![list.clone(), default], line))
                    }
                    ("bool", [value]) if named.is_empty() => Some(Expr::Unary {
                        op: UnaryOp::Not,
                        expr: Box::new(Expr::Unary {
                            op: UnaryOp::Not,
                            expr: Box::new(value.clone()),
                            line,
                        }),
                        line,
                    }),
                    _ => None,
                };
                if let Some(new) = replacement {
                    *e = new;
                    return Ok(());
                }
                let built_in = crate::stdlib::is_stdlib_function(name)
                    || crate::resolve::is_interp_builtin(name)
                    || pyrt::is_builtin(name)
                    || matches!(name.as_str(), "fmt" | "print");
                // A function value given named arguments: settled with its value, later.
                if let (Some((key, _)), true) = (named.first(), built_in) {
                    return parse_error(line, format!("`{name}` takes no argument named `{key}`"));
                }
                Ok(())
            }
            Expr::MethodCall {
                target,
                method,
                args,
                line,
            } => {
                let line = *line;
                // A method of a class of the program (docs/DESIGN_V24.md).
                if !self.plain_methods {
                    if let Some(all) = self.classes.methods.get(method.as_str()) {
                        // A name a list, a map or a text has too is settled by the value
                        // when the program runs; the defaults are given there.
                        let named = args.iter().any(|a| as_named(a).is_some());
                        let settled = !habit_lift::is_plain_method(method) || named;
                        if let ([only], true) = (all.as_slice(), settled) {
                            Self::bind(&only.sig, args, line)?;
                        } else if let Some(key) = args
                            .iter()
                            .find_map(as_named)
                            .map(|(key, _)| key.to_string())
                        {
                            // Classes whose heads read the names alike: whichever it is.
                            let mut read = Vec::new();
                            for m in all {
                                let mut mine = args.clone();
                                if Self::bind(&m.sig, &mut mine, line).is_ok() {
                                    read.push(mine);
                                }
                            }
                            let alike = read.len() == all.len()
                                && read.windows(2).all(|two| two[0] == two[1]);
                            if alike {
                                *args = read.swap_remove(0);
                            }
                            if !alike {
                                return parse_error(
                                line,
                                format!(
                                    "`.{method}()` is a method of more than one class: give `{key}` by its place"
                                ),
                            );
                            }
                        }
                        if let Some(function) = habit_lift::method_function(
                            self.classes,
                            method,
                            args.len(),
                            &mut self.dispatch,
                        ) {
                            let mut all = vec![(**target).clone()];
                            all.append(args);
                            *e = call(&function, all, line);
                            return Ok(());
                        }
                    }
                }
                // Python has no `x.f()` for a function `f`: a method there is a value's own.
                let own = !self.python && self.user.contains_key(method.as_str());
                if self.threads && args.is_empty() && !own {
                    match method.as_str() {
                        "start" => {
                            *e = call(habit_lift::APPLY, vec![(**target).clone()], line);
                            return Ok(());
                        }
                        "join" => {
                            *e = call(NOP, Vec::new(), line);
                            return Ok(());
                        }
                        _ => {}
                    }
                }
                if self.python && !own {
                    named_method(target, method, args, line);
                }
                if let Some((key, _)) = args.iter().find_map(as_named) {
                    return parse_error(
                        line,
                        format!("`.{method}()` takes no argument named `{key}`"),
                    );
                }
                if self.re && !own {
                    if let Some(new) = self.re_method(target, method, args, line) {
                        *e = new;
                        return Ok(());
                    }
                }
                match (method.as_str(), args.len()) {
                    // `m.get(key)`: the empty value when the key is missing.
                    ("get", 1) if !own => args.push(Expr::UnitLit(line)),
                    ("strip", 0) if !own => *method = "trim".to_string(),
                    ("copy", 0) if !own => {
                        *e = call(COPY_FN, vec![(**target).clone()], line);
                    }
                    ("update", 1) if !own => {
                        *e = call(UPDATE_FN, vec![(**target).clone(), args[0].clone()], line);
                    }
                    ("rfind", 1) if !own => {
                        *e = call(RFIND_FN, vec![(**target).clone(), args[0].clone()], line);
                    }
                    // On a name, the list method that empties it in place.
                    ("clear", 0) if !own && matches!(**target, Expr::Var(..)) => {
                        *method = crate::stdlib::CLEAR.to_string();
                    }
                    ("clear", 0) if !own => {
                        *e = call(CLEAR_FN, vec![(**target).clone()], line);
                    }
                    _ if !own => {
                        if let Some(new) = self.method(target, method, args, line) {
                            *e = new;
                        }
                    }
                    _ => {}
                }
                Ok(())
            }
            // `"%s has %d" % (name, n)`: a text on the left of `%` is a format.
            Expr::Binary {
                op: BinOp::Rem,
                left,
                right,
                line,
            } if matches!(**left, Expr::StrLit(..)) => {
                *e = call(
                    pyrt::PCT_FN,
                    vec![(**left).clone(), (**right).clone()],
                    *line,
                );
                Ok(())
            }
            _ => Ok(()),
        }
    }
}

/// Methods whose arguments Python names: `s.split(",", maxsplit=1)`, `d.update(b=2)`.
fn named_method(target: &Expr, method: &str, args: &mut Vec<Expr>, line: usize) {
    if !args.iter().any(|a| as_named(a).is_some()) {
        return;
    }
    let _ = target;
    let order: &[&str] = match method {
        "split" | "rsplit" => &["sep", "maxsplit"],
        "splitlines" => &["keepends"],
        "encode" | "decode" => &["encoding", "errors"],
        "to_bytes" => &["length", "byteorder", "signed"],
        "from_bytes" => &["bytes", "byteorder", "signed"],
        "expandtabs" => &["tabsize"],
        "update" => {
            // The named ones are the entries of a map.
            let (named, mut rest): (Vec<Expr>, Vec<Expr>) = std::mem::take(args)
                .into_iter()
                .partition(|a| as_named(a).is_some());
            let map = Expr::MapLit(
                named
                    .iter()
                    .filter_map(as_named)
                    .map(|(k, v)| (Expr::StrLit(k.to_string(), line), v.clone()))
                    .collect(),
                line,
            );
            let map = match rest.pop() {
                Some(first) => call(
                    pyrt::BOR_FN,
                    vec![call(DICT_FN, vec![first], line), map],
                    line,
                ),
                None => map,
            };
            *args = vec![map];
            return;
        }
        _ => return,
    };
    let mut slots: Vec<Option<Expr>> = vec![None; order.len()];
    for (at, a) in args.iter().enumerate() {
        let (at, value) = match as_named(a) {
            Some((key, v)) => match order.iter().position(|k| *k == key) {
                Some(at) => (at, v.clone()),
                None => return,
            },
            None => (at, a.clone()),
        };
        match slots.get_mut(at) {
            Some(slot) => *slot = Some(value),
            None => return,
        }
    }
    while matches!(slots.last(), Some(None)) {
        slots.pop();
    }
    *args = slots
        .into_iter()
        .map(|s| s.unwrap_or(Expr::UnitLit(line)))
        .collect();
}

/// The named arguments of `json.dumps` that are read; `default=str` is what the library's
/// paths and dates are already.
const JSON_NAMES: [&str; 5] = [
    "indent",
    "sort_keys",
    "ensure_ascii",
    "separators",
    "default",
];

/// `json.dumps(v, ..)` with named arguments.
fn json_text<'a>(v: &Expr, get: &dyn Fn(&str) -> Option<&'a Expr>, line: usize) -> Expr {
    let of = |key: &str| get(key).cloned().unwrap_or(Expr::UnitLit(line));
    library_call(
        "json",
        vec![
            v.clone(),
            of("indent"),
            of("sort_keys"),
            of("ensure_ascii"),
            of("separators"),
        ],
        line,
    )
}

/// Whether the program calls `re`: the token pass wrote its functions as `__py_re_..`.
fn uses_re(program: &mut Program) -> bool {
    let mut found = false;
    crate::desugar::walk_program_exprs(program, &mut |e| {
        if let Expr::Call { name, .. } = e {
            found |= name.starts_with("__py_re_");
        }
    });
    found
}

/// `list(x)` for a value that may be a list already: what is certainly one stays as it is.
fn list_of(value: Expr, line: usize) -> Expr {
    let certain = match &value {
        Expr::ListLit(..) | Expr::ListComp { .. } | Expr::Range { .. } => true,
        Expr::Call { name, .. } => {
            matches!(
                name.as_str(),
                "sorted" | "reversed" | "zip" | "enumerate" | LIST_FN | RANGE_FN | ENUMERATE_FN
            ) || name == crate::stdlib::BY_FN
        }
        Expr::MethodCall { method, .. } => {
            matches!(method.as_str(), "keys" | "values" | "items" | "split")
        }
        _ => false,
    };
    if certain {
        value
    } else {
        call(LIST_FN, vec![value], line)
    }
}

/// `isinstance(x, int)`, `isinstance(x, (int, float))`.
fn is_instance(
    value: &Expr,
    kinds: &Expr,
    classes: &Classes,
    python: bool,
    line: usize,
) -> Result<Expr, LangError> {
    let is_type = |name: &str| Expr::Binary {
        op: BinOp::Eq,
        left: Box::new(call("type", vec![value.clone()], line)),
        right: Box::new(Expr::StrLit(name.to_string(), line)),
        line,
    };
    let one = |kind: &Expr| -> Result<Expr, LangError> {
        // A class of the program: the class itself or one that inherits from it.
        if let Expr::Var(k, _) = kind {
            let family = classes.family(k);
            if let Some((first, rest)) = family.split_first() {
                return Ok(rest.iter().fold(is_type(first), |test, name| Expr::Binary {
                    op: BinOp::Or,
                    left: Box::new(test),
                    right: Box::new(is_type(name)),
                    line,
                }));
            }
        }
        if let (true, Expr::Var(k, _)) = (python, kind) {
            let asked = |kind: &str| {
                call(
                    "__py_isa",
                    vec![value.clone(), Expr::StrLit(kind.to_string(), line)],
                    line,
                )
            };
            match k.as_str() {
                // A Bool is a whole number to Python.
                "int" => {
                    return Ok(Expr::Binary {
                        op: BinOp::Or,
                        left: Box::new(is_type("Int")),
                        right: Box::new(is_type("Bool")),
                        line,
                    })
                }
                "list" | "tuple" | "set" | "frozenset" | "dict" | "NoneType" | "bytes"
                | "bytearray" => return Ok(asked(k)),
                "Counter" => return Ok(asked(k)),
                "object" => return Ok(Expr::BoolLit(true, line)),
                _ => {}
            }
        }
        // `type(None)` among the kinds.
        if let (true, Expr::Call { name, args, .. }) = (python, kind) {
            if name == "type" && matches!(args.as_slice(), [Expr::UnitLit(_)]) {
                return Ok(call(
                    "__py_isa",
                    vec![value.clone(), Expr::StrLit("NoneType".into(), line)],
                    line,
                ));
            }
        }
        let name = match kind {
            Expr::Var(k, _) => match k.as_str() {
                "int" => "Int",
                "float" => "Float",
                "str" => "String",
                "bool" => "Bool",
                "list" | "tuple" => "List",
                "dict" => "Map",
                _ => "",
            },
            _ => "",
        };
        if name.is_empty() {
            return parse_error(
                line,
                "`isinstance` knows `int`, `float`, `str`, `bool`, `list`, `tuple` and `dict`; `type(x)` gives a value's type as text".to_string(),
            );
        }
        Ok(Expr::Binary {
            op: BinOp::Eq,
            left: Box::new(call("type", vec![value.clone()], line)),
            right: Box::new(Expr::StrLit(name.to_string(), line)),
            line,
        })
    };
    match kinds {
        Expr::ListLit(items, _) if !items.is_empty() => {
            let mut test = one(&items[0])?;
            for kind in &items[1..] {
                test = Expr::Binary {
                    op: BinOp::Or,
                    left: Box::new(test),
                    right: Box::new(one(kind)?),
                    line,
                };
            }
            Ok(test)
        }
        kind => one(kind),
    }
}

/// Whether `e`, when it has a value, has a text: a written text, or an interpolated one.
fn surely_text(e: &Expr) -> bool {
    matches!(e, Expr::StrLit(..) | Expr::StrInterp(..))
}

/// A program whose handlers name kinds of error (docs/DESIGN_V26.md): `raise Missing("x")`
/// raises `Missing: x`, and the handlers learn which kind the program's own come from.
fn error_kinds(program: &mut Program, classes: &habit_lift::Classes, python: bool) {
    let table = classes
        .error_bases
        .iter()
        .map(|(name, base)| format!("{name}>{base}"))
        .collect::<Vec<_>>()
        .join(",");
    crate::desugar::walk_program_stmts(program, &mut |s| {
        let Stmt::Raise { value, line } = s else {
            return;
        };
        if let Expr::Call { name, args, .. } = value {
            if classes.errors.contains(name.as_str()) {
                let kind = Expr::StrLit(name.clone(), *line);
                if let Some(function) = classes.error_functions.get(name.as_str()) {
                    let message = call(function, std::mem::take(args), *line);
                    *value = call("__py_raised", vec![kind, message], *line);
                    return;
                }
                *value = match args.first() {
                    // `raise RuntimeError("bad", 3)`: its text is that of the tuple.
                    Some(_) if args.len() > 1 && python => {
                        let all =
                            Expr::ListLit(std::mem::take(args), crate::ast::tuple_line(*line));
                        call("__py_raised_many", vec![kind, all], *line)
                    }
                    Some(message) => Expr::Call {
                        name: "__py_raised".into(),
                        args: vec![kind, message.clone()],
                        line: *line,
                    },
                    None => kind,
                };
            }
        }
    });
    // `__py_raised("ValueError", m)` is `"ValueError: " + str(m)`; when `m` is surely a
    // text, the text is made where it stands, without calling the helper
    // (docs/DESIGN_V132.md).
    crate::desugar::walk_program_exprs(program, &mut |e| {
        let Expr::Call { name, args, line } = e else {
            return;
        };
        if name != "__py_raised" || args.len() != 2 || !surely_text(&args[1]) {
            return;
        }
        let Expr::StrLit(kind, _) = &args[0] else {
            return;
        };
        let head = format!("{kind}: ");
        *e = match &args[1] {
            Expr::StrLit(m, _) => Expr::StrLit(format!("{head}{m}"), *line),
            message => Expr::Binary {
                op: crate::ast::BinOp::Add,
                left: Box::new(Expr::StrLit(head, *line)),
                right: Box::new(message.clone()),
                line: *line,
            },
        };
    });
    // `except EvalErr as ex:` .. `ex.msg`, `ex.args`: the message the error was raised with.
    for f in &mut program.functions {
        name_kinds(&mut f.body);
    }
    name_kinds(&mut program.top_stmts);
    if table.is_empty() {
        return;
    }
    crate::desugar::walk_program_exprs(program, &mut |e| {
        if let Expr::Call { name, args, line } = e {
            let at = match name.as_str() {
                "__py_caught" | crate::pyrt::CATCHQ_FN => 2,
                "__py_message" | "__py_kind" => 1,
                _ => return,
            };
            if let Some(slot) = args.get_mut(at) {
                *slot = Expr::StrLit(table.clone(), *line);
            }
        }
    });
}

/// `def note(x, seen=[])`: the one list every call without `seen` is given, made once.
fn kept_defaults(program: &mut Program, sigs: &mut [Signature]) {
    let mut made: Vec<Stmt> = Vec::new();
    for sig in sigs.iter_mut().filter(|s| s.python) {
        for (at, default) in sig.defaults.iter_mut().enumerate() {
            if !matches!(default, Some(Expr::ListLit(..) | Expr::MapLit(..))) {
                continue;
            }
            let name = format!("__py_kept_{}_{at}", sig.name);
            if let Some(value) = default.replace(Expr::Var(name.clone(), 0)) {
                made.push(Stmt::Assign {
                    name,
                    value,
                    line: 0,
                });
            }
        }
    }
    program.top_stmts.splice(0..0, made);
}

/// `type(e).__name__` and `repr(e)` in the handler that took `e`: the kind of the error,
/// which its text alone no longer says.
fn name_kinds(body: &mut [Stmt]) {
    let mut at = 0;
    while at < body.len() {
        let taken = match &body[at] {
            Stmt::Assign {
                name,
                value: Expr::Call {
                    name: called, args, ..
                },
                ..
            } if called == "__py_message" && args.len() == 2 => Some((name.clone(), args.clone())),
            _ => None,
        };
        if let Some((held, args)) = taken {
            crate::desugar::walk_stmts(&mut body[at + 1..], &mut |e| {
                let line = match e {
                    Expr::FieldAccess { line, .. } | Expr::Call { line, .. } => *line,
                    _ => return,
                };
                let of_held = |e: &Expr, f: &str| {
                    matches!(e, Expr::Call { name, args, .. } if name == f
                        && matches!(args.as_slice(), [Expr::Var(n, _)] if *n == held))
                };
                let kind = || call("__py_kind", args.clone(), line);
                if matches!(e, Expr::FieldAccess { target, field, .. }
                    if field == "__name__" && of_held(target, "type"))
                {
                    *e = kind();
                } else if matches!(e, Expr::FieldAccess { target, field, .. }
                    if field == "args" && matches!(&**target, Expr::Var(n, _) if *n == held))
                {
                    *e = library_call("args_of", vec![Expr::Var(held.clone(), line), kind()], line);
                } else if of_held(e, "repr") {
                    *e = call(
                        "__py_error_repr",
                        vec![kind(), Expr::Var(held.clone(), line)],
                        line,
                    );
                }
            });
            held_fields(&mut body[at + 1..], &held);
        }
        match &mut body[at] {
            Stmt::If {
                then_body,
                else_body,
                ..
            } => {
                name_kinds(then_body);
                name_kinds(else_body);
            }
            Stmt::While { body, .. } | Stmt::For { body, .. } => name_kinds(body),
            Stmt::Try { body, handler, .. } => {
                name_kinds(body);
                name_kinds(handler);
            }
            _ => {}
        }
        at += 1;
    }
}

/// `e.msg` in the lines of the handler that took `e`. The same name is another value
/// elsewhere, and in a comprehension that loops with it.
fn held_fields(body: &mut [Stmt], held: &str) {
    let other = format!("{held}\0");
    let rename = |e: &mut Expr, from: &str, to: &str| {
        crate::desugar::walk_expr(e, &mut |x| {
            if let Expr::Var(n, _) = x {
                if n == from {
                    *n = to.to_string();
                }
            }
        });
    };
    crate::desugar::walk_stmts(body, &mut |e| {
        if let Expr::ListComp {
            item, vars, cond, ..
        } = e
        {
            if vars.iter().any(|v| v == held) {
                rename(item, held, &other);
                if let Some(c) = cond {
                    rename(c, held, &other);
                }
            }
        }
    });
    crate::desugar::walk_stmts(body, &mut |e| {
        let Expr::FieldAccess {
            target,
            field,
            line,
        } = e
        else {
            return;
        };
        if !matches!(&**target, Expr::Var(name, _) if name == held) {
            return;
        }
        let value = Expr::Var(held.to_string(), *line);
        let name = Expr::StrLit(field.clone(), *line);
        *e = match field.as_str() {
            "args" => library_call("args_of", vec![value], *line),
            "msg" | "message" | "reason" | "detail" | "text" | "error" => {
                library_call("kept_or", vec![value, name], *line)
            }
            _ => library_call("kept", vec![value, name], *line),
        };
    });
    crate::desugar::walk_stmts(body, &mut |e| {
        if let Expr::Var(n, _) = e {
            if *n == other {
                *n = held.to_string();
            }
        }
    });
}

/// The helper functions of [`PRELUDE`] named in `wanted`.
fn prelude(wanted: &BTreeSet<String>, python: bool) -> Result<Vec<FnDecl>, LangError> {
    // The second text is read only by a program that asks for one of its helpers.
    let first = |name: &String| PRELUDE.contains(&format!("fn {name}("));
    let texts = if wanted.iter().all(first) { 1 } else { 2 };
    let chunks = prelude_chunks();
    // A helper may call another: those come along. Only the helpers asked for are read
    // (each once per process), not the whole of both texts.
    let mut wanted = wanted.clone();
    let mut found: Vec<((usize, usize), FnDecl)> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    loop {
        let todo: Vec<String> = wanted
            .iter()
            .filter(|n| !seen.contains(*n))
            .cloned()
            .collect();
        if todo.is_empty() {
            break;
        }
        for name in todo {
            seen.insert(name.clone());
            let of_python = (python || OF_BOTH.contains(&name.as_str()))
                .then(|| format!("{OF_PYTHON}{name}"))
                .filter(|n| chunks.contains_key(n.as_str()));
            let Some(&(at, text)) = chunks.get(of_python.as_deref().unwrap_or(&name)) else {
                continue;
            };
            if at.0 == 1 && texts == 1 && !python {
                continue;
            }
            let (decl, calls) = prelude_fn(&name, text)?;
            wanted.extend(
                calls
                    .into_iter()
                    .filter(|c| c.starts_with("__py_") && !pyrt::is_builtin(c)),
            );
            found.push((at, decl));
        }
    }
    // In the order the texts give them, as when both texts were read whole.
    found.sort_by_key(|(at, _)| *at);
    Ok(found.into_iter().map(|(_, f)| f).collect())
}

/// Each helper of the two prelude texts: which text (0 or 1), where in it, and its text.
#[allow(clippy::type_complexity)]
fn prelude_chunks() -> &'static HashMap<String, ((usize, usize), &'static str)> {
    static CHUNKS: std::sync::OnceLock<HashMap<String, ((usize, usize), &'static str)>> =
        std::sync::OnceLock::new();
    CHUNKS.get_or_init(|| {
        let mut out = HashMap::new();
        for (which, text) in [PRELUDE, PRELUDE_FILES, PRELUDE_PYTHON]
            .into_iter()
            .enumerate()
        {
            // A helper starts at a line `fn name(` and runs to the next one.
            let mut starts: Vec<usize> = Vec::new();
            if text.starts_with("fn ") {
                starts.push(0);
            }
            starts.extend(text.match_indices("\nfn ").map(|(at, _)| at + 1));
            for (k, &at) in starts.iter().enumerate() {
                let end = starts.get(k + 1).copied().unwrap_or(text.len());
                let chunk = &text[at..end];
                let name = chunk["fn ".len()..]
                    .split(|c: char| c == '(' || c.is_whitespace())
                    .next()
                    .unwrap_or("");
                let name = if which == 2 {
                    format!("{OF_PYTHON}{name}")
                } else {
                    name.to_string()
                };
                out.insert(name, ((which, at), chunk));
            }
        }
        out
    })
}

/// The helper `name` read from its text, and the names it calls; read once per process.
fn prelude_fn(name: &str, text: &str) -> Result<(FnDecl, HashSet<String>), LangError> {
    type Read = HashMap<String, (FnDecl, HashSet<String>)>;
    static READ: std::sync::OnceLock<std::sync::Mutex<Read>> = std::sync::OnceLock::new();
    let read = READ.get_or_init(Default::default);
    // One name may have two texts: the text says which was read.
    let key = text;
    if let Some(hit) = read.lock().ok().and_then(|m| m.get(key).cloned()) {
        return Ok(hit);
    }
    let mut tokens = crate::lexer::lex_plain(text)?;
    // Line 0: a helper is not a line of the program, and a report shows none of its names.
    for t in &mut tokens {
        t.line = 0;
    }
    let mut fns = crate::parser::parse_raw(&tokens)?.functions;
    let Some(pos) = fns.iter().position(|f| f.name == name) else {
        return Err(LangError::ParseError {
            line: 0,
            msg: format!("internal: helper `{name}` not read"),
        });
    };
    let mut decl = fns.swap_remove(pos);
    let calls = calls_of(&mut decl.body);
    if let Ok(mut m) = read.lock() {
        m.insert(key.to_string(), (decl.clone(), calls.clone()));
    }
    Ok((decl, calls))
}

/// `-1` as written: the literal or the negated `1`.
fn is_minus_one(e: &Expr) -> bool {
    match e {
        Expr::IntLit(-1, _) => true,
        Expr::Unary {
            op: UnaryOp::Neg,
            expr,
            ..
        } => matches!(**expr, Expr::IntLit(1, _)),
        _ => false,
    }
}

/// What a model writes in an `.ahs` file as it would in Python or as Ahsare's other methods
/// are written (docs/SHORT_FORMS.md): `line.strip` for `line.strip()`, and `Item(*row)`.
fn plain_spellings(program: &mut Program) {
    // Methods of a text that no record of JSON has as a key.
    const BARE: [&str; 14] = [
        "strip",
        "lstrip",
        "rstrip",
        "isalpha",
        "isdigit",
        "isalnum",
        "isupper",
        "islower",
        "isspace",
        "isascii",
        "splitlines",
        "casefold",
        "swapcase",
        "capitalize",
    ];
    let mut own: HashSet<String> = program.functions.iter().map(|f| f.name.clone()).collect();
    let mut sizes: HashMap<String, usize> = HashMap::new();
    for m in &program.models {
        own.extend(m.fields.iter().map(|f| f.name.clone()));
        if m.fields.iter().all(|f| f.default.is_none()) {
            sizes.insert(m.name.clone(), m.fields.len());
        }
    }
    crate::desugar::walk_program_exprs(program, &mut |e| {
        let new = match e {
            Expr::FieldAccess {
                target,
                field,
                line,
            } if BARE.contains(&field.as_str()) && !own.contains(field.as_str()) => {
                Expr::MethodCall {
                    target: target.clone(),
                    method: field.clone(),
                    args: Vec::new(),
                    line: *line,
                }
            }
            Expr::Call { name, args, line } if args.len() == 1 => {
                let (Some(n), Some((Expr::Var(row, _), false))) =
                    (sizes.get(name.as_str()), as_spread(&args[0]))
                else {
                    return;
                };
                // As many as the record has fields, or the error of a wrong shape.
                let row = call(
                    crate::stdlib::UNPACK_FN,
                    vec![
                        Expr::Var(row.clone(), *line),
                        Expr::IntLit(*n as i64, *line),
                    ],
                    *line,
                );
                let part = |k: usize| Expr::Index {
                    target: Box::new(row.clone()),
                    index: Box::new(Expr::IntLit(k as i64, *line)),
                    line: *line,
                };
                call(name, (0..*n).map(part).collect(), *line)
            }
            _ => return,
        };
        *e = new;
    });
}

/// Runs over a parsed program: resolves named arguments and defaults, turns the calls this
/// file knows into what the language has, and adds the helper functions that are used.
#[allow(clippy::too_many_arguments)]
pub(crate) fn finish(
    program: &mut Program,
    sigs: &mut Vec<Signature>,
    nested: Vec<Nested>,
    classes: Vec<ClassDecl>,
    python: bool,
    kinds: bool,
    global_names: &[String],
    blocks: HashSet<String>,
) -> Result<(), LangError> {
    let lifts = !nested.is_empty() || !classes.is_empty();
    if python {
        kept_defaults(program, sigs);
    }
    if !python {
        plain_spellings(program);
    }
    let classes = habit_lift::declare_classes(program, classes, sigs, python)?;
    let mut candidates = std::collections::BTreeMap::new();
    habit_lift::lift_nested(program, nested, sigs, &mut candidates)?;
    if kinds {
        error_kinds(program, &classes, python);
    }
    if python {
        crate::habit_ops::type_names(program, &classes);
    }
    crate::habit_ops::operators(program, &classes)?;
    if python {
        crate::desugar::walk_program_exprs(program, &mut |e| {
            if let Expr::Var(n, line) = e {
                if n == "__file__" {
                    *e = library_call("program", Vec::new(), *line);
                }
            }
        });
    }
    {
        // A class or function of the program's own called `Counter` stays its own.
        let mut own: std::collections::BTreeSet<String> =
            program.functions.iter().map(|f| f.name.clone()).collect();
        own.extend(program.models.iter().map(|m| m.name.clone()));
        own.extend(classes.parents.keys().cloned());
        own.extend(classes.errors.iter().cloned());
        crate::habit_dict::default_maps(program, &own, &classes, python);
        if python {
            crate::habit_set::sets_as_maps(program, &own);
        }
    }
    // A class with `__format__`: what stands in an f-string goes through it.
    let formats = python && classes.methods.contains_key("__format__");
    if formats {
        crate::desugar::walk_program_exprs(program, &mut formatted);
    }
    if python {
        crate::habit_py::python_rules(program);
        // Records are shown with their fields as their class declares them.
        for (class, fields, told) in classes.orders.iter().rev() {
            let sorted = fields.len() < 2 || fields.is_sorted();
            if class.starts_with("__") || sorted && matches!(told, Expr::BoolLit(false, _)) {
                continue;
            }
            let names = fields.iter().map(|f| Expr::StrLit(f.clone(), 0)).collect();
            program.top_stmts.insert(
                0,
                Stmt::Expr {
                    expr: library_call(
                        "order",
                        vec![
                            Expr::StrLit(class.clone(), 0),
                            Expr::ListLit(names, 0),
                            told.clone(),
                        ],
                        0,
                    ),
                    line: 0,
                },
            );
        }
    }
    let sigs: &[Signature] = sigs;
    let mut user: HashMap<&str, &Signature> = HashMap::new();
    for sig in sigs {
        // Two functions of one name (a method of two models): neither is resolved by name.
        user.entry(sig.name.as_str()).or_insert(sig);
    }
    let mut rewriter = Rewriter {
        user,
        fresh: 0,
        maps: map_names(program),
        classes: &classes,
        dispatch: BTreeSet::new(),
        plain_methods: false,
        threads: false,
        shown: habit_lift::has_shown(&classes),
        python,
        re: uses_re(program),
        bytes: python && uses_bytes(program),
    };
    let mut failed: Option<LangError> = None;
    crate::desugar::walk_program_exprs(program, &mut |e| {
        if failed.is_none() {
            if let Err(err) = rewriter.rewrite(e) {
                failed = Some(err);
            }
        }
    });
    if let Some(err) = failed {
        return Err(err);
    }
    if formats {
        program.functions.push(habit_lift::format_function(
            &classes,
            FORMATTED,
            rewriter.shown,
        ));
    }
    if rewriter.shown {
        rewriter.shown = false;
        let nested = python && classes.methods.contains_key("__repr__");
        program
            .functions
            .push(habit_lift::shown_function(&classes, nested));
        if nested {
            crate::habit_ops::nested_reprs(program, &classes)?;
        }
    }
    if !python {
        habit_lift::write_back_loops(program, !classes.parents.is_empty(), blocks);
    }
    if python {
        // Two names for one object are one object there (docs/DESIGN_V69.md): nothing is
        // written back.
        crate::habit_loopvar::loop_names_live_on(program);
        crate::habit_py::new_lists(program);
    }
    // The functions that find a method by the value it is called on.
    rewriter.plain_methods = true;
    for (method, argc) in std::mem::take(&mut rewriter.dispatch) {
        let mut f = habit_lift::method_dispatcher(&classes, &method, argc);
        let mut failed: Option<LangError> = None;
        crate::desugar::walk_stmts(&mut f.body, &mut |e| {
            if failed.is_none() {
                if let Err(err) = rewriter.rewrite(e) {
                    failed = Some(err);
                }
            }
        });
        if let Some(err) = failed {
            return Err(err);
        }
        program.functions.push(f);
    }
    habit_lift::lift_values(program, sigs, &classes, candidates, lifts)?;
    crate::habit_ops::value_calls(program, &classes);
    // A named or spread argument nothing took.
    let mut left: Option<LangError> = None;
    crate::desugar::walk_program_exprs(program, &mut |e| {
        if left.is_some() {
            return;
        }
        if let Expr::Call { name, args, line } = e {
            if let Some((key, _)) = args.iter().find_map(as_named) {
                left = Some(LangError::ParseError {
                    line: *line,
                    msg: format!("`{name}` takes no argument named `{key}`"),
                });
            } else if has_spread(args) {
                left = Some(LangError::ParseError {
                    line: *line,
                    msg: format!(
                        "`*` and `**` before an argument work in a call of a function of the program, of a function value, of `print`, `zip`, `max` and `min`; not in a call of `{name}`"
                    ),
                });
            }
        }
    });
    if let Some(err) = left {
        return Err(err);
    }
    {
        // A `.py` file with no function of its own still reads its script by Python's rules.
        let py_file = python;
        let python: HashSet<&str> = sigs
            .iter()
            .filter(|s| s.python)
            .map(|s| s.name.as_str())
            .collect();
        habit_lift::fast_loops(program, &python);
        if lifts || py_file || !python.is_empty() {
            habit_lift::keep_block_names(program, &python, true, global_names);
        }
    }
    // A line that only calls a function declared with `def`, or one of the helpers of this
    // file, shows nothing: in Python a call line never prints what the call gives back.
    let quiet: HashSet<&str> = sigs
        .iter()
        .filter(|s| s.python)
        .map(|s| s.name.as_str())
        .collect();
    crate::desugar::walk_program_stmts(program, &mut |stmt| {
        let Stmt::Expr { expr, .. } = stmt else {
            return;
        };
        let inner = match expr {
            Expr::Call { name, args, .. } if name == crate::desugar::SHOW_MARK => match &args[..] {
                [Expr::Call { name, .. }]
                    if name.starts_with("__py_") || quiet.contains(name.as_str()) =>
                {
                    args.pop()
                }
                [Expr::MethodCall { method, .. }] if quiet.contains(method.as_str()) => args.pop(),
                _ => None,
            },
            _ => None,
        };
        if let Some(inner) = inner {
            *expr = inner;
        }
    });
    let mut wanted: BTreeSet<String> = BTreeSet::new();
    let mut stray: Option<LangError> = None;
    crate::desugar::walk_program_exprs(program, &mut |e| {
        let Expr::Call { name, line, .. } = e else {
            return;
        };
        if name == NOP {
            *e = Expr::UnitLit(*line);
        } else if name.starts_with("__py_") {
            wanted.insert(name.clone());
        } else if name == LAMBDA && stray.is_none() {
            stray = Some(LangError::ParseError {
                line: *line,
                msg: "A `lambda` stands where a built-in takes a function: `sorted(xs, key=lambda x: ..)`, `min`, `max`, `map(lambda x: .., xs)`, `filter`. Anywhere else, write a function with `def` and call it by its name".into(),
            });
        } else if name == NAMED && stray.is_none() {
            stray = Some(LangError::ParseError {
                line: *line,
                msg: "A named argument (`name=value`) stands in the call of one of the program's own functions".into(),
            });
        }
    });
    if let Some(err) = stray {
        return Err(err);
    }
    // What the interpreter runs itself (`pyrt.rs`) is no helper.
    let reaches_out = wanted.iter().any(|name| pyrt::needs_files(name));
    wanted.retain(|name| !pyrt::is_builtin(name));
    // A program that declares a function of a helper's name keeps its own.
    for f in &program.functions {
        wanted.remove(&f.name);
    }
    if wanted.is_empty() {
        if reaches_out {
            lend_file_access(program, &HashSet::new());
        }
        return Ok(());
    }
    let mut helpers = prelude(&wanted, python)?;
    // A helper calls built-ins (`fmt`, `len`); a function of the program with such a name
    // would be called in its place, so the program's own goes by another name.
    if program.contracts.is_empty() && program.examples.is_empty() {
        let mut called: HashSet<String> = HashSet::new();
        for h in &mut helpers {
            crate::desugar::walk_stmts(&mut h.body, &mut |e| {
                if let Expr::Call { name, .. } = e {
                    if !name.starts_with("__") {
                        called.insert(name.clone());
                    }
                }
            });
        }
        called.retain(|name| program.functions.iter().any(|f| f.name == *name));
        if !called.is_empty() {
            let own = |name: &str| format!("{name}__own");
            for f in &mut program.functions {
                if called.contains(&f.name) {
                    f.name = own(&f.name);
                }
            }
            crate::desugar::walk_program_exprs(program, &mut |e| {
                if let Expr::Call { name, .. } = e {
                    if called.contains(name.as_str()) {
                        *name = own(name);
                    }
                }
            });
        }
    }
    let with_files: HashSet<String> = helpers
        .iter()
        .filter(|f| f.capabilities.contains(CapabilityMask::FS))
        .map(|f| f.name.clone())
        .collect();
    if reaches_out || !with_files.is_empty() {
        lend_file_access(program, &with_files);
    }
    program.functions.extend(helpers);
    Ok(())
}

/// The names of the functions `body` calls, methods by their bare name.
fn calls_of(body: &mut [Stmt]) -> HashSet<String> {
    let mut out = HashSet::new();
    crate::desugar::walk_stmts(body, &mut |e| match e {
        Expr::Call { name, .. } => {
            out.insert(name.clone());
        }
        Expr::MethodCall { method, .. } => {
            out.insert(method.clone());
        }
        _ => {}
    });
    out
}

/// A function that opens a file the way Python does (`open(..)`, `os.path.exists`) says so
/// nowhere, and neither do its callers: each is given `uses FS` here. A function that calls
/// `file_read` itself still has to say so, as before; a run without file access (a tool
/// run, `--sandbox`) refuses the read or the write itself, whatever a function declares.
fn lend_file_access(program: &mut Program, helpers: &HashSet<String>) {
    let calls: Vec<HashSet<String>> = program
        .functions
        .iter_mut()
        .map(|f| calls_of(&mut f.body))
        .collect();
    let mut lent: HashSet<String> = HashSet::new();
    loop {
        let before = lent.len();
        for (f, calls) in program.functions.iter().zip(&calls) {
            let reaches = calls
                .iter()
                .any(|c| helpers.contains(c) || pyrt::needs_files(c) || lent.contains(c));
            if !lent.contains(&f.name) && reaches {
                lent.insert(f.name.clone());
                // A method is called by its bare name.
                if let Some((_, bare)) = f.name.rsplit_once("__") {
                    lent.insert(bare.to_string());
                }
            }
        }
        if lent.len() == before {
            break;
        }
    }
    for f in &mut program.functions {
        if lent.contains(&f.name) {
            f.capabilities = f.capabilities.union(CapabilityMask::FS);
        }
    }
}

/// Names a program gives a map (`m = {}`, `m = {"a": 1}`, `m = dict()`) and never a list.
fn map_names(program: &Program) -> HashSet<String> {
    fn visit(stmts: &[Stmt], maps: &mut HashSet<String>, other: &mut HashSet<String>) {
        for s in stmts {
            match s {
                Stmt::Let { name, value, .. } | Stmt::Assign { name, value, .. } => {
                    let is_map = match value {
                        Expr::MapLit(..) => true,
                        Expr::Call { name, .. } => name == "dict" || name == DICT_FN,
                        _ => false,
                    };
                    if is_map {
                        maps.insert(name.clone());
                    } else {
                        other.insert(name.clone());
                    }
                }
                Stmt::If {
                    then_body,
                    else_body,
                    ..
                } => {
                    visit(then_body, maps, other);
                    visit(else_body, maps, other);
                }
                Stmt::While { body, .. } | Stmt::For { body, .. } => visit(body, maps, other),
                Stmt::Try { body, handler, .. } => {
                    visit(body, maps, other);
                    visit(handler, maps, other);
                }
                _ => {}
            }
        }
    }
    let mut maps = HashSet::new();
    let mut other = HashSet::new();
    visit(&program.top_stmts, &mut maps, &mut other);
    for f in &program.functions {
        visit(&f.body, &mut maps, &mut other);
        // A parameter of that name may be given anything.
        for p in &f.params {
            other.insert(p.name.clone());
        }
    }
    for g in &program.globals {
        if matches!(g.init, Expr::MapLit(..)) {
            maps.insert(g.name.clone());
        } else {
            other.insert(g.name.clone());
        }
    }
    maps.retain(|m| !other.contains(m));
    maps
}

#[cfg(test)]
mod prelude_tests {
    use super::*;

    /// The helpers as they were found before: both texts read whole, then the wanted ones
    /// and those they call kept.
    fn whole(wanted: &BTreeSet<String>) -> Vec<FnDecl> {
        let first = |name: &String| PRELUDE.contains(&format!("fn {name}("));
        let sources: &[&str] = if wanted.iter().all(first) {
            &[PRELUDE]
        } else {
            &[PRELUDE, PRELUDE_FILES]
        };
        let mut all: Vec<FnDecl> = Vec::new();
        for source in sources {
            let mut tokens = crate::lexer::lex_plain(source).unwrap();
            for t in &mut tokens {
                t.line = 0;
            }
            all.extend(crate::parser::parse_raw(&tokens).unwrap().functions);
        }
        let mut wanted = wanted.clone();
        let needs: Vec<(String, HashSet<String>)> = all
            .iter_mut()
            .map(|f| (f.name.clone(), calls_of(&mut f.body)))
            .collect();
        loop {
            let before = wanted.len();
            for (name, calls) in &needs {
                if wanted.contains(name) {
                    wanted.extend(
                        calls
                            .iter()
                            .filter(|c| c.starts_with("__py_") && !pyrt::is_builtin(c))
                            .cloned(),
                    );
                }
            }
            if wanted.len() == before {
                break;
            }
        }
        all.into_iter()
            .filter(|f| wanted.contains(&f.name))
            .collect()
    }

    /// The helpers as text, with the parser's hidden names (`__for_item_7`) numbered in the
    /// order they first appear: reading one helper alone numbers them from 1, and they are
    /// names inside the helper only.
    fn shown(fns: &[FnDecl]) -> String {
        let text = format!("{fns:?}");
        let mut seen: HashMap<String, usize> = HashMap::new();
        let mut out = String::with_capacity(text.len());
        let mut rest = text.as_str();
        while let Some(at) = rest.find("\"__") {
            out.push_str(&rest[..at + 1]);
            let tail = &rest[at + 1..];
            let end = tail.find('"').unwrap_or(tail.len());
            let name = &tail[..end];
            let digits = name.len() - name.trim_end_matches(|c: char| c.is_ascii_digit()).len();
            if digits > 0 && name[..name.len() - digits].ends_with('_') {
                let n = seen.len() + 1;
                let k = *seen.entry(name.to_string()).or_insert(n);
                out.push_str(&format!("{}{k}", &name[..name.len() - digits]));
            } else {
                out.push_str(name);
            }
            rest = &tail[end..];
        }
        out.push_str(rest);
        out
    }

    #[test]
    fn each_helper_read_alone_is_the_helper_read_with_the_whole_text() {
        let names: Vec<String> = prelude_chunks()
            .keys()
            .filter(|n| !n.starts_with(OF_PYTHON))
            .map(|n| n.to_string())
            .collect();
        assert!(names.len() > 60, "{}", names.len());
        for name in &names {
            let wanted: BTreeSet<String> = [name.clone()].into_iter().collect();
            let (alone, read) = (prelude(&wanted, false).unwrap(), whole(&wanted));
            assert_eq!(alone.len(), read.len(), "{name}");
            for (a, b) in alone.iter().zip(&read) {
                assert_eq!(
                    shown(std::slice::from_ref(a)),
                    shown(std::slice::from_ref(b)),
                    "{name}"
                );
            }
        }
        // Several at once, from both texts, and a name that is no helper.
        let mut all: BTreeSet<String> = names.iter().cloned().collect();
        all.insert("__py_no_such_helper".into());
        let names_of = |fns: &[FnDecl]| fns.iter().map(|f| f.name.clone()).collect::<Vec<_>>();
        let read = whole(&all);
        assert_eq!(names_of(&prelude(&all, false).unwrap()), names_of(&read));
        // Read twice: the second time from what the process kept.
        let again = prelude(&all, false).unwrap();
        for (a, b) in again.iter().zip(&read) {
            assert_eq!(
                shown(std::slice::from_ref(a)),
                shown(std::slice::from_ref(b))
            );
        }
    }
}
