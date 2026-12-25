//! File modules: `import "path.ahs"` / `al "path.ahs"`.
//!
//! An import line must start at column 0 and name a file relative to the importing file
//! (`.ahs` is added when the name has no extension). An imported module may contain only `fn`
//! and `model` declarations (and its own imports); every module is loaded once, however many
//! files import it, so import cycles are harmless.
//!
//! Three forms:
//! - `import "lib/geo"`: the module's names join the program's one shared namespace; a name
//!   declared in two such files is an error that names both places.
//! - `import "lib/geo" as geo` / `al "lib/geo" olarak geo`: the names stay in the module's own
//!   namespace and are used as `geo.alan(...)` (models too: `geo.Nokta(...)`, `p: geo.Nokta`).
//! - `import "lib/geo" (alan, Nokta)`: only the listed names become usable, unqualified, in the
//!   importing file.
//!
//! A namespaced module's declarations get internal names no program can spell (`__ns<N>_name`)
//! wherever they are declared, called or used as a type; references in importing files are
//! rewritten to them. Line numbers do not change, and diagnostics show the names as written
//! (`geo.alan`). One module cannot be imported both plainly and namespaced.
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
    /// Internal names of namespaced declarations and how to show them (`geo.alan`).
    renamed: Vec<(String, String)>,
    /// Packages the program imports from (`@name`), each once.
    packages: Vec<crate::packages::UsedPackage>,
}

/// One `import` line: the path and how its names are brought in.
#[derive(Clone, Debug, PartialEq)]
struct ImportSpec {
    path: String,
    /// `as name` / `olarak name`.
    alias: Option<String>,
    /// `(a, b)`: only these names, unqualified.
    names: Option<Vec<String>>,
}

impl ImportSpec {
    fn namespaced(&self) -> bool {
        self.alias.is_some() || self.names.is_some()
    }
}

fn is_ident(word: &str) -> bool {
    let mut chars = word.chars();
    chars.next().is_some_and(|c| c.is_alphabetic() || c == '_')
        && chars.all(|c| c.is_alphanumeric() || c == '_')
        && crate::lexer::lex(word).is_ok_and(|t| {
            matches!(
                t.first().map(|t| &t.kind),
                Some(crate::lexer::TokenKind::Ident(_))
            )
        })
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

/// Parsed `import "x" [as n | (a, b)]` / `al "x" [olarak n | (a, b)]` line, if it is an import.
fn import_target(line: &str) -> Option<Result<ImportSpec, String>> {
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
    if path.is_empty() || path.contains(['{', '}', '\\']) {
        return Some(Err(format!(
            "invalid import path \"{path}\" (use a plain relative path with `/`)"
        )));
    }
    let mut tail = body[end + 1..].trim();
    if let Some(c) = tail.find('#') {
        tail = tail[..c].trim_end();
    }
    let mut spec = ImportSpec {
        path: path.to_string(),
        alias: None,
        names: None,
    };
    if tail.is_empty() {
        return Some(Ok(spec));
    }
    let alias = tail
        .strip_prefix("as")
        .or_else(|| tail.strip_prefix("olarak"))
        .filter(|r| r.starts_with([' ', '\t']))
        .map(str::trim);
    if let Some(alias) = alias {
        if !is_ident(alias) {
            return Some(Err(format!(
                "`{alias}` is not a valid module name after `as`"
            )));
        }
        spec.alias = Some(alias.to_string());
        return Some(Ok(spec));
    }
    if let Some(list) = tail.strip_prefix('(').and_then(|r| r.strip_suffix(')')) {
        let names: Vec<String> = list
            .split(',')
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .map(str::to_string)
            .collect();
        if names.is_empty() {
            return Some(Err("empty name list in import".into()));
        }
        if let Some(bad) = names.iter().find(|n| !is_ident(n)) {
            return Some(Err(format!("`{bad}` is not a valid name to import")));
        }
        spec.names = Some(names);
        return Some(Ok(spec));
    }
    Some(Err(format!(
        "unexpected `{tail}` after the import path (expected `as name` or `(name, ...)`)"
    )))
}

/// Text with import lines blanked, and the imports found (bundle-independent line numbers).
/// Import lines of a file: 1-based line and the path (or why the line is malformed).
type ImportLines = Vec<(usize, Result<ImportSpec, String>)>;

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
pub(crate) fn normalize(path: &Path) -> PathBuf {
    lexical_normalize(path)
}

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

/// Byte ranges of the identifiers in the code of `text`: outside comments and string
/// literals, but inside `{...}` string interpolations (which are code).
fn code_words(text: &str) -> Vec<(usize, usize)> {
    enum Ctx {
        Code { depth: usize },
        Str,
    }
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let at = |i: usize| chars.get(i).map_or(text.len(), |c| c.0);
    let mut stack = vec![Ctx::Code { depth: 0 }];
    let mut words = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i].1;
        let in_interp = stack.len() > 1;
        match stack.last_mut() {
            Some(Ctx::Str) => {
                match c {
                    '\\' => i += 1,
                    '"' => {
                        stack.pop();
                    }
                    '{' => stack.push(Ctx::Code { depth: 0 }),
                    _ => {}
                }
                i += 1;
            }
            Some(Ctx::Code { depth }) => {
                let next = chars.get(i + 1).map(|c| c.1);
                if c == '#' || (c == '/' && next == Some('/')) {
                    while i < chars.len() && chars[i].1 != '\n' {
                        i += 1;
                    }
                    continue;
                }
                match c {
                    '"' => stack.push(Ctx::Str),
                    '{' => *depth += 1,
                    '}' if *depth > 0 => *depth -= 1,
                    '}' if in_interp => {
                        stack.pop();
                    }
                    c if c.is_alphabetic() || c == '_' => {
                        let start = i;
                        while i < chars.len() && (chars[i].1.is_alphanumeric() || chars[i].1 == '_')
                        {
                            i += 1;
                        }
                        words.push((at(start), at(i)));
                        continue;
                    }
                    c if c.is_ascii_digit() => {
                        while i < chars.len()
                            && (chars[i].1.is_alphanumeric()
                                || chars[i].1 == '_'
                                || (chars[i].1 == '.'
                                    && chars.get(i + 1).is_some_and(|n| n.1.is_ascii_digit())))
                        {
                            i += 1;
                        }
                        continue;
                    }
                    _ => {}
                }
                i += 1;
            }
            None => break,
        }
    }
    words
}

/// Nearest character before `at` that is not a space or tab.
fn prev_sig(text: &str, at: usize) -> Option<char> {
    text[..at].chars().rev().find(|c| *c != ' ' && *c != '\t')
}

/// Nearest character from `at` on that is not a space or tab.
fn next_sig(text: &str, at: usize) -> Option<char> {
    text[at..].chars().find(|c| *c != ' ' && *c != '\t')
}

fn line_of(text: &str, at: usize) -> usize {
    text[..at].matches('\n').count() + 1
}

/// Internal name of `name` declared in namespaced module number `module`.
fn ns_name(module: usize, name: &str) -> String {
    format!("__ns{module}_{name}")
}

/// Functions and models one file declares.
#[derive(Default)]
struct Exports {
    functions: HashSet<String>,
    models: HashSet<String>,
}

impl Exports {
    fn has(&self, name: &str) -> bool {
        self.functions.contains(name) || self.models.contains(name)
    }
}

/// What one file's identifiers may refer to besides the shared namespace.
struct Scope<'a> {
    /// The file's own module number when it is namespaced.
    own: Option<usize>,
    /// `alias -> module` for `import ... as alias`.
    aliases: HashMap<String, usize>,
    /// `name -> module` for `import ... (name)`.
    selected: HashMap<String, usize>,
    exports: &'a [Exports],
    paths: &'a [String],
}

/// Rewrites a file's references to namespaced declarations into their internal names
/// (same length in lines). Errors carry the 1-based line in `text`.
fn rewrite_names(text: &str, scope: &Scope<'_>) -> Result<String, (usize, String)> {
    let words = code_words(text);
    let word = |k: usize| &text[words[k].0..words[k].1];
    let mut out = String::with_capacity(text.len() + 64);
    let mut copied = 0;
    let mut k = 0;
    while k < words.len() {
        let (start, end) = words[k];
        let w = word(k);
        let after_dot = prev_sig(text, start) == Some('.');
        if after_dot {
            k += 1;
            continue;
        }
        if let Some(&m) = scope.aliases.get(w) {
            let member = (next_sig(text, end) == Some('.'))
                .then(|| k + 1)
                .filter(|&n| n < words.len() && prev_sig(text, words[n].0) == Some('.'))
                .filter(|&n| {
                    text[end..words[n].0]
                        .chars()
                        .all(|c| matches!(c, ' ' | '\t' | '.'))
                });
            let Some(n) = member else {
                return Err((
                    line_of(text, start),
                    format!(
                        "`{w}` names the module imported from \"{}\"; use `{w}.name`",
                        scope.paths[m]
                    ),
                ));
            };
            let name = word(n);
            if !scope.exports[m].has(name) {
                return Err((
                    line_of(text, start),
                    format!(
                        "module `{w}` (\"{}\") has no function or model `{name}`",
                        scope.paths[m]
                    ),
                ));
            }
            out.push_str(&text[copied..start]);
            out.push_str(&ns_name(m, name));
            copied = words[n].1;
            k = n + 1;
            continue;
        }
        let module = match scope.own {
            Some(own) if scope.exports[own].has(w) => Some(own),
            _ => scope.selected.get(w).copied(),
        };
        if let Some(m) = module {
            let is_model = scope.exports[m].models.contains(w);
            let declared_here = k > 0
                && matches!(word(k - 1), "fn" | "işlev")
                && text[words[k - 1].1..start]
                    .chars()
                    .all(|c| c == ' ' || c == '\t');
            // Functions are not values: a function name is used only when called or declared.
            // A model name is renamed in every position (constructor, declaration, type).
            if is_model || declared_here || next_sig(text, end) == Some('(') {
                out.push_str(&text[copied..start]);
                out.push_str(&ns_name(m, w));
                copied = end;
            }
        }
        k += 1;
    }
    out.push_str(&text[copied..]);
    Ok(out)
}

/// `msg` with `__ns<N>_name` shown as `alias.name` (or `name`), for errors found while loading.
fn demangle_with(msg: &str, exports: &[Exports], alias_of: &HashMap<usize, String>) -> String {
    let mut out = msg.to_string();
    for (m, ex) in exports.iter().enumerate() {
        for name in ex.functions.iter().chain(&ex.models) {
            let internal = ns_name(m, name);
            if out.contains(&internal) {
                let shown = alias_of
                    .get(&m)
                    .map_or_else(|| name.clone(), |a| format!("{a}.{name}"));
                out = out.replace(&internal, &shown);
            }
        }
    }
    out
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
    // A file whose name ends in `.py` is read by Python's rules (docs/DESIGN_V25.md).
    let entry_text = crate::lexer::source_for_path(path, entry_text);
    let mut read = |p: &Path| std::fs::read_to_string(p);
    let bundle = bundle_from(path, entry_text, &mut read)?;
    // With an `ahsare.lock` next to the program's manifest, packages must match it.
    let dir = path.parent().map(Path::to_path_buf).unwrap_or_default();
    let lock_error = |msg: String| ModuleError {
        file: entry_display.clone(),
        line: 0,
        is_import: true,
        error: LangError::RuntimeError(msg),
        text: String::new(),
    };
    if let Some(root) = crate::packages::find_manifest(&dir, &mut read).map_err(lock_error)? {
        crate::packages::verify_lock(&root, &bundle.packages).map_err(lock_error)?;
    }
    Ok(bundle)
}

/// The bundle of a program that is no file (`ahsare -c "..."`, standard input): `name` is
/// what error reports call it. Its imports are looked up from the current folder.
pub fn load_bundle_text(name: &str, text: String) -> Result<SourceBundle, ModuleError> {
    let mut read = |p: &Path| std::fs::read_to_string(p);
    bundle_from(Path::new(name), text, &mut read)
}

/// One loaded file of a bundle under construction.
struct Loaded {
    display: String,
    text: String,
    blanked: String,
    is_entry: bool,
    /// `(line, spec, module number)` of each import line.
    imports: Vec<(usize, ImportSpec, usize)>,
}

/// Like [`load_bundle`] with the entry text given and files read through `read`.
pub fn bundle_from(
    entry: &Path,
    entry_text: String,
    read: &mut dyn FnMut(&Path) -> std::io::Result<String>,
) -> Result<SourceBundle, ModuleError> {
    assemble(entry, entry_text, read, |p| {
        std::fs::canonicalize(p).unwrap_or_else(|_| lexical_normalize(p))
    })
}

/// Indexing uses only relative names in the supplied source set. Even finding
/// whether an imported path was visited must not touch the live filesystem.
pub(crate) fn indexed_bundle(
    entry: &Path,
    text: String,
    read: &mut dyn FnMut(&Path) -> std::io::Result<String>,
) -> Result<SourceBundle, ModuleError> {
    assemble(entry, text, read, lexical_normalize)
}

pub(crate) fn has_import(text: &str) -> bool {
    text.lines().any(|line| import_target(line).is_some())
}

fn assemble(
    entry: &Path,
    entry_text: String,
    read: &mut dyn FnMut(&Path) -> std::io::Result<String>,
    canonical: fn(&Path) -> PathBuf,
) -> Result<SourceBundle, ModuleError> {
    let mut index: HashMap<PathBuf, usize> = HashMap::new();
    index.insert(canonical(entry), 0);
    let mut files: Vec<Loaded> = Vec::new();
    let mut queue: Vec<(String, PathBuf, String, bool)> = vec![(
        entry.display().to_string(),
        entry.to_path_buf(),
        entry_text,
        true,
    )];
    let mut packages: Vec<crate::packages::UsedPackage> = Vec::new();
    let mut next = 0;
    while next < queue.len() {
        let (display, path, text, is_entry) = queue[next].clone();
        next += 1;
        let (blanked, import_lines) = split_imports(&text);
        let dir = path.parent().map(Path::to_path_buf).unwrap_or_default();
        let mut imports = Vec::new();
        for (line, target) in import_lines {
            let spec = target.map_err(|msg| ModuleError::import(&display, line, &text, msg))?;
            let (mod_path, shown) = if spec.path.starts_with('@') {
                let (file, used) = crate::packages::resolve_import(&spec.path, &dir, &mut *read)
                    .map_err(|msg| ModuleError::import(&display, line, &text, msg))?;
                let file = lexical_normalize(&file);
                let rel = file.strip_prefix(&used.dir).unwrap_or(&file);
                let shown = format!("@{}/{}", used.name, display_path(rel));
                match packages.iter().find(|p| p.name == used.name) {
                    Some(p) if p.dir != used.dir => {
                        return Err(ModuleError::import(
                            &display,
                            line,
                            &text,
                            format!(
                                "two different packages named `{}` are imported: {} and {}",
                                used.name,
                                p.dir.display(),
                                used.dir.display()
                            ),
                        ));
                    }
                    Some(_) => {}
                    None => packages.push(used),
                }
                (file, Some(shown))
            } else {
                (
                    lexical_normalize(&dir.join(with_extension(&spec.path))),
                    None,
                )
            };
            let key = canonical(&mod_path);
            if let Some(&m) = index.get(&key) {
                imports.push((line, spec, m));
                continue;
            }
            if index.len() >= MAX_MODULES {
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
                    format!(
                        "cannot import \"{}\" ({}): {e}",
                        spec.path,
                        mod_path.display()
                    ),
                )
            })?;
            let m = queue.len();
            index.insert(key, m);
            imports.push((line, spec, m));
            queue.push((
                shown.unwrap_or_else(|| display_path(&mod_path)),
                mod_path,
                mod_text,
                false,
            ));
        }
        files.push(Loaded {
            display,
            text,
            blanked,
            is_entry,
            imports,
        });
    }

    // Top-level `fn` / `model` declarations start at column 0; collect them before rewriting
    // (each file is parsed after its references are rewritten, below).
    let mut exports: Vec<Exports> = Vec::with_capacity(files.len());
    let mut decl_lines: Vec<HashMap<String, usize>> = Vec::with_capacity(files.len());
    for f in &files {
        let mut ex = Exports::default();
        let mut lines = HashMap::new();
        let words = code_words(&f.blanked);
        for pair in words.windows(2) {
            let ((ks, ke), (ns, ne)) = (pair[0], pair[1]);
            let at_column_0 = ks == 0 || f.blanked.as_bytes()[ks - 1] == b'\n';
            if !at_column_0 || !f.blanked[ke..ns].chars().all(|c| c == ' ' || c == '\t') {
                continue;
            }
            let name = f.blanked[ns..ne].to_string();
            match &f.blanked[ks..ke] {
                "fn" | "işlev" => {
                    ex.functions.insert(name.clone());
                }
                "model" | "yapı" => {
                    ex.models.insert(name.clone());
                }
                _ => continue,
            }
            lines.entry(name).or_insert_with(|| line_of(&f.blanked, ks));
        }
        exports.push(ex);
        decl_lines.push(lines);
    }

    // Each module is imported either plainly (shared namespace) or namespaced, never both.
    let mut form: HashMap<usize, (bool, usize, usize)> = HashMap::new();
    let mut alias_of: HashMap<usize, String> = HashMap::new();
    for (fi, f) in files.iter().enumerate() {
        for (line, spec, m) in &f.imports {
            if *m == 0 && spec.namespaced() {
                return Err(ModuleError::import(
                    &f.display,
                    *line,
                    &f.text,
                    "the program's entry file cannot be imported with `as` or a name list".into(),
                ));
            }
            if let Some(a) = &spec.alias {
                alias_of.entry(*m).or_insert_with(|| a.clone());
            }
            match form.get(m) {
                Some(&(ns, of, ol)) if ns != spec.namespaced() => {
                    return Err(ModuleError::import(
                        &f.display,
                        *line,
                        &f.text,
                        format!(
                            "\"{}\" is imported {} in {}:{ol}; one module must be imported the same way everywhere",
                            spec.path,
                            if ns { "with `as` or a name list" } else { "plainly" },
                            files[of].display
                        ),
                    ));
                }
                Some(_) => {}
                None => {
                    form.insert(*m, (spec.namespaced(), fi, *line));
                }
            }
        }
    }
    let namespaced = |m: usize| form.get(&m).is_some_and(|f| f.0);

    // Names in the shared namespace (entry and plainly imported modules) must be unique.
    let mut declared: HashMap<String, (usize, usize)> = HashMap::new();
    for (fi, f) in files.iter().enumerate() {
        if namespaced(fi) {
            continue;
        }
        let mut names: Vec<(&String, &usize)> = decl_lines[fi].iter().collect();
        names.sort_by_key(|(_, l)| **l);
        for (name, &line) in names {
            let what = if exports[fi].models.contains(name) {
                "model"
            } else {
                "function"
            };
            if let Some(&(of, ol)) = declared.get(name) {
                return Err(ModuleError::import(
                    &f.display,
                    line,
                    &f.text,
                    format!(
                        "{what} `{name}` is already declared in {}:{ol}",
                        files[of].display
                    ),
                ));
            }
            declared.insert(name.clone(), (fi, line));
        }
    }
    let paths: Vec<String> = files.iter().map(|f| f.display.clone()).collect();
    for (fi, f) in files.iter().enumerate() {
        if let Some((name, &line)) = decl_lines[fi].iter().find(|(n, _)| n.starts_with("__ns")) {
            return Err(ModuleError::import(
                &f.display,
                line,
                &f.text,
                format!("names starting with `__ns` are reserved for modules (`{name}`)"),
            ));
        }
    }

    let mut rewritten: Vec<String> = Vec::with_capacity(files.len());
    for (fi, f) in files.iter().enumerate() {
        let mut scope = Scope {
            own: namespaced(fi).then_some(fi),
            aliases: HashMap::new(),
            selected: HashMap::new(),
            exports: &exports,
            paths: &paths,
        };
        for (line, spec, m) in &f.imports {
            let err = |msg: String| ModuleError::import(&f.display, *line, &f.text, msg);
            let clash = |name: &str| -> Option<String> {
                if exports[fi].has(name) {
                    Some(format!("this file declares `{name}`"))
                } else if declared.contains_key(name) && !namespaced(fi) {
                    let (of, ol) = declared[name];
                    Some(format!(
                        "`{name}` is declared in {}:{ol}",
                        files[of].display
                    ))
                } else {
                    None
                }
            };
            if let Some(alias) = &spec.alias {
                if let Some(why) = clash(alias) {
                    return Err(err(format!("cannot use `{alias}` as a module name: {why}")));
                }
                if scope
                    .aliases
                    .insert(alias.clone(), *m)
                    .is_some_and(|prev| prev != *m)
                    || scope.selected.contains_key(alias)
                {
                    return Err(err(format!("`{alias}` is already used by another import")));
                }
            }
            for name in spec.names.iter().flatten() {
                if !exports[*m].has(name) {
                    return Err(err(format!(
                        "\"{}\" has no function or model `{name}`",
                        spec.path
                    )));
                }
                if let Some(why) = clash(name) {
                    return Err(err(format!("cannot import `{name}`: {why}")));
                }
                if scope
                    .selected
                    .insert(name.clone(), *m)
                    .is_some_and(|prev| prev != *m)
                    || scope.aliases.contains_key(name)
                {
                    return Err(err(format!(
                        "`{name}` is already imported from another module"
                    )));
                }
            }
        }
        let text = rewrite_names(&f.blanked, &scope)
            .map_err(|(line, msg)| ModuleError::import(&f.display, line, &f.text, msg))?;
        // Parse every file on its own: errors keep their own file and line, and a module may
        // hold only declarations.
        let shown = |msg: String| demangle_with(&msg, &exports, &alias_of);
        let program = lexer::lex(&text)
            .and_then(|t| parser::parse(&t))
            .map_err(|error| ModuleError {
                file: f.display.clone(),
                line: match &error {
                    LangError::LexError { line, .. } | LangError::ParseError { line, .. } => *line,
                    _ => 0,
                },
                is_import: false,
                error: match error {
                    LangError::LexError { line, msg } => LangError::LexError {
                        line,
                        msg: shown(msg),
                    },
                    LangError::ParseError { line, msg } => LangError::ParseError {
                        line,
                        msg: shown(msg),
                    },
                    other => other,
                },
                text: f.text.clone(),
            })?;
        if !f.is_entry {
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
                    &f.display,
                    line,
                    &f.text,
                    format!(
                        "an imported module may contain only `fn` and `model` declarations, found {what}"
                    ),
                ));
            }
        }
        // A program of one file is read again, as it is, by the run that follows: it takes
        // this reading instead.
        if f.is_entry && files.len() == 1 && text.ends_with('\n') {
            crate::parser::keep_read(&text, program);
        }
        rewritten.push(text);
    }

    let mut renamed = Vec::new();
    for (m, ex) in exports.iter().enumerate() {
        if !namespaced(m) {
            continue;
        }
        let mut names: Vec<&String> = ex.functions.iter().chain(&ex.models).collect();
        names.sort();
        for name in names {
            let shown = match alias_of.get(&m) {
                Some(a) => format!("{a}.{name}"),
                None => name.clone(),
            };
            renamed.push((ns_name(m, name), shown));
        }
    }
    // Longest first, so no internal name is replaced inside a longer one.
    renamed.sort_by(|a, b| b.0.len().cmp(&a.0.len()).then_with(|| a.0.cmp(&b.0)));

    let mut source = String::new();
    let mut segments = Vec::with_capacity(files.len());
    let mut first_line = 1;
    for (f, text) in files.into_iter().zip(rewritten) {
        let lines = text.split('\n').count();
        source.push_str(&text);
        if !text.ends_with('\n') {
            source.push('\n');
        }
        let lines = if text.ends_with('\n') {
            lines - 1
        } else {
            lines
        };
        segments.push(Segment {
            display: f.display,
            text: f.text,
            first_line,
        });
        first_line += lines;
    }
    Ok(SourceBundle {
        source,
        segments,
        renamed,
        packages,
    })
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
            renamed: Vec::new(),
            packages: Vec::new(),
        }
    }

    /// Packages the program imports from, each once.
    pub fn packages(&self) -> &[crate::packages::UsedPackage] {
        &self.packages
    }

    /// `msg` with internal names of namespaced declarations shown as written (`geo.alan`).
    pub fn demangle(&self, msg: &str) -> String {
        if self.renamed.is_empty() || !msg.contains("__ns") {
            return msg.to_string();
        }
        let mut out = msg.to_string();
        for (internal, shown) in &self.renamed {
            let mut result = String::with_capacity(out.len());
            let mut rest = out.as_str();
            while let Some(p) = rest.find(internal.as_str()) {
                let after = &rest[p + internal.len()..];
                let boundary = !after
                    .chars()
                    .next()
                    .is_some_and(|c| c.is_alphanumeric() || c == '_');
                result.push_str(&rest[..p]);
                result.push_str(if boundary { shown } else { internal });
                rest = after;
            }
            result.push_str(rest);
            out = result;
        }
        out
    }

    /// Entry file as displayed.
    pub fn entry(&self) -> &str {
        &self.segments[0].display
    }

    /// Every file of the program (entry first) with its text, as read.
    pub(crate) fn file_texts(&self) -> impl Iterator<Item = (&str, &str)> {
        self.segments
            .iter()
            .map(|s| (s.display.as_str(), s.text.as_str()))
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
                self.demangle(&local_err.format_diagnostic(&s.display, &s.text))
            }
            other => {
                let msg = self.relocate_message(&other.to_string());
                match other {
                    LangError::RuntimeError(_) => {
                        let help = crate::hints::hint(other)
                            .map_or_else(String::new, |h| format!("\n   = help: {h}"));
                        format!(
                            "error: {}\n  --> {}{help}",
                            msg.strip_prefix("Runtime error: ").unwrap_or(&msg),
                            self.entry()
                        )
                    }
                    _ => self
                        .demangle(&other.format_diagnostic(self.entry(), &self.segments[0].text)),
                }
            }
        }
    }

    /// Like [`Self::format_diagnostic`], with the source line the error came from when the
    /// error does not carry one itself (see [`crate::ProgramRun::error_line`]). The first
    /// line of the diagnostic is unchanged; the location gains the line and its source text.
    pub fn format_diagnostic_at(&self, err: &LangError, line: Option<usize>) -> String {
        let plain = self.format_diagnostic(err);
        let line = match (err, line) {
            (LangError::LexError { .. } | LangError::ParseError { .. }, _) | (_, None) => {
                return plain
            }
            (_, Some(line)) => line,
        };
        let bare = format!("\n  --> {}", self.entry());
        let Some((head, tail)) = plain.split_once(bare.as_str()) else {
            return plain;
        };
        if !(tail.is_empty() || tail.starts_with('\n')) {
            return plain;
        }
        let s = self.segment(line);
        let local = (line + 1).saturating_sub(s.first_line).max(1);
        let location = crate::error::format_location(&s.display, local, &s.text);
        format!("{head}\n{location}{tail}")
    }

    /// [`Self::format_diagnostic_at`], then what the interpreter recorded on the error's way out
    /// (see [`crate::ProgramRun::fault`]) and a repair line (docs/DESIGN_V11.md):
    ///
    /// ```text
    ///    = here, in `pick`: xs = [1, 2, 3], i = 3
    ///    = called from line 6: `total += pick(k)`, where total = 6, k = 3
    ///    = fix: `xs` has 3 items, so its indexes are 0 to 2 ...
    /// ```
    ///
    /// The lines of the plain diagnostic stay as they are, except that a generic `help` line
    /// is left out when the values show it would mislead.
    pub fn format_repair(
        &self,
        err: &LangError,
        line: Option<usize>,
        fault: Option<&crate::Fault>,
    ) -> String {
        let plain = self.format_diagnostic_at(err, line);
        if matches!(
            err,
            LangError::LexError { .. } | LangError::ParseError { .. }
        ) {
            return plain;
        }
        let place = |l: usize| {
            let (file, local) = self.locate(l);
            if file == self.entry() {
                format!("line {local}")
            } else {
                format!("{file}:{local}")
            }
        };
        let text = |l: usize| {
            self.source
                .split('\n')
                .nth(l.saturating_sub(1))
                .map(|t| t.strip_suffix('\r').unwrap_or(t))
                .unwrap_or("")
                .to_string()
        };
        let rep = crate::repair::repair(err, &self.source, line, fault, &place, &text);
        if rep.lines.is_empty() {
            return plain;
        }
        let mut out: Vec<String> = plain
            .lines()
            .filter(|l| !(rep.drop_help && l.starts_with("   = help: ")))
            .map(str::to_string)
            .collect();
        for l in &rep.lines {
            let l = self.demangle(l);
            out.push(if l.starts_with(' ') {
                format!("     {l}")
            } else {
                format!("   = {l}")
            });
        }
        out.join("\n")
    }

    /// The message of a broken contract line names that line (`... (line N); here ...`):
    /// in a program with imports `N` becomes the line in its own file.
    fn contract_line(&self, msg: &str) -> String {
        let bare = msg.strip_prefix("Runtime error: ").unwrap_or(msg);
        if self.segments.len() == 1 || !crate::error::contract_message(bare) {
            return msg.to_string();
        }
        let head_len = msg.find("; here").unwrap_or(msg.len());
        let Some(at) = msg[..head_len].rfind(" (line ") else {
            return msg.to_string();
        };
        let digits = &msg[at + 7..head_len];
        let Some(n) = digits
            .strip_suffix(')')
            .and_then(|d| d.parse::<usize>().ok())
        else {
            return msg.to_string();
        };
        let (file, local) = self.locate(n);
        let place = if file == self.entry() {
            format!("line {local}")
        } else {
            format!("{file}:{local}")
        };
        format!("{} ({place}){}", &msg[..at], &msg[head_len..])
    }

    /// Rewrites a leading `line N:` of a message to `file:line:` when `N` is in a module.
    pub fn relocate_message(&self, msg: &str) -> String {
        let msg = self.contract_line(&self.demangle(msg));
        let msg = msg.as_str();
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

    const GEO: &str = "# geometri\nmodel Nokta:\n    x: Int\n    alan: Int\nfn alan(w, h):\n    return w * h\nfn kare(x):\n    return alan(x, x)\nfn etiket(p: Nokta) -> Str:\n    return \"alan={alan(p.x, 2)} alan(yazi) {p.alan}\"\nfn yeni(x) -> Nokta:\n    return Nokta(x, x)  # alan(...)\n";

    #[test]
    fn namespaced_imports_keep_module_names_apart() {
        let b = bundle(&[
            (
                "m.ahs",
                "import \"lib/geo\" as geo\nal \"lib/sayi\" olarak s\nfn alan():\n    return 100\nfn goster(p: geo.Nokta) -> Str:\n    return geo.etiket(p)\nprint(geo.alan(3, 4), geo.kare(5), alan(), s.alan(2))\nprint(goster(geo.yeni(7)), \"{geo.kare(2)}\")\nlet n = geo.Nokta(1, 9)\nprint(n.alan)\n",
            ),
            ("lib/geo.ahs", GEO),
            ("lib/sayi.ahs", "fn alan(x):\n    return x + 1000\n"),
        ])
        .unwrap();
        assert_eq!(
            run(&b),
            vec!["12 25 100 1002", "alan=14 alan(yazi) 7 4", "9"]
        );
        // Lines are unchanged, so diagnostics still point at the right places.
        assert_eq!(b.locate(7), ("m.ahs", 7));
        assert_eq!(b.locate(10 + 6), ("lib/geo.ahs", 6));
        // The native C backend accepts the rewritten program too.
        assert!(crate::emit_general_c99(&b.source, "m.ahs").is_ok());
    }

    #[test]
    fn selected_names_are_the_only_ones_brought_in() {
        let b = bundle(&[
            (
                "m.ahs",
                "import \"geo\" (alan, Nokta)\nprint(alan(2, 3), Nokta(1, 2).x)\n",
            ),
            ("geo.ahs", GEO),
        ])
        .unwrap();
        assert_eq!(run(&b), vec!["6 1"]);
        let hidden = bundle(&[
            ("m.ahs", "import \"geo\" (alan)\nprint(kare(2))\n"),
            ("geo.ahs", GEO),
        ])
        .unwrap();
        let err = AhsareInterpreter::from_source(&hidden.source)
            .err()
            .unwrap();
        let shown = hidden.format_diagnostic(&err);
        assert!(shown.contains("kare"), "{shown}");
        assert!(!shown.contains("__ns"), "{shown}");
    }

    #[test]
    fn namespaced_import_mistakes_are_clear_errors() {
        let geo = ("geo.ahs", GEO);
        let cases: &[(&str, &str, usize)] = &[
            ("import \"geo\" as g\nprint(g)\n", "use `g.name`", 2),
            (
                "import \"geo\" as g\nprint(g.yok(1))\n",
                "has no function or model `yok`",
                2,
            ),
            (
                "import \"geo\" (yok)\n",
                "has no function or model `yok`",
                1,
            ),
            (
                "import \"geo\" as g\nimport \"geo\"\n",
                "imported the same way everywhere",
                2,
            ),
            (
                "fn g():\n    return 1\nimport \"geo\" as g\n",
                "cannot use `g` as a module name",
                3,
            ),
            (
                "fn alan():\n    return 1\nimport \"geo\" (alan)\n",
                "cannot import `alan`",
                3,
            ),
            ("import \"geo\" as 1x\n", "not a valid module name", 1),
            ("import \"geo\" ()\n", "empty name list", 1),
            ("import \"geo\" as g extra\n", "not a valid module name", 1),
            ("import \"geo\" for\n", "expected `as name`", 1),
        ];
        for (main, want, line) in cases {
            let e = bundle(&[("m.ahs", main), geo]).unwrap_err();
            assert!(e.to_string().contains(want), "{main:?}: {e}");
            assert_eq!((e.file.as_str(), e.line), ("m.ahs", *line), "{main:?}");
        }
        let entry = bundle(&[
            ("m.ahs", "import \"lib\"\n"),
            ("lib.ahs", "import \"m\" as m\n"),
        ])
        .unwrap_err();
        assert!(entry.to_string().contains("entry file"), "{entry}");
        let reserved = bundle(&[("m.ahs", "fn __ns0_x():\n    return 1\n")]).unwrap_err();
        assert!(reserved.to_string().contains("reserved"), "{reserved}");
        // Two namespaced modules may declare the same names.
        let b = bundle(&[
            (
                "m.ahs",
                "import \"a\" as a\nimport \"b\" as b\nprint(a.f(), b.f())\n",
            ),
            ("a.ahs", "fn f():\n    return 1\n"),
            ("b.ahs", "fn f():\n    return 2\n"),
        ])
        .unwrap();
        assert_eq!(run(&b), vec!["1 2"]);
    }

    #[test]
    fn errors_inside_namespaced_modules_show_names_as_written() {
        let b = bundle(&[
            ("m.ahs", "import \"lib\" as lib\nprint(lib.bol(1, 0))\n"),
            ("lib.ahs", "fn bol(a, b):\n    return a / b\n"),
        ])
        .unwrap();
        let err = AhsareInterpreter::from_source(&b.source).err().unwrap();
        let shown = b.format_diagnostic(&err);
        assert!(shown.contains("zero") && !shown.contains("__ns"), "{shown}");
        let arity = bundle(&[
            ("m.ahs", "import \"lib\" as lib\nprint(lib.bol(1))\n"),
            ("lib.ahs", "fn bol(a, b):\n    return a / b\n"),
        ])
        .unwrap();
        let err = AhsareInterpreter::from_source(&arity.source).err().unwrap();
        let shown = arity.format_diagnostic(&err);
        assert!(
            shown.contains("lib.bol") && !shown.contains("__ns"),
            "{shown}"
        );
        assert_eq!(arity.demangle("__ns1_bolx __ns1_bol"), "__ns1_bolx lib.bol");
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
