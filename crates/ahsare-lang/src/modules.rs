//! File modules: `import "path.ahs"` / `al "path.ahs"`.
//!
//! An import line must start at column 0 and name a file relative to the importing file
//! (`.ahs` is added when the name has no extension). An imported module may contain only `fn`
//! and `model` declarations (and its own imports); every module is loaded once, however many
//! files import it, so import cycles are harmless. All names share one namespace, and a name
//! declared in two files is an error that names both places.
//!
//! The loader builds one [`SourceBundle`]: the entry file keeps its own line numbers (each
//! import line becomes an empty line) and the modules are appended after it. Every later stage
//! (checker, interpreter, native compiler) works on the bundle's source unchanged, and
//! [`SourceBundle::locate`] maps a bundle line back to its file and line for diagnostics.

use crate::{lexer, parser, LangError};
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::path::{Path, PathBuf};

/// Most modules one program may load (entry file included).
pub const MAX_MODULES: usize = 512;

/// One file of a bundle.
#[derive(Clone, Debug)]
struct Segment {
    /// Path as written for the user (entry path, or the import path joined to its directory).
    display: String,
    /// Original file text (import lines intact), for source snippets in diagnostics.
    text: String,
    /// 1-based bundle line of the file's first line.
    first_line: usize,
}

/// A program and the modules it imports, joined into one source.
#[derive(Clone, Debug)]
pub struct SourceBundle {
    /// The joined source every later stage reads.
    pub source: String,
    segments: Vec<Segment>,
}

/// A failure while loading modules, located in the file where it happened.
#[derive(Clone, Debug, PartialEq)]
pub struct ModuleError {
    /// File the error belongs to (as displayed to the user).
    pub file: String,
    /// 1-based line in `file` (0 when unknown).
    pub line: usize,
    /// `true` for import problems (missing file, bad import line, forbidden content,
    /// duplicate names); `false` when `error` is the module's own lex/parse error.
    pub is_import: bool,
    /// Underlying error; its line, if any, is the line in `file`.
    pub error: LangError,
    /// Source text of `file`, for the snippet.
    text: String,
}

impl fmt::Display for ModuleError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}: {}", self.file, self.line, self.error)
    }
}

impl ModuleError {
    fn import(file: &str, line: usize, text: &str, msg: String) -> Self {
        ModuleError {
            file: file.to_string(),
            line,
            is_import: true,
            error: LangError::ParseError { line, msg },
            text: text.to_string(),
        }
    }

    /// Source-mapped diagnostic, like [`LangError::format_diagnostic`].
    pub fn format_diagnostic(&self) -> String {
        self.error.format_diagnostic(&self.file, &self.text)
    }
}

/// Parsed `import "x"` / `al "x"` line: the quoted path, if the line is an import.
fn import_target(line: &str) -> Option<Result<String, String>> {
    let rest = line
        .strip_prefix("import")
        .or_else(|| line.strip_prefix("al"))?;
    if !rest.starts_with([' ', '\t']) {
        return None;
    }
    let rest = rest.trim_start();
    if !rest.starts_with('"') {
        // `al = 3` or `import(x)`: an ordinary statement, not an import.
        return None;
    }
    let body = &rest[1..];
    let Some(end) = body.find('"') else {
        return Some(Err("unterminated import path".into()));
    };
    let path = &body[..end];
    let tail = body[end + 1..].trim();
    if !(tail.is_empty() || tail.starts_with('#')) {
        return Some(Err(format!("unexpected `{tail}` after the import path")));
    }
    if path.is_empty() || path.contains(['{', '}', '\\']) {
        return Some(Err(format!(
            "invalid import path \"{path}\" (use a plain relative path with `/`)"
        )));
    }
    Some(Ok(path.to_string()))
}

/// Text with import lines blanked, and the imports found (bundle-independent line numbers).
/// Import lines of a file: 1-based line and the path (or why the line is malformed).
type ImportLines = Vec<(usize, Result<String, String>)>;

fn split_imports(text: &str) -> (String, ImportLines) {
    let mut out = String::with_capacity(text.len());
    let mut imports = Vec::new();
    for (i, raw) in text.split('\n').enumerate() {
        let line = raw.strip_suffix('\r').unwrap_or(raw);
        match import_target(line) {
            Some(target) => imports.push((i + 1, target)),
            None => out.push_str(line),
        }
        out.push('\n');
    }
    out.pop();
    (out, imports)
}

/// `a/b/../c/./d` -> `a/c/d` without touching the filesystem (leading `..` are kept).
fn lexical_normalize(path: &Path) -> PathBuf {
    use std::path::Component;
    let mut out: Vec<Component<'_>> = Vec::new();
    for c in path.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => match out.last() {
                Some(Component::Normal(_)) => {
                    out.pop();
                }
                Some(Component::RootDir | Component::Prefix(_)) => {}
                _ => out.push(c),
            },
            other => out.push(other),
        }
    }
    out.iter().collect()
}

/// Module path as shown in diagnostics: `/`-separated on every platform.
fn display_path(path: &Path) -> String {
    let shown = path.display().to_string();
    if std::path::MAIN_SEPARATOR == '\\' {
        shown.replace('\\', "/")
    } else {
        shown
    }
}

fn with_extension(path: &str) -> PathBuf {
    let p = PathBuf::from(path);
    if p.extension().is_none() {
        p.with_extension("ahs")
    } else {
        p
    }
}

/// Loads `path` and every module it imports, transitively.
pub fn load_bundle(path: &Path) -> Result<SourceBundle, ModuleError> {
    let entry_display = path.display().to_string();
    let entry_text = std::fs::read_to_string(path).map_err(|e| ModuleError {
        file: entry_display.clone(),
        line: 0,
        is_import: true,
        error: LangError::RuntimeError(format!("cannot read `{entry_display}`: {e}")),
        text: String::new(),
    })?;
    let mut read = |p: &Path| std::fs::read_to_string(p);
    bundle_from(path, entry_text, &mut read)
}

/// Like [`load_bundle`] with the entry text given and files read through `read`.
pub fn bundle_from(
    entry: &Path,
    entry_text: String,
    read: &mut dyn FnMut(&Path) -> std::io::Result<String>,
) -> Result<SourceBundle, ModuleError> {
    let canonical = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| lexical_normalize(p));
    let mut seen: HashSet<PathBuf> = HashSet::new();
    seen.insert(canonical(entry));
    // (display, path, text, blanked text, is_entry)
    let mut files: Vec<(String, PathBuf, String, String, bool)> = Vec::new();
    let mut queue: Vec<(String, PathBuf, String, bool)> = vec![(
        entry.display().to_string(),
        entry.to_path_buf(),
        entry_text,
        true,
    )];
    let mut next = 0;
    while next < queue.len() {
        let (display, path, text, is_entry) = queue[next].clone();
        next += 1;
        let (blanked, imports) = split_imports(&text);
        let dir = path.parent().map(Path::to_path_buf).unwrap_or_default();
        for (line, target) in imports {
            let target = target.map_err(|msg| ModuleError::import(&display, line, &text, msg))?;
            let mod_path = lexical_normalize(&dir.join(with_extension(&target)));
            let key = canonical(&mod_path);
            if !seen.insert(key) {
                continue;
            }
            if seen.len() > MAX_MODULES {
                return Err(ModuleError::import(
                    &display,
                    line,
                    &text,
                    format!("too many modules (limit is {MAX_MODULES})"),
                ));
            }
            let mod_text = read(&mod_path).map_err(|e| {
                ModuleError::import(
                    &display,
                    line,
                    &text,
                    format!("cannot import \"{target}\" ({}): {e}", mod_path.display()),
                )
            })?;
            queue.push((display_path(&mod_path), mod_path, mod_text, false));
        }
        files.push((display, path, text, blanked, is_entry));
    }

    // Parse every file on its own: errors keep their own file and line, a module may hold
    // only declarations, and a name declared twice is reported with both places.
    let mut declared: HashMap<String, (String, usize)> = HashMap::new();
    for (display, _, text, blanked, is_entry) in &files {
        let program = lexer::lex(blanked)
            .and_then(|t| parser::parse(&t))
            .map_err(|error| ModuleError {
                file: display.clone(),
                line: match &error {
                    LangError::LexError { line, .. } | LangError::ParseError { line, .. } => *line,
                    _ => 0,
                },
                is_import: false,
                error,
                text: text.clone(),
            })?;
        if !is_entry {
            let forbidden = if let Some(g) = program.globals.first() {
                Some((g.line, "a global variable"))
            } else if let Some(s) = program.top_stmts.first() {
                Some((s.line(), "a top-level statement"))
            } else if let Some(v) = program.views.first() {
                Some((v.line, "a view"))
            } else {
                program.routes.first().map(|r| (r.line, "a route"))
            };
            if let Some((line, what)) = forbidden {
                return Err(ModuleError::import(
                    display,
                    line,
                    text,
                    format!(
                        "an imported module may contain only `fn` and `model` declarations, found {what}"
                    ),
                ));
            }
        }
        let names = program
            .functions
            .iter()
            .map(|f| (&f.name, f.line, "function"))
            .chain(program.models.iter().map(|m| (&m.name, m.line, "model")));
        for (name, line, what) in names {
            if let Some((other_file, other_line)) = declared.get(name) {
                if other_file != display {
                    return Err(ModuleError::import(
                        display,
                        line,
                        text,
                        format!("{what} `{name}` is already declared in {other_file}:{other_line}"),
                    ));
                }
            } else {
                declared.insert(name.clone(), (display.clone(), line));
            }
        }
    }

    let mut source = String::new();
    let mut segments = Vec::with_capacity(files.len());
    let mut first_line = 1;
    for (display, _, text, blanked, _) in files {
        let lines = blanked.split('\n').count();
        source.push_str(&blanked);
        if !blanked.ends_with('\n') {
            source.push('\n');
        }
        let lines = if blanked.ends_with('\n') {
            lines - 1
        } else {
            lines
        };
        segments.push(Segment {
            display,
            text,
            first_line,
        });
        first_line += lines;
    }
    Ok(SourceBundle { source, segments })
}

impl SourceBundle {
    /// A bundle of one file without imports (used for sources that are not on disk).
    pub fn single(display: &str, text: &str) -> Self {
        SourceBundle {
            source: text.to_string(),
            segments: vec![Segment {
                display: display.to_string(),
                text: text.to_string(),
                first_line: 1,
            }],
        }
    }

    /// Entry file as displayed.
    pub fn entry(&self) -> &str {
        &self.segments[0].display
    }

    /// Every file of the program (entry first), as displayed.
    pub fn files(&self) -> Vec<&str> {
        self.segments.iter().map(|s| s.display.as_str()).collect()
    }

    fn segment(&self, line: usize) -> &Segment {
        self.segments
            .iter()
            .rev()
            .find(|s| line >= s.first_line)
            .unwrap_or(&self.segments[0])
    }

    /// File and 1-based line of bundle line `line` (0 stays 0, in the entry file).
    pub fn locate(&self, line: usize) -> (&str, usize) {
        if line == 0 {
            return (self.entry(), 0);
        }
        let s = self.segment(line);
        (&s.display, line - s.first_line + 1)
    }

    /// Source-mapped diagnostic for an error raised while running or checking the bundle.
    pub fn format_diagnostic(&self, err: &LangError) -> String {
        match err {
            LangError::LexError { line, msg } | LangError::ParseError { line, msg } => {
                let s = self.segment(*line);
                let local = (*line + 1).saturating_sub(s.first_line).max(1);
                let local_err = match err {
                    LangError::LexError { .. } => LangError::LexError {
                        line: local,
                        msg: msg.clone(),
                    },
                    _ => LangError::ParseError {
                        line: local,
                        msg: msg.clone(),
                    },
                };
                local_err.format_diagnostic(&s.display, &s.text)
            }
            other => {
                let msg = self.relocate_message(&other.to_string());
                match other {
                    LangError::RuntimeError(_) => format!(
                        "error: {}\n  --> {}",
                        msg.strip_prefix("Runtime error: ").unwrap_or(&msg),
                        self.entry()
                    ),
                    _ => other.format_diagnostic(self.entry(), &self.segments[0].text),
                }
            }
        }
    }

    /// Rewrites a leading `line N:` of a message to `file:line:` when `N` is in a module.
    pub fn relocate_message(&self, msg: &str) -> String {
        let Some(rest) = msg.strip_prefix("line ") else {
            return msg.to_string();
        };
        let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
        let Ok(n) = digits.parse::<usize>() else {
            return msg.to_string();
        };
        if self.segments.len() == 1 {
            return msg.to_string();
        }
        let (file, local) = self.locate(n);
        format!("{file}:{local}{}", &rest[digits.len()..])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::AhsareInterpreter;

    /// Bundles `files[0]` (the entry) reading the others from memory.
    fn bundle(files: &[(&str, &str)]) -> Result<SourceBundle, ModuleError> {
        let map: HashMap<PathBuf, String> = files
            .iter()
            .map(|(p, t)| (PathBuf::from(p), t.to_string()))
            .collect();
        let mut read = |p: &Path| {
            map.get(p)
                .cloned()
                .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "no such module"))
        };
        bundle_from(Path::new(files[0].0), files[0].1.to_string(), &mut read)
    }

    fn run(b: &SourceBundle) -> Vec<String> {
        AhsareInterpreter::from_source(&b.source)
            .unwrap_or_else(|e| panic!("{}", b.format_diagnostic(&e)))
            .logs()
            .to_vec()
    }

    #[test]
    fn imports_are_loaded_once_and_keep_entry_lines() {
        let b = bundle(&[
            (
                "app/main.ahs",
                "import \"lib/a\"\nal \"lib/b.ahs\"  # yorum\nprint(kare(3), topla(1, 2))\n",
            ),
            (
                "app/lib/a.ahs",
                "import \"b\"\nfn kare(x):\n    return x * x\n",
            ),
            (
                "app/lib/b.ahs",
                "import \"a.ahs\"\nimport \"../main\"\nfn topla(a, b):\n    return a + b\n",
            ),
        ])
        .unwrap();
        assert_eq!(run(&b), vec!["9 3"]);
        assert_eq!(
            b.files(),
            vec!["app/main.ahs", "app/lib/a.ahs", "app/lib/b.ahs"]
        );
        // The entry keeps its own numbering; module lines map back to their files.
        assert_eq!(b.locate(3), ("app/main.ahs", 3));
        assert_eq!(b.locate(5), ("app/lib/a.ahs", 2));
        assert_eq!(b.locate(9), ("app/lib/b.ahs", 3));
    }

    #[test]
    fn ordinary_statements_named_like_imports_are_not_imports() {
        let b = bundle(&[(
            "m.ahs",
            "let al = 2\nlet import = 3\nlet alan = al + import\nprint(alan)\n",
        )])
        .unwrap();
        assert_eq!(run(&b), vec!["5"]);
    }

    #[test]
    fn module_errors_name_their_file_and_line() {
        let missing = bundle(&[("m.ahs", "print(1)\nimport \"yok\"\n")]).unwrap_err();
        assert!(missing.is_import && missing.file == "m.ahs" && missing.line == 2);
        assert!(missing.to_string().contains("yok.ahs"), "{missing}");

        let syntax = bundle(&[
            ("m.ahs", "import \"lib\"\n"),
            ("lib.ahs", "fn f():\n    return 1 +\n"),
        ])
        .unwrap_err();
        assert!(!syntax.is_import && syntax.file == "lib.ahs" && syntax.line == 2);
        assert!(syntax.format_diagnostic().contains("lib.ahs:2"));

        for (body, what) in [
            ("let x = 1\n", "global variable"),
            ("print(1)\n", "top-level statement"),
        ] {
            let e = bundle(&[("m.ahs", "import \"lib\"\n"), ("lib.ahs", body)]).unwrap_err();
            assert!(e.is_import && e.to_string().contains(what), "{e}");
        }

        let dup = bundle(&[
            ("m.ahs", "import \"lib\"\nfn f():\n    return 1\n"),
            ("lib.ahs", "\n\nfn f():\n    return 2\n"),
        ])
        .unwrap_err();
        assert_eq!((dup.file.as_str(), dup.line), ("lib.ahs", 3));
        assert!(dup.to_string().contains("m.ahs:2"), "{dup}");

        let bad = bundle(&[("m.ahs", "import \"x\" + 1\n")]).unwrap_err();
        assert!(bad.to_string().contains("after the import path"), "{bad}");
    }

    #[test]
    fn runtime_and_parse_diagnostics_point_into_modules() {
        let b = bundle(&[
            ("m.ahs", "import \"lib\"\nprint(bol(1, 0))\n"),
            ("lib.ahs", "fn bol(a, b):\n    return a / b\n"),
        ])
        .unwrap();
        let err = AhsareInterpreter::from_source(&b.source).err().unwrap();
        assert!(b.format_diagnostic(&err).contains("zero"));
        let parse = LangError::ParseError {
            line: 4,
            msg: "x".into(),
        };
        assert!(b.format_diagnostic(&parse).contains("lib.ahs:2"));
        assert_eq!(b.relocate_message("line 4: no"), "lib.ahs:2: no");
        assert_eq!(b.relocate_message("line 2: no"), "m.ahs:2: no");
    }

    #[test]
    fn unresolved_import_in_plain_source_is_a_clear_error() {
        let err = AhsareInterpreter::from_source("import \"x\"\n")
            .err()
            .unwrap();
        assert!(
            err.to_string()
                .contains("resolved when a program is loaded"),
            "{err}"
        );
    }

    #[test]
    fn check_report_maps_lines_to_files() {
        let dir = std::env::temp_dir().join(format!("ahsare_mod_{}", std::process::id()));
        std::fs::create_dir_all(dir.join("lib")).unwrap();
        std::fs::write(dir.join("main.ahs"), "import \"lib/u\"\nprint(f(\"a\"))\n").unwrap();
        std::fs::write(
            dir.join("lib/u.ahs"),
            "fn f(x: Int) -> Int:\n    return x\nfn g():\n    return nope\n",
        )
        .unwrap();
        let r = crate::check_report_file(&dir.join("main.ahs"));
        assert_eq!(r["ok"], false);
        let d = &r["diagnostics"][0];
        assert!(d["file"].as_str().unwrap().ends_with("u.ahs"), "{r}");
        assert_eq!(r["files"].as_array().unwrap().len(), 2);
        assert_eq!(r["declarations"]["functions"][1]["line"], 3);

        std::fs::write(dir.join("main.ahs"), "import \"lib/missing\"\n").unwrap();
        let r = crate::check_report_file(&dir.join("main.ahs"));
        assert_eq!(r["diagnostics"][0]["kind"], "import");
        assert_eq!(r["diagnostics"][0]["line"], 1);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
