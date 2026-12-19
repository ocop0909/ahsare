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

/// Whether a function of this file reads or changes files: it needs `uses FS`.
pub(crate) fn needs_files(name: &str) -> bool {
    name == EXISTS_FN || name == APPEND_FN
}

/// How the error starts that ends a run on the program's own wish. No `try` takes it.
pub(crate) const EXIT_PREFIX: &str = "The program ended itself with status ";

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

/// Gives the program its command line (`sys.argv`: the program's path, then the arguments)
/// and with it the standard input of this process. `None` takes both away again.
pub fn set_program_args(args: Option<Vec<String>>) {
    if let Ok(mut slot) = ARGS.write() {
        *slot = args;
    }
}

/// Whether `name` is one of this file's functions, with its number of arguments.
pub(crate) fn arity(name: &str) -> Option<usize> {
    Some(match name {
        OUT_FN | ERR_FN | EXIT_FN | STDIN_FN | EXISTS_FN | ORD_FN | CHR_FN => 1,
        ARGV_FN | NOW_FN => 0,
        APPEND_FN => 2,
        _ => return None,
    })
}

pub(crate) fn is_builtin(name: &str) -> bool {
    name.starts_with("__py_") && arity(name).is_some()
}

/// A new run starts with no open line.
pub(crate) fn reset() {
    LINE_OPEN.with(|o| o.set(false));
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
        _ => None,
    }
}

#[cold]
#[inline(never)]
pub(crate) fn call(name: &str, args: &[Value], logs: &mut Vec<String>) -> Result<Value, LangError> {
    let want = arity(name).unwrap_or(0);
    if args.len() != want {
        return Err(err(format!(
            "Function `{name}` expects {want} argument(s), got {}",
            args.len()
        )));
    }
    match name {
        OUT_FN => {
            write(logs, text(&args[0], "sys.stdout.write")?);
            Ok(Value::Unit)
        }
        ERR_FN => {
            let line = text(&args[0], "sys.stderr.write")?;
            #[cfg(not(target_arch = "wasm32"))]
            {
                use std::io::Write;
                let _ = std::io::stderr().write_all(line.as_bytes());
            }
            let _ = line;
            Ok(Value::Unit)
        }
        ARGV_FN => Ok(Value::list(
            program_args()
                .unwrap_or_default()
                .into_iter()
                .map(Value::Str)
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
            read_stdin(mode, what)
        }
        EXISTS_FN => {
            let path = text(&args[0], "os.path.exists")?;
            crate::tools::files_allowed("os.path.exists", path)?;
            Ok(Value::Bool(std::path::Path::new(path).exists()))
        }
        APPEND_FN => {
            use std::io::Write;
            let path = text(&args[0], "write")?;
            let added = text(&args[1], "write")?;
            crate::tools::files_allowed("write", path)?;
            std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)
                .and_then(|mut f| f.write_all(added.as_bytes()))
                .map_err(|e| err(format!("write failed for `{path}`: {e}")))?;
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
                .map(|c| Value::Str(c.to_string()))
                .ok_or_else(|| err(format!("`chr`: {n} is not a character's number"))),
            other => Err(err(format!(
                "`chr` needs an Int, found {}",
                crate::stdlib::type_name(other)
            ))),
        },
        NOW_FN => {
            #[cfg(not(target_arch = "wasm32"))]
            let seconds = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs_f64())
                .unwrap_or(0.0);
            #[cfg(target_arch = "wasm32")]
            let seconds = 0.0;
            Ok(Value::Float(seconds))
        }
        _ => Err(LangError::UnknownSymbol(name.to_string())),
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn read_stdin(mode: i64, what: &str) -> Result<Value, LangError> {
    use std::io::{BufRead, Read};
    let stdin = std::io::stdin();
    let mut out = String::new();
    let read = if mode == 0 {
        stdin.lock().read_to_string(&mut out)
    } else {
        stdin.lock().read_line(&mut out)
    };
    let n = read.map_err(|e| err(format!("`{what}` could not read standard input: {e}")))?;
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
    Ok(Value::Str(out))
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
        let e = call(EXIT_FN, &[Value::Int(3)], &mut Vec::new()).unwrap_err();
        assert_eq!(exit_status(&e), Some(3));
        assert_eq!(exit_status(&err("other".into())), None);
    }
}
