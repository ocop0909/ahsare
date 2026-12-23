//! A Python program that uses what Ahsare lacks is handed to the machine's own Python, when
//! there is one (docs/DESIGN_V98.md). Only a plain run is, and only when nothing the program
//! did can be seen: its output is still held, and it changed no file, started no program and
//! wrote nothing to the error stream. `AHSARE_PYTHON=0` turns this off;
//! `AHSARE_PYTHON=<program>` names the Python to use.

use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::OnceLock;

const SETTING: &str = "AHSARE_PYTHON";

struct Plain {
    file: String,
    folder: Option<PathBuf>,
}

static PLAIN: OnceLock<Plain> = OnceLock::new();

/// Says that this process is a plain run of `file`: it may be handed over.
pub fn allow(file: &str) {
    let _ = PLAIN.set(Plain {
        file: file.to_string(),
        folder: std::env::current_dir().ok(),
    });
}

/// The program stopped with `error` (its first line), at `line`. Hands it over and ends the
/// process with Python's status, or comes back.
pub fn consider(error: &str, line: Option<usize>, began: bool, source: &str) {
    let Some(plain) = PLAIN.get() else {
        return;
    };
    if !ahsare_lang::has_python_rules(source)
        || !is_gap(error, began, source)
        || began && !ahsare_lang::disk::untouched()
    {
        return;
    }
    let Some(python) = python() else {
        return;
    };
    let first = error.split(". Write this part").next().unwrap_or(error);
    let shown: String = first.chars().take(160).collect();
    let at = line.map(|n| format!(" at line {n}")).unwrap_or_default();
    eprintln!("ahsare: run by {python} instead; Ahsare stopped{at}: {shown}");
    if let Some(status) = run(plain, &python, source) {
        std::process::exit(status);
    }
}

fn run(plain: &Plain, python: &str, source: &str) -> Option<i32> {
    let mut command = Command::new(python);
    let mut input = crate::run_auto::stdin_copy();
    match plain.file.as_str() {
        "-c" => {
            command.args(["-c", source]);
        }
        "<stdin>" => {
            command.arg("-");
            input = Some(source.as_bytes().to_vec());
        }
        file => {
            command.arg(file);
        }
    }
    command.args(
        ahsare_lang::program_args_now()
            .unwrap_or_default()
            .iter()
            .skip(1),
    );
    if let Some(folder) = &plain.folder {
        command.current_dir(folder);
    }
    command.env(SETTING, "0");
    if input.is_some() {
        command.stdin(Stdio::piped());
    }
    let mut child = command.spawn().ok()?;
    if let (Some(mut pipe), Some(bytes)) = (child.stdin.take(), input) {
        let _ = pipe.write_all(&bytes);
    }
    let status = child.wait().ok()?;
    #[cfg(unix)]
    if let Some(signal) = std::os::unix::process::ExitStatusExt::signal(&status) {
        return Some(128 + signal);
    }
    Some(status.code().unwrap_or(1))
}

/// The Python of this machine that answers as Python 3.
fn python() -> Option<String> {
    let names = match std::env::var(SETTING) {
        Ok(set) if matches!(set.trim(), "0" | "off" | "no") => return None,
        Ok(set) if !set.trim().is_empty() => vec![set.trim().to_string()],
        _ => vec!["python3".to_string(), "python".to_string()],
    };
    names.into_iter().find(|name| {
        Command::new(name)
            .args(["-c", "import sys; sys.exit(sys.version_info < (3,))"])
            .env(SETTING, "0")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    })
}

/// Python's built-in names that Ahsare may not know.
const BUILTINS: &str = " __import__ aiter anext ascii bin breakpoint bytearray bytes callable \
    chr classmethod compile complex delattr dict dir divmod enumerate eval exec filter float \
    format frozenset getattr globals hasattr hash hex id input int isinstance issubclass iter \
    len list locals map memoryview next object oct open ord pow property range repr reversed \
    round set setattr slice sorted staticmethod str sum super tuple type vars zip __name__ \
    __file__ __doc__ __builtins__ NotImplemented Ellipsis exit quit ";

/// Errors that are the program's own: Python would stop at the same place.
const OWN: &[&str] = &[
    "by zero",
    "out of bounds",
    "from an empty list",
    "of an empty list",
    "not found in map",
    "JSON decoding failed",
    "No such file",
    "Permission denied",
    "Maximum call depth",
    " limit",
    "ssertion",
    "Cannot convert",
];

/// Whether `error` may be something Ahsare lacks, and not a mistake in the program.
fn is_gap(error: &str, began: bool, source: &str) -> bool {
    let quoted = || error.split('`').nth(1).unwrap_or("");
    if error.contains("unknown symbol `") || error.contains("Unknown function `") {
        // A name nobody gave a value: told before anything runs, which Python does not do.
        let name = quoted();
        return BUILTINS.contains(&format!(" {name} ")) || imported(source, name);
    }
    if error.contains(" argument(s), got ") && source.contains(&format!("def {}(", quoted())) {
        return false;
    }
    if !began {
        return true;
    }
    if OWN.iter().any(|own| error.contains(own)) {
        return false;
    }
    // `KeyError: 'a'`, `Mine: text`: raised by the program, or as Python raises it. The other
    // three are also how a missing method or operator is told.
    let kind = error.split(": ").next().unwrap_or("");
    let is_kind = kind.starts_with(|c: char| c.is_alphabetic() || c == '_')
        && kind.chars().all(|c| c.is_alphanumeric() || c == '_');
    !is_kind || matches!(kind, "TypeError" | "AttributeError" | "NameError")
}

/// Whether a line of `source` imports `name`.
fn imported(source: &str, name: &str) -> bool {
    let word = |c: char| c.is_alphanumeric() || c == '_';
    source
        .lines()
        .map(str::trim_start)
        .filter(|l| l.starts_with("import ") || l.starts_with("from "))
        .any(|l| l.split(|c| !word(c)).any(|w| w == name))
}

#[cfg(test)]
mod tests {
    use super::is_gap;

    #[test]
    fn a_mistake_of_the_program_is_not_a_gap() {
        let source = "import heapq\ndef add(a, b):\n    return a + b\n";
        assert!(!is_gap("unknown symbol `totl`", false, source));
        assert!(!is_gap(
            "Function `add` expects 2 argument(s), got 3",
            false,
            source
        ));
        assert!(!is_gap("KeyError: 'a'", true, source));
        assert!(!is_gap("Mine: no", true, source));
        assert!(!is_gap("Division by zero", true, source));
        assert!(!is_gap("List index 3 out of bounds (len=2)", true, source));
    }

    #[test]
    fn what_ahsare_lacks_is() {
        let source = "import heapq\nfrom a import (b, c)\n";
        assert!(is_gap("unknown symbol `setattr`", false, source));
        assert!(is_gap("unknown symbol `heapq`", false, source));
        assert!(is_gap("Ahsare has no module `numpy`", false, source));
        assert!(is_gap("Cannot apply `-` to List and Map", true, source));
        assert!(is_gap("Map has no method `.match()`", true, source));
        assert!(is_gap("AttributeError: 'x' has no y", true, source));
    }
}
