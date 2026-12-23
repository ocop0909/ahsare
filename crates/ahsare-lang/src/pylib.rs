//! Python's everyday modules (docs/DESIGN_V64.md): `os`, `pathlib`, `glob`, `subprocess`,
//! `csv`, `argparse`, `datetime`, `itertools`, `random` and the others of [`MODULES`].
//!
//! The library is a text of the language itself (`pylib.py`) over the two functions of
//! `pysys.rs`. A program that imports one of its modules has its tokens read here first:
//! `os.path.join` becomes the name of the library's function, and the functions the program
//! reaches are added behind it. Nothing of this runs for a program without such an import.
//!
//! This file also reads two forms that need the lines around them: `yield` (the function
//! gives the list of what it yields) and `with` over a class that has `__enter__`.

use crate::lexer::{Keyword, StrPart, Token, TokenKind};
use crate::LangError;
use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::OnceLock;

const SOURCE: &str = include_str!("pylib.py");

/// The modules that are this file's alone: a name one of them lacks is an error here.
const MODULES: [&str; 26] = [
    "logging",
    "ahsare",
    "operator",
    "copy",
    "io",
    "glob",
    "fnmatch",
    "pathlib",
    "shutil",
    "tempfile",
    "subprocess",
    "shlex",
    "csv",
    "itertools",
    "string",
    "textwrap",
    "random",
    "hashlib",
    "base64",
    "urllib",
    "urllib.parse",
    "datetime",
    "argparse",
    "platform",
    "statistics",
    "os.path",
];

/// Modules `habits.rs` reads, some of whose names are here.
const SHARED: [&str; 11] = [
    "os",
    "sys",
    "time",
    "functools",
    "math",
    "json",
    "re",
    "heapq",
    "collections",
    "bisect",
    "threading",
];

/// Modules whose names mean nothing when a program runs.
const SILENT: [&str; 6] = [
    "enum",
    "typing",
    "__future__",
    "dataclasses",
    "abc",
    "warnings",
];

/// Names of the library that stand for a text: as a type they are `str`.
const TEXT_TYPES: [&str; 6] = [
    "pathlib_Path",
    "pathlib_PurePath",
    "pathlib_PosixPath",
    "pathlib_PurePosixPath",
    "datetime_datetime",
    "datetime_date",
];

/// The methods of a path and of a date, each `__pl_path_<name>` / `__pl_dt_<name>`.
fn is_member(prefix: &str, name: &str) -> bool {
    pieces().contains_key(format!("{prefix}{name}").as_str())
}

/// The functions and classes of the library by name, each with its text.
fn pieces() -> &'static HashMap<&'static str, &'static str> {
    static PIECES: OnceLock<HashMap<&'static str, &'static str>> = OnceLock::new();
    PIECES.get_or_init(|| {
        let mut starts: Vec<usize> = Vec::new();
        let mut at = 0;
        for line in SOURCE.split_inclusive('\n') {
            if line.starts_with("def ") || line.starts_with("class ") || line.starts_with("#:") {
                starts.push(at);
            }
            at += line.len();
        }
        starts.push(SOURCE.len());
        let mut out = HashMap::new();
        for w in starts.windows(2) {
            let piece = &SOURCE[w[0]..w[1]];
            let Some(head) = piece
                .strip_prefix("def ")
                .or_else(|| piece.strip_prefix("class "))
            else {
                continue;
            };
            let end = head.find(['(', ':']).unwrap_or(head.len());
            out.insert(&head[..end], piece);
        }
        out
    })
}

/// What one import line gives a name.
#[derive(Clone, Debug)]
enum Bound {
    Module(String),
    /// A name of a module: `Path`, `join`.
    Member(String, String),
}

#[derive(Clone, Default)]
struct Imports {
    names: HashMap<String, Bound>,
}

/// What the passes over the syntax tree need to know about the program's imports.
#[derive(Clone, Copy, Default)]
pub(crate) struct Uses {
    pub paths: bool,
    pub dates: bool,
}

thread_local! {
    static CURRENT: RefCell<(Imports, Uses)> = RefCell::new(Default::default());
}

pub(crate) fn uses() -> Uses {
    CURRENT.with(|c| c.borrow().1)
}

/// Ends what [`splice`] set for the program that was read.
pub(crate) struct Reading((Imports, Uses));

impl Drop for Reading {
    fn drop(&mut self) {
        CURRENT.with(|c| *c.borrow_mut() = std::mem::take(&mut self.0));
    }
}

pub(crate) fn begin() -> Reading {
    Reading(CURRENT.with(|c| std::mem::take(&mut *c.borrow_mut())))
}

fn ident(t: Option<&Token>) -> Option<&str> {
    match t.map(|t| &t.kind) {
        Some(TokenKind::Ident(s)) => Some(s.as_str()),
        _ => None,
    }
}

fn is(t: Option<&Token>, kind: &TokenKind) -> bool {
    t.is_some_and(|t| &t.kind == kind)
}

fn tok(kind: TokenKind, line: usize) -> Token {
    Token { kind, line }
}

fn name(s: &str, line: usize) -> Token {
    tok(TokenKind::Ident(s.to_string()), line)
}

fn starts_line(tokens: &[Token], at: usize) -> bool {
    at == 0
        || matches!(
            tokens[at - 1].kind,
            TokenKind::Newline | TokenKind::Indent | TokenKind::Dedent | TokenKind::Semicolon
        )
}

fn line_end(tokens: &[Token], from: usize) -> usize {
    let mut depth = 0usize;
    for (i, t) in tokens.iter().enumerate().skip(from) {
        match t.kind {
            TokenKind::LParen | TokenKind::LBracket | TokenKind::LBrace => depth += 1,
            TokenKind::RParen | TokenKind::RBracket | TokenKind::RBrace => {
                depth = depth.saturating_sub(1)
            }
            TokenKind::Newline | TokenKind::Eof if depth == 0 => return i,
            _ => {}
        }
    }
    tokens.len()
}

/// `a.b.c` from `at`: the name and how many tokens it takes.
fn dotted(tokens: &[Token], at: usize) -> Option<(String, usize)> {
    let mut out = ident(tokens.get(at))?.to_string();
    let mut k = at + 1;
    while is(tokens.get(k), &TokenKind::Dot) {
        out.push('.');
        out.push_str(ident(tokens.get(k + 1))?);
        k += 2;
    }
    Some((out, k - at))
}

fn is_ours(module: &str) -> bool {
    MODULES.contains(&module)
}

fn is_known(module: &str) -> bool {
    is_ours(module) || SHARED.contains(&module) || SILENT.contains(&module)
}

/// Where the import at `from` ends: the line goes on after a `;`.
fn import_end(tokens: &[Token], from: usize) -> usize {
    let end = line_end(tokens, from);
    (from..end)
        .find(|k| is(tokens.get(*k), &TokenKind::Semicolon))
        .unwrap_or(end)
}

/// The import line at `at`: the names it binds, or `None` when it names a module this
/// language does not know (the parser then says so).
fn import_line(tokens: &[Token], at: usize) -> Option<Vec<(String, Bound)>> {
    let end = import_end(tokens, at);
    let mut out = Vec::new();
    if ident(tokens.get(at)) == Some("import") {
        let mut k = at + 1;
        while k < end {
            let (module, taken) = dotted(tokens, k)?;
            k += taken;
            if !is_known(&module) {
                return None;
            }
            if ident(tokens.get(k)) == Some("as") {
                out.push((ident(tokens.get(k + 1))?.to_string(), Bound::Module(module)));
                k += 2;
            } else {
                // `import os.path` binds `os`.
                let top = module.split('.').next().unwrap_or(&module).to_string();
                out.push((top.clone(), Bound::Module(top)));
            }
            if k < end && !is(tokens.get(k), &TokenKind::Comma) {
                return None;
            }
            k += 1;
        }
        return Some(out);
    }
    let (module, taken) = dotted(tokens, at + 1)?;
    let mut k = at + 1 + taken;
    if !is_known(&module) || ident(tokens.get(k)) != Some("import") {
        return None;
    }
    k += 1;
    while k < end {
        match &tokens[k].kind {
            TokenKind::LParen | TokenKind::RParen | TokenKind::Comma => k += 1,
            TokenKind::Ident(member) => {
                let whole = format!("{module}.{member}");
                let bound = if is_ours(&whole) {
                    Bound::Module(whole)
                } else {
                    Bound::Member(module.clone(), member.clone())
                };
                if ident(tokens.get(k + 1)) == Some("as") {
                    out.push((ident(tokens.get(k + 2))?.to_string(), bound));
                    k += 3;
                } else {
                    out.push((member.clone(), bound));
                    k += 1;
                }
            }
            _ => return None,
        }
    }
    Some(out)
}

/// The function of the library a dotted name is: the longest part of `names` after `base`
/// that is one, with how many names it takes. A value (`os.sep`) starts with `__plc_`.
fn lookup(base: &str, names: &[&str]) -> Option<(String, usize)> {
    for n in (0..=names.len()).rev() {
        let mut whole = base.replace('.', "_");
        for part in &names[..n] {
            if !whole.is_empty() {
                whole.push('_');
            }
            whole.push_str(part);
        }
        for prefix in ["__pl_", "__plc_"] {
            let full = format!("{prefix}{whole}");
            if pieces().contains_key(full.as_str()) {
                return Some((full, n));
            }
        }
    }
    None
}

/// What a module of the library has, for the message about a name it lacks.
fn members(module: &str) -> String {
    let lead = format!("{}_", module.replace('.', "_"));
    let mut out: Vec<String> = pieces()
        .keys()
        .filter_map(|k| k.strip_prefix("__plc_").or_else(|| k.strip_prefix("__pl_")))
        .filter_map(|k| k.strip_prefix(lead.as_str()))
        .filter(|k| !k.contains('_') || k.starts_with(|c: char| c.is_ascii_uppercase()))
        .map(str::to_string)
        .collect();
    out.sort_unstable();
    out.join(", ")
}

impl Imports {
    /// `tokens` with the names of the library in place of the program's own for them.
    fn resolve(&self, tokens: &[Token], own: &HashSet<String>) -> Result<Vec<Token>, LangError> {
        let mut out: Vec<Token> = Vec::with_capacity(tokens.len() + 8);
        let mut i = 0;
        while i < tokens.len() {
            let t = &tokens[i];
            let line = t.line;
            let after_dot = i > 0 && is(tokens.get(i - 1), &TokenKind::Dot);
            let bound = match &t.kind {
                TokenKind::Ident(w) if !after_dot => self.names.get(w).map(|b| (w, b)),
                _ => None,
            };
            let Some((word, bound)) = bound else {
                out.push(t.clone());
                i += 1;
                continue;
            };
            let next = tokens.get(i + 1).map(|t| &t.kind);
            // `date=..`: a named argument, or the program's own variable of that name.
            if matches!(next, Some(TokenKind::Eq)) {
                out.push(t.clone());
                i += 1;
                continue;
            }
            let (_, taken) = dotted(tokens, i).unwrap_or_default();
            let taken = taken.max(1);
            let chain: Vec<&str> = (i + 2..i + taken)
                .step_by(2)
                .filter_map(|k| ident(tokens.get(k)))
                .collect();
            let (base, full) = match bound {
                Bound::Module(m) => (m.clone(), m.clone()),
                Bound::Member(m, n) => (format!("{m}.{n}"), m.clone()),
            };
            let found = match bound {
                Bound::Module(_) if chain.is_empty() => None,
                Bound::Module(_) => lookup(&base, &chain).filter(|(_, n)| *n > 0),
                Bound::Member(..) => lookup(&base, &chain),
            };
            // A name the program also gives a value of its own (`date = date(2026, 1, 1)`,
            // a parameter `path`) is the import only where it is called or has a member.
            if own.contains(word) {
                let used = match bound {
                    Bound::Module(_) => found.is_some(),
                    Bound::Member(..) => {
                        matches!(next, Some(TokenKind::LParen))
                            || found.as_ref().is_some_and(|(_, n)| *n > 0)
                    }
                };
                if !used {
                    out.push(t.clone());
                    i += 1;
                    continue;
                }
            }
            if let Some((function, n)) = found {
                let after = i + 1 + 2 * n;
                let called = is(tokens.get(after), &TokenKind::LParen);
                let short = function
                    .trim_start_matches("__plc_")
                    .trim_start_matches("__pl_");
                let member = is(tokens.get(after), &TokenKind::Dot);
                if !called && !member && TEXT_TYPES.contains(&short) {
                    out.push(name("str", line));
                } else if !called
                    && i > 0
                    && matches!(tokens[i - 1].kind, TokenKind::Colon | TokenKind::Arrow)
                    && pieces()
                        .get(function.as_str())
                        .is_some_and(|p| p.starts_with("class"))
                {
                    out.push(name("object", line));
                } else {
                    let value = function.starts_with("__plc_");
                    out.push(name(&function, line));
                    if value && !called {
                        out.push(tok(TokenKind::LParen, line));
                        out.push(tok(TokenKind::RParen, line));
                    }
                }
                i = after;
                continue;
            }
            // `argparse.Namespace`, `subprocess.CalledProcessError`: a type, a kind of error.
            let last = chain
                .last()
                .copied()
                .or(match bound {
                    Bound::Member(_, n) => Some(n.as_str()),
                    _ => None,
                })
                .unwrap_or_default();
            if last == "Namespace" {
                out.push(name("dict", line));
                i += taken;
                continue;
            }
            let error = |n: &str| n.ends_with("Error") || n.ends_with("Expired");
            if error(last) {
                // Kinds of error are known by their ending.
                let kind = if last == "TimeoutExpired" {
                    "TimeoutError"
                } else {
                    last
                };
                out.push(name(kind, line));
                i += taken;
                continue;
            }
            if is_ours(&full) && (!chain.is_empty() || matches!(bound, Bound::Member(..))) {
                let missing = if chain.is_empty() { word } else { chain[0] };
                return Err(LangError::ParseError {
                    line,
                    msg: format!(
                        "`{full}.{missing}` is not in Ahsare's library; `{full}` has: {}",
                        members(&full)
                    ),
                });
            }
            match bound {
                // `import json as js`: the module's own name; `from math import pi`.
                Bound::Module(m) => out.push(name(m, line)),
                Bound::Member(m, n)
                    if ["os", "sys", "time", "math", "json", "re", "heapq"]
                        .contains(&m.as_str()) =>
                {
                    out.push(name(m, line));
                    out.push(tok(TokenKind::Dot, line));
                    out.push(name(n, line));
                }
                Bound::Member(_, n) => out.push(name(n, line)),
            }
            i += 1;
        }
        Ok(out)
    }
}

/// The names a program gives a value, takes as a parameter or loops with.
fn own_names(tokens: &[Token]) -> HashSet<String> {
    let mut out = HashSet::new();
    let mut depth = 0usize;
    let mut head: Option<usize> = None;
    for (i, t) in tokens.iter().enumerate() {
        match &t.kind {
            TokenKind::LParen => {
                if head.is_none()
                    && i >= 2
                    && (ident(tokens.get(i - 2)) == Some("def")
                        || matches!(tokens[i - 2].kind, TokenKind::Kw(Keyword::Fn)))
                {
                    head = Some(depth);
                }
                depth += 1;
            }
            TokenKind::RParen => {
                depth = depth.saturating_sub(1);
                if head == Some(depth) {
                    head = None;
                }
            }
            TokenKind::Ident(w) => {
                let next = tokens.get(i + 1).map(|t| &t.kind);
                let before = i.checked_sub(1).map(|k| &tokens[k].kind);
                let parameter = head.is_some_and(|h| depth == h + 1)
                    && matches!(before, Some(TokenKind::LParen | TokenKind::Comma));
                let assigned = depth == 0 && matches!(next, Some(TokenKind::Eq));
                let looped = matches!(before, Some(TokenKind::Kw(Keyword::For)))
                    || (matches!(before, Some(TokenKind::Comma))
                        && matches!(next, Some(TokenKind::Ident(n)) if n == "in"));
                let bound = matches!(before, Some(TokenKind::Ident(a)) if a == "as")
                    && matches!(next, Some(TokenKind::Colon | TokenKind::Comma));
                if parameter || assigned || looped || bound {
                    out.insert(w.clone());
                }
            }
            _ => {}
        }
    }
    out
}

/// The tokens of an expression inside a text (`f"{os.path.basename(p)}"`), read like the
/// program around it.
pub(crate) fn resolve_inline(tokens: Vec<Token>) -> Result<Vec<Token>, LangError> {
    CURRENT.with(|c| {
        let c = c.borrow();
        if c.0.names.is_empty() {
            return Ok(tokens);
        }
        c.0.resolve(&tokens, &HashSet::new())
    })
}

/// `import collections` .. `collections.Counter(xs)`: its kinds are read by their names
/// alone, as after `from collections import Counter`.
fn without_collections(tokens: &[Token]) -> Option<Vec<Token>> {
    const KINDS: [&str; 6] = [
        "Counter",
        "defaultdict",
        "deque",
        "OrderedDict",
        "namedtuple",
        "ChainMap",
    ];
    let mut names: Vec<&str> = Vec::new();
    for i in 0..tokens.len() {
        if ident(tokens.get(i)) == Some("collections")
            && i > 0
            && matches!(ident(tokens.get(i - 1)), Some("import"))
                | is(tokens.get(i - 1), &TokenKind::Comma)
        {
            names.push(match ident(tokens.get(i + 1)) {
                Some("as") => ident(tokens.get(i + 2))?,
                _ => "collections",
            });
        }
    }
    if names.is_empty() {
        return None;
    }
    let mut out = Vec::with_capacity(tokens.len());
    let mut i = 0;
    while i < tokens.len() {
        let named = ident(tokens.get(i)).is_some_and(|w| names.contains(&w))
            && !(i > 0 && is(tokens.get(i - 1), &TokenKind::Dot))
            && is(tokens.get(i + 1), &TokenKind::Dot)
            && ident(tokens.get(i + 2)).is_some_and(|k| KINDS.contains(&k));
        if named {
            i += 2;
        }
        out.push(tokens[i].clone());
        i += 1;
    }
    Some(out)
}

/// Reads the imports, `yield` and `with` of a program and adds what it uses of the library.
/// `None` when it has none of them.
pub(crate) fn splice(tokens: &[Token]) -> Result<Option<Vec<Token>>, LangError> {
    let plain = plain_words(tokens);
    let tokens = plain.as_deref().unwrap_or(tokens);
    let dressed = dress_classes(tokens)?.or_else(|| plain.clone());
    let read = splice_read(dressed.as_deref().unwrap_or(tokens))?;
    Ok(read.or(dressed))
}

/// `...` as the body of a block is `pass`; `raise SystemExit(n)` where nothing takes it is
/// `sys.exit(n)`.
fn plain_words(tokens: &[Token]) -> Option<Vec<Token>> {
    let dots = |i: usize| {
        is(tokens.get(i), &TokenKind::DotDot)
            && is(tokens.get(i + 1), &TokenKind::Dot)
            && matches!(
                tokens.get(i + 2).map(|t| &t.kind),
                Some(TokenKind::Newline | TokenKind::Eof | TokenKind::Dedent) | None
            )
            && (starts_line(tokens, i) || is(tokens.get(i - 1), &TokenKind::Colon))
    };
    let leaves = |i: usize| {
        ident(tokens.get(i)) == Some("raise") && ident(tokens.get(i + 1)) == Some("SystemExit")
    };
    let kept = (0..tokens.len())
        .any(|i| ident(tokens.get(i)) == Some("SystemExit") && (i == 0 || !leaves(i - 1)));
    if !(0..tokens.len()).any(|i| dots(i) || !kept && leaves(i)) {
        return None;
    }
    let mut out = Vec::with_capacity(tokens.len());
    let mut i = 0;
    while i < tokens.len() {
        let line = tokens[i].line;
        if dots(i) {
            out.push(name("pass", line));
            i += 2;
            continue;
        }
        if !kept && leaves(i) {
            out.extend([
                name("sys", line),
                tok(TokenKind::Dot, line),
                name("exit", line),
            ]);
            i += 2;
            if !is(tokens.get(i), &TokenKind::LParen) {
                out.push(tok(TokenKind::LParen, line));
                out.push(tok(TokenKind::RParen, line));
            }
            continue;
        }
        out.push(tokens[i].clone());
        i += 1;
    }
    Some(out)
}

fn splice_read(tokens: &[Token]) -> Result<Option<Vec<Token>>, LangError> {
    let word = |t: &Token, w: &str| matches!(&t.kind, TokenKind::Ident(s) if s == w);
    let any = |w: &str| tokens.iter().any(|t| word(t, w));
    let imports_any = any("import");
    let yields = any("yield");
    let enters = any("__enter__");
    let streams = any("stdout") || any("stderr");
    let loop_ends = tokens.iter().enumerate().any(|(i, t)| {
        matches!(t.kind, TokenKind::Kw(Keyword::Else)) && ended_loop(tokens, i).is_some()
    });
    if !(imports_any || yields || enters || streams || loop_ends) {
        return Ok(None);
    }
    let short = without_collections(tokens);
    let tokens = short.as_deref().unwrap_or(tokens);
    let mut changed = short.is_some();
    let mut imports = Imports::default();
    let mut work: Vec<Token> = Vec::with_capacity(tokens.len());
    let mut i = 0;
    let mut depth = 0usize;
    while i < tokens.len() {
        let t = &tokens[i];
        match t.kind {
            TokenKind::Indent => depth += 1,
            TokenKind::Dedent => depth = depth.saturating_sub(1),
            _ => {}
        }
        // `import "lib/geo"` is Ahsare's own import.
        let line = (word(t, "import") || word(t, "from"))
            && starts_line(tokens, i)
            && ident(tokens.get(i + 1)).is_some();
        if line {
            if let Some(names) = import_line(tokens, i) {
                imports.names.extend(names);
                changed = true;
                i = import_end(tokens, i);
                if depth > 0 {
                    work.push(name("pass", t.line));
                } else {
                    i += 1;
                }
                continue;
            }
        }
        // `Point = namedtuple("Point", ["x", "y"])`, `class Point(NamedTuple):`: a dataclass.
        if let Some((made, next)) = named_tuple(tokens, i) {
            work.extend(made);
            changed = true;
            i = next;
            continue;
        }
        // `sys.stdout` handed to something that writes: the number of the stream.
        let stream = match ident(tokens.get(i + 2)) {
            Some("stdout") => Some(1),
            Some("stderr") => Some(2),
            _ => None,
        };
        if let (true, Some(n)) = (
            word(t, "sys") && is(tokens.get(i + 1), &TokenKind::Dot),
            stream,
        ) {
            let open = matches!(
                i.checked_sub(1).map(|k| &tokens[k].kind),
                Some(TokenKind::LParen | TokenKind::Comma)
            ) || i >= 2
                && is(tokens.get(i - 1), &TokenKind::Eq)
                && ident(tokens.get(i - 2)) == Some("stream");
            let shut = matches!(
                tokens.get(i + 3).map(|t| &t.kind),
                Some(TokenKind::RParen | TokenKind::Comma)
            );
            if open && shut {
                work.push(tok(TokenKind::Int(n), t.line));
                changed = true;
                i += 3;
                continue;
            }
        }
        work.push(t.clone());
        i += 1;
    }
    let mut needed: BTreeSet<String> = BTreeSet::new();
    if !imports.names.is_empty() {
        let own = own_names(&work);
        work = imports.resolve(&work, &own)?;
        let mut uses = Uses::default();
        let mut enums = false;
        for b in imports.names.values() {
            let (Bound::Module(m) | Bound::Member(m, _)) = b;
            uses.paths |= m == "pathlib";
            uses.dates |= m == "datetime";
            enums |= m == "enum";
        }
        // Every word of the program, those inside its texts too.
        let mut words: HashSet<String> = HashSet::new();
        let mut slash = false;
        let mut collect = |tokens: &[Token]| {
            for t in tokens {
                match &t.kind {
                    TokenKind::Ident(w) => {
                        words.insert(w.clone());
                    }
                    TokenKind::Slash | TokenKind::SlashEq => slash = true,
                    _ => {}
                }
            }
        };
        collect(&work);
        for t in &work {
            let TokenKind::Str(parts) = &t.kind else {
                continue;
            };
            for p in parts {
                let StrPart::Expr { src, line } = p else {
                    continue;
                };
                if let Ok(inner) = crate::lexer::lex_inline_expr(src, *line, false) {
                    collect(&imports.resolve(&inner, &HashSet::new())?);
                }
            }
        }
        for w in &words {
            if w.starts_with("__pl") {
                needed.insert(w.clone());
            }
            for (on, prefixes) in [
                (uses.paths, ["__pl_path_", "__pl_pathf_"]),
                (uses.dates, ["__pl_dt_", "__pl_dtf_"]),
            ] {
                for prefix in prefixes {
                    if on && is_member(prefix, w) {
                        needed.insert(format!("{prefix}{w}"));
                    }
                }
            }
        }
        if enums {
            needed.extend(["Member", "of", "named"].map(|n| format!("__pl_enum_{n}")));
        }
        if uses.paths && slash {
            needed.insert("__pl_path_slash".into());
        }
        if uses.dates {
            needed.insert("__pl_datetime_minus".into());
            if words.contains("replace") {
                needed.insert("__pl_dt_set".into());
            }
        }
        if words.contains("digest") && words.iter().any(|w| w.starts_with("__pl_hashlib")) {
            needed.insert("__pl_hashlib_digest".into());
        }
        if words.contains("read_bytes") && words.iter().any(|w| w.starts_with("__pl_hashlib")) {
            needed.insert("__pl_hashlib_filehash".into());
        }
        CURRENT.with(|c| *c.borrow_mut() = (imports, uses));
    }
    if !needed.is_empty() {
        let library = library(needed)?;
        let end = work
            .iter()
            .rposition(|t| matches!(t.kind, TokenKind::Eof))
            .unwrap_or(work.len());
        // Before the end of the file, behind the program's last line.
        let tail = work.split_off(end);
        if work
            .last()
            .is_some_and(|t| !matches!(t.kind, TokenKind::Newline | TokenKind::Dedent))
        {
            work.push(tok(TokenKind::Newline, 0));
        }
        work.extend(library);
        work.extend(tail);
    }
    if work.iter().any(|t| word(t, "__enter__")) {
        if let Some(new) = with_blocks(&work) {
            work = new;
            changed = true;
        }
    }
    if loop_ends {
        work = loop_elses(work);
        changed = true;
    }
    if yields {
        if let Some(new) = generators(&work)? {
            work = new;
            changed = true;
        }
    }
    Ok(changed.then_some(work))
}

/// The names of the fields a class body gives with their types, and where the body ends.
/// `compared`: without those a dataclass leaves out of its comparisons.
fn class_fields(tokens: &[Token], indent: usize, compared: bool) -> (Vec<String>, usize) {
    let mut fields = Vec::new();
    let mut depth = 0usize;
    let mut i = indent;
    while i < tokens.len() {
        match tokens[i].kind {
            TokenKind::Indent => depth += 1,
            TokenKind::Dedent => {
                depth -= 1;
                if depth == 0 {
                    return (fields, i);
                }
            }
            _ if depth == 1
                && starts_line(tokens, i)
                && is(tokens.get(i + 1), &TokenKind::Colon) =>
            {
                let end = line_end(tokens, i);
                let left_out = ident(tokens.get(i + 2)) == Some("ClassVar")
                    || compared
                        && (i..end).any(|k| {
                            ident(tokens.get(k)) == Some("compare")
                                && matches!(
                                    tokens.get(k + 2).map(|t| &t.kind),
                                    Some(TokenKind::Kw(Keyword::False))
                                )
                                || ident(tokens.get(k)) == Some("compare")
                                    && ident(tokens.get(k + 2)) == Some("False")
                        });
                if let (Some(f), false) = (ident(tokens.get(i)), left_out) {
                    fields.push(f.to_string());
                }
                i = end;
                continue;
            }
            _ => {}
        }
        i += 1;
    }
    (fields, i)
}

/// The tokens of methods written as text, for the body of the class at `line`.
fn methods_of(text: &str, line: usize) -> Result<Vec<Token>, LangError> {
    let mut all = crate::lexer::lex_plain(&format!("class X:\n{text}"))?;
    let first = all
        .iter()
        .position(|t| matches!(t.kind, TokenKind::Indent))
        .map_or(0, |k| k + 1);
    let last = all
        .iter()
        .rposition(|t| matches!(t.kind, TokenKind::Dedent))
        .unwrap_or(all.len());
    all.truncate(last);
    let mut body = all.split_off(first);
    for t in &mut body {
        t.line = line;
    }
    Ok(body)
}

/// What Python writes into a class by itself: the order of a `@dataclass(order=True)`, the
/// tuple a named tuple is (`p[0]`, `x, y = p`, `p._replace(x=1)`, `p._asdict()`,
/// `Point._fields`), and `replace(p, x=1)` of `dataclasses`. `None` when there is none.
fn dress_classes(tokens: &[Token]) -> Result<Option<Vec<Token>>, LangError> {
    let any = |w: &str| tokens.iter().any(|t| ident(Some(t)) == Some(w));
    let named = any("namedtuple") || any("NamedTuple");
    let data = any("dataclass");
    let renews = data && any("replace");
    if !named && !(data && any("order")) && !renews {
        return Ok(None);
    }
    // `p[0]`: every reading by place then asks what it reads from.
    let places = tokens.windows(4).any(|w| {
        is(w.get(1), &TokenKind::LBracket)
            && (matches!(w[2].kind, TokenKind::Int(_)) && is(w.get(3), &TokenKind::RBracket)
                || is(w.get(2), &TokenKind::Minus) && matches!(w[3].kind, TokenKind::Int(_)))
            && (ident(w.first()).is_some() || is(w.first(), &TokenKind::RParen))
    });
    let row = |of: &str, fields: &[String]| {
        let all: Vec<String> = fields.iter().map(|f| format!("{of}.{f}, ")).collect();
        format!("({})", all.concat().trim_end())
    };
    let renew = |class: &str, fields: &[String]| {
        let all: Vec<String> = fields
            .iter()
            .map(|f| format!("{f}=k.get(\"{f}\", self.{f})"))
            .collect();
        format!(
            "    def _replace(self, **k):\n        return {class}({})\n",
            all.join(", ")
        )
    };
    let of_tuple = |class: &str, fields: &[String]| {
        let row = row("self", fields);
        let mut text = renew(class, fields);
        let pairs: Vec<String> = fields
            .iter()
            .map(|f| format!("\"{f}\": self.{f}"))
            .collect();
        text.push_str(&format!(
            "    def _asdict(self):\n        return {{{}}}\n    def __iter__(self):\n        return {row}\n    def __len__(self):\n        return {}\n",
            pairs.join(", "),
            fields.len()
        ));
        if places {
            text.push_str(&format!(
                "    def __getitem__(self, i):\n        return {row}[i]\n"
            ));
        }
        text
    };
    let mut out: Vec<Token> = Vec::with_capacity(tokens.len() + 64);
    let mut tuples: HashMap<String, Vec<String>> = HashMap::new();
    // Methods to write at the end of a class body, by the token that ends it.
    let mut waiting: HashMap<usize, Vec<Token>> = HashMap::new();
    let mut ordered = false;
    let mut record = false;
    let mut i = 0;
    while i < tokens.len() {
        if let Some(methods) = waiting.remove(&i) {
            out.extend(methods);
        }
        let t = &tokens[i];
        if is(Some(t), &TokenKind::At) && starts_line(tokens, i) {
            let end = line_end(tokens, i);
            if (i..end).any(|k| ident(tokens.get(k)) == Some("dataclass")) {
                record = true;
                ordered = (i..end).any(|k| {
                    ident(tokens.get(k)) == Some("order")
                        && !matches!(
                            tokens.get(k + 2).map(|t| &t.kind),
                            Some(TokenKind::Kw(Keyword::False))
                        )
                });
            }
        }
        if ident(Some(t)) == Some("class") && starts_line(tokens, i) {
            let is_tuple = ident(tokens.get(i + 3)) == Some("NamedTuple")
                && is(tokens.get(i + 4), &TokenKind::RParen);
            let end = line_end(tokens, i);
            if let (Some(class), true) = (
                ident(tokens.get(i + 1)),
                is(tokens.get(end + 1), &TokenKind::Indent),
            ) {
                let (fields, close) = class_fields(tokens, end + 1, false);
                let mut text = String::new();
                if is_tuple {
                    text = of_tuple(class, &fields);
                    tuples.insert(class.to_string(), fields);
                } else if record && !fields.is_empty() {
                    if renews {
                        text = renew(class, &fields);
                    }
                    if ordered {
                        let (compared, _) = class_fields(tokens, end + 1, true);
                        let (a, b) = (row("self", &compared), row("o", &compared));
                        for (method, sign) in [("lt", "<"), ("le", "<="), ("gt", ">"), ("ge", ">=")]
                        {
                            text.push_str(&format!(
                                "    def __{method}__(self, o):\n        return {a} {sign} {b}\n"
                            ));
                        }
                    }
                }
                if !text.is_empty() {
                    waiting.insert(close, methods_of(&text, t.line)?);
                }
            }
            (ordered, record) = (false, false);
        }
        // `Point = namedtuple("Point", "x y")`.
        if ident(Some(t)) != Some("class") {
            if let (Some((mut made, next)), Some(class)) = (named_tuple(tokens, i), ident(Some(t)))
            {
                if let Some(open) = made
                    .iter()
                    .position(|t| matches!(t.kind, TokenKind::Indent))
                {
                    let (fields, close) = class_fields(&made, open, false);
                    let methods = methods_of(&of_tuple(class, &fields), t.line)?;
                    made.splice(close..close, methods);
                    tuples.insert(class.to_string(), fields);
                }
                out.extend(made);
                i = next;
                continue;
            }
            // `Point._fields`.
            if let (Some(fields), true, Some("_fields")) = (
                tuples.get(class_word(t)),
                is(tokens.get(i + 1), &TokenKind::Dot),
                ident(tokens.get(i + 2)),
            ) {
                out.push(tok(TokenKind::LParen, t.line));
                for f in fields {
                    out.push(tok(TokenKind::Str(vec![StrPart::Lit(f.clone())]), t.line));
                    out.push(tok(TokenKind::Comma, t.line));
                }
                out.push(tok(TokenKind::RParen, t.line));
                i += 3;
                continue;
            }
        }
        // `replace(p, x=1)`, `dataclasses.replace(p, x=1)`.
        if renews
            && ident(Some(t)) == Some("replace")
            && is(tokens.get(i + 1), &TokenKind::LParen)
            && ident(tokens.get(i + 2)).is_some()
            && is(tokens.get(i + 3), &TokenKind::Comma)
            && ident(tokens.get(i + 4)).is_some()
            && is(tokens.get(i + 5), &TokenKind::Eq)
        {
            let after = i
                .checked_sub(1)
                .is_some_and(|k| is(tokens.get(k), &TokenKind::Dot));
            let of_module = after && i >= 2 && ident(tokens.get(i - 2)) == Some("dataclasses");
            if !after || of_module {
                if of_module {
                    out.truncate(out.len() - 2);
                }
                out.push(tokens[i + 2].clone());
                out.push(tok(TokenKind::Dot, t.line));
                out.push(name("_replace", t.line));
                out.push(tokens[i + 1].clone());
                i += 4;
                continue;
            }
        }
        out.push(t.clone());
        i += 1;
    }
    Ok(Some(out))
}

fn class_word(t: &Token) -> &str {
    ident(Some(t)).unwrap_or_default()
}

/// A named tuple at the start of the line at `at`, as a `@dataclass` with its fields, and
/// where the reading goes on.
fn named_tuple(tokens: &[Token], at: usize) -> Option<(Vec<Token>, usize)> {
    if !starts_line(tokens, at) {
        return None;
    }
    let line = tokens[at].line;
    let n = |s: &str| name(s, line);
    let k = |kind: TokenKind| tok(kind, line);
    let mut out = vec![k(TokenKind::At), n("dataclass"), k(TokenKind::Newline)];
    let word = ident(tokens.get(at))?;
    if word == "class" {
        let shape = is(tokens.get(at + 2), &TokenKind::LParen)
            && ident(tokens.get(at + 3)) == Some("NamedTuple")
            && is(tokens.get(at + 4), &TokenKind::RParen);
        if !shape {
            return None;
        }
        out.extend([n("class"), tokens[at + 1].clone()]);
        return Some((out, at + 5));
    }
    if !is(tokens.get(at + 1), &TokenKind::Eq) {
        return None;
    }
    let mut p = at + 2;
    if ident(tokens.get(p)) == Some("collections") {
        p += 2;
    }
    if ident(tokens.get(p)) != Some("namedtuple") || !is(tokens.get(p + 1), &TokenKind::LParen) {
        return None;
    }
    let end = line_end(tokens, p);
    let mut texts: Vec<String> = Vec::new();
    for t in &tokens[p + 2..end] {
        match &t.kind {
            TokenKind::Str(parts) => texts.push(match parts.as_slice() {
                [StrPart::Lit(s)] => s.clone(),
                _ => return None,
            }),
            TokenKind::Comma
            | TokenKind::LBracket
            | TokenKind::RBracket
            | TokenKind::LParen
            | TokenKind::RParen => {}
            // `defaults=..`: not read here.
            _ => return None,
        }
    }
    let fields: Vec<&str> = texts
        .iter()
        .skip(1)
        .flat_map(|t| t.split([' ', ',']))
        .filter(|f| !f.is_empty())
        .collect();
    if fields.is_empty() {
        return None;
    }
    out.extend([
        n("class"),
        n(word),
        k(TokenKind::Colon),
        k(TokenKind::Newline),
        k(TokenKind::Indent),
    ]);
    for f in fields {
        out.extend([
            n(f),
            k(TokenKind::Colon),
            n("object"),
            k(TokenKind::Newline),
        ]);
    }
    out.push(k(TokenKind::Dedent));
    Some((out, end + 1))
}

/// The tokens of the pieces in `needed` and of everything those use.
fn library(needed: BTreeSet<String>) -> Result<Vec<Token>, LangError> {
    let mut all = needed.clone();
    let mut todo: Vec<String> = needed.into_iter().collect();
    while let Some(one) = todo.pop() {
        let Some(piece) = pieces().get(one.as_str()) else {
            continue;
        };
        for (at, _) in piece.match_indices("__pl") {
            let word: &str = &piece[at..];
            let end = word
                .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                .unwrap_or(word.len());
            let word = &word[..end];
            if pieces().contains_key(word) && all.insert(word.to_string()) {
                todo.push(word.to_string());
            }
        }
    }
    let mut text = String::new();
    for one in &all {
        if let Some(piece) = pieces().get(one.as_str()) {
            text.push_str(piece);
        }
    }
    text.push_str("# ahsare: python\n");
    let mut tokens = crate::lexer::lex_plain(&text)?;
    // The mark of Python's rules and the end of the file.
    while matches!(
        tokens.last().map(|t| &t.kind),
        Some(TokenKind::Eof | TokenKind::Ident(_))
    ) {
        tokens.pop();
    }
    // Line 0: the library is no line of the program.
    for t in &mut tokens {
        t.line = 0;
    }
    Ok(tokens)
}

/// `with Timer() as t:` over a class with `__enter__`: the value enters, the block runs
/// under `try` .. `finally`, and `__exit__` hears of the error that left it.
fn with_blocks(tokens: &[Token]) -> Option<Vec<Token>> {
    let mut count = 0usize;
    let mut out = tokens.to_vec();
    let mut any = false;
    let mut from = 0;
    while let Some(at) = (from..out.len()).find(|&i| {
        ident(out.get(i)) == Some("with")
            && starts_line(&out, i)
            && ident(out.get(i + 1)).is_some_and(|n| n != "open")
            && !is(out.get(i + 1), &TokenKind::Eq)
    }) {
        from = at + 1;
        let end = line_end(&out, at);
        if !is(out.get(end.wrapping_sub(1)), &TokenKind::Colon)
            || !is(out.get(end + 1), &TokenKind::Indent)
        {
            continue;
        }
        let line = out[at].line;
        // The first value: up to a comma outside brackets.
        let mut depth = 0usize;
        let mut comma = None;
        for (k, t) in out.iter().enumerate().take(end - 1).skip(at + 1) {
            match t.kind {
                TokenKind::LParen | TokenKind::LBracket | TokenKind::LBrace => depth += 1,
                TokenKind::RParen | TokenKind::RBracket | TokenKind::RBrace => {
                    depth = depth.saturating_sub(1)
                }
                TokenKind::Comma if depth == 0 => {
                    comma = Some(k);
                    break;
                }
                _ => {}
            }
        }
        let first_end = comma.unwrap_or(end - 1);
        let as_at = (at + 1..first_end).find(|k| ident(out.get(*k)) == Some("as"));
        let value: Vec<Token> = out[at + 1..as_at.unwrap_or(first_end)].to_vec();
        // `with path.open() as f`: a file, which needs no such care.
        let last_call = value
            .iter()
            .enumerate()
            .rev()
            .find(|(k, t)| {
                matches!(t.kind, TokenKind::Ident(_)) && is(value.get(k + 1), &TokenKind::LParen)
            })
            .and_then(|(_, t)| ident(Some(t)));
        if last_call == Some("open") {
            continue;
        }
        let mut depth = 0usize;
        let close = (end + 1..out.len()).find(|&k| {
            match out[k].kind {
                TokenKind::Indent => depth += 1,
                TokenKind::Dedent => depth -= 1,
                _ => {}
            }
            depth == 0
        })?;
        count += 1;
        any = true;
        let (cm, err, caught) = (
            format!("__py_w{count}"),
            format!("__py_we{count}"),
            format!("__py_wx{count}"),
        );
        let n = |s: &str| name(s, line);
        let k = |kind: TokenKind| tok(kind, line);
        let unit = || [k(TokenKind::Ident("None".into()))];
        let mut new: Vec<Token> = vec![n(&cm), k(TokenKind::Eq)];
        new.extend(value);
        new.push(k(TokenKind::Newline));
        let bound = match as_at {
            Some(a) if a + 2 == first_end => ident(out.get(a + 1)).map(str::to_string),
            _ => None,
        };
        let entered = bound.clone().unwrap_or(format!("__py_wv{count}"));
        new.extend([
            n(&entered),
            k(TokenKind::Eq),
            n(&cm),
            k(TokenKind::Dot),
            n("__enter__"),
            k(TokenKind::LParen),
            k(TokenKind::RParen),
            k(TokenKind::Newline),
            n(&err),
            k(TokenKind::Eq),
        ]);
        new.extend(unit());
        let block = |word: &str| {
            [
                n(word),
                k(TokenKind::Colon),
                k(TokenKind::Newline),
                k(TokenKind::Indent),
            ]
        };
        new.push(k(TokenKind::Newline));
        new.extend(block("try"));
        new.extend(block("try"));
        match comma {
            // `with a as x, b as y:`: the rest as a `with` of its own inside.
            Some(c) => {
                new.push(n("with"));
                new.extend(out[c + 1..=close].iter().cloned());
                new.push(k(TokenKind::Dedent));
            }
            None => new.extend(out[end + 2..=close].iter().cloned()),
        }
        new.extend([
            n("except"),
            n("Exception"),
            n("as"),
            n(&caught),
            k(TokenKind::Colon),
            k(TokenKind::Newline),
            k(TokenKind::Indent),
            n(&err),
            k(TokenKind::Eq),
            n(&caught),
            k(TokenKind::Newline),
            n("raise"),
            k(TokenKind::Newline),
            k(TokenKind::Dedent),
            k(TokenKind::Dedent),
        ]);
        new.extend(block("finally"));
        // `with Timer() as t` where `__enter__` gives the object: it is `t` that leaves.
        let leave = |who: &str| {
            let mut v = vec![
                n(who),
                k(TokenKind::Dot),
                n("__exit__"),
                k(TokenKind::LParen),
                n(&err),
                k(TokenKind::Comma),
                n(&err),
                k(TokenKind::Comma),
            ];
            v.extend(unit());
            v.push(k(TokenKind::RParen));
            v.push(k(TokenKind::Newline));
            v
        };
        let kind_of = |who: &str| {
            vec![
                n("type"),
                k(TokenKind::LParen),
                n(who),
                k(TokenKind::RParen),
            ]
        };
        new.push(k(TokenKind::Kw(Keyword::If)));
        new.extend(kind_of(&entered));
        new.push(k(TokenKind::EqEq));
        new.extend(kind_of(&cm));
        new.extend([
            k(TokenKind::Colon),
            k(TokenKind::Newline),
            k(TokenKind::Indent),
        ]);
        new.extend(leave(&entered));
        new.push(k(TokenKind::Dedent));
        new.push(k(TokenKind::Kw(Keyword::Else)));
        new.extend([
            k(TokenKind::Colon),
            k(TokenKind::Newline),
            k(TokenKind::Indent),
        ]);
        new.extend(leave(&cm));
        new.push(k(TokenKind::Dedent));
        new.push(k(TokenKind::Dedent));
        out.splice(at..=close, new);
    }
    any.then_some(out)
}

/// For an `else` at the start of a line right behind a loop's block: where the loop's line
/// starts.
fn ended_loop(tokens: &[Token], at: usize) -> Option<usize> {
    if at == 0 || !matches!(tokens[at - 1].kind, TokenKind::Dedent) {
        return None;
    }
    // The dedents in front of it end nested blocks; the last one is the loop's own.
    let mut depth = 0usize;
    let mut open = None;
    for k in (0..at).rev() {
        match tokens[k].kind {
            TokenKind::Dedent => depth += 1,
            TokenKind::Indent => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    open = Some(k);
                    break;
                }
            }
            _ if depth == 0 => return None,
            _ => {}
        }
    }
    let mut head = open?.checked_sub(1)?;
    while head > 0 && !starts_line(tokens, head) || matches!(tokens[head].kind, TokenKind::Newline)
    {
        head -= 1;
    }
    matches!(
        tokens[head].kind,
        TokenKind::Kw(Keyword::For | Keyword::While)
    )
    .then_some(head)
}

/// `for x in xs: .. else: ..`: the last block runs when no `break` left the loop. A name
/// remembers the `break`.
fn loop_elses(mut tokens: Vec<Token>) -> Vec<Token> {
    let mut count = 0usize;
    while let Some((at, head)) = (0..tokens.len()).find_map(|i| {
        matches!(tokens[i].kind, TokenKind::Kw(Keyword::Else))
            .then(|| ended_loop(&tokens, i))
            .flatten()
            .map(|head| (i, head))
    }) {
        count += 1;
        let left = format!("__py_left{count}");
        let line = tokens[head].line;
        let mark = |value: Keyword, line: usize| {
            [
                name(&left, line),
                tok(TokenKind::Eq, line),
                tok(TokenKind::Kw(value), line),
            ]
        };
        let mut out: Vec<Token> = tokens[..head].to_vec();
        out.extend(mark(Keyword::False, line));
        out.push(tok(TokenKind::Newline, line));
        let mut k = head;
        while k < at {
            let t = &tokens[k];
            let inner = k > head
                && starts_line(&tokens, k)
                && matches!(t.kind, TokenKind::Kw(Keyword::For | Keyword::While));
            if inner {
                // The `break`s of a loop inside are its own.
                let end = block_end(&tokens, k).min(at);
                out.extend(tokens[k..end].iter().cloned());
                k = end;
                continue;
            }
            if matches!(&t.kind, TokenKind::Ident(w) if w == "break") {
                out.extend(mark(Keyword::True, t.line));
                out.push(tok(TokenKind::Semicolon, t.line));
            }
            out.push(t.clone());
            k += 1;
        }
        let line = tokens[at].line;
        out.extend([
            tok(TokenKind::Kw(Keyword::If), line),
            tok(TokenKind::Kw(Keyword::Not), line),
            name(&left, line),
        ]);
        out.extend(tokens[at + 1..].iter().cloned());
        tokens = out;
    }
    tokens
}

/// A function with `yield` gives the list of what it yields. That is what a caller sees
/// that walks it, sums it or makes it a list; a function that prints between its values or
/// never ends would show the difference, so it is refused.
fn generators(tokens: &[Token]) -> Result<Option<Vec<Token>>, LangError> {
    const HELD: &str = "__py_yielded";
    let mut out = tokens.to_vec();
    let mut any = false;
    while let Some(at) = out
        .iter()
        .position(|t| matches!(&t.kind, TokenKind::Ident(w) if w == "yield"))
    {
        let line = out[at].line;
        let bad = |msg: &str| {
            Err(LangError::ParseError {
                line,
                msg: msg.to_string(),
            })
        };
        if !starts_line(&out, at) {
            return bad("`yield` stands on a line of its own here: `yield value`; a value sent into a generator is not there");
        }
        // The innermost `def` around it.
        let mut depth = 0i64;
        let mut head = None;
        for k in (0..at).rev() {
            match &out[k].kind {
                TokenKind::Dedent => depth += 1,
                TokenKind::Indent => depth -= 1,
                TokenKind::Ident(w) if w == "def" && depth < 0 && starts_line(&out, k) => {
                    // Its own body, not that of a function that ended before.
                    let body = line_end(&out, k) + 1;
                    let inside = out[body..at]
                        .iter()
                        .map(|t| match t.kind {
                            TokenKind::Indent => 1,
                            TokenKind::Dedent => -1,
                            _ => 0i64,
                        })
                        .sum::<i64>();
                    if inside > 0 {
                        head = Some(k);
                        break;
                    }
                }
                _ => {}
            }
        }
        let Some(head) = head else {
            return bad("`yield` stands outside a function");
        };
        let open = line_end(&out, head) + 1;
        let mut depth = 0usize;
        let mut close = open;
        for (k, t) in out.iter().enumerate().skip(open) {
            match t.kind {
                TokenKind::Indent => depth += 1,
                TokenKind::Dedent => {
                    depth -= 1;
                    if depth == 0 {
                        close = k;
                        break;
                    }
                }
                _ => {}
            }
        }
        let mut body: Vec<Token> = Vec::with_capacity(close - open + 16);
        let n = |s: &str, line: usize| name(s, line);
        let give = |line: usize| {
            [
                n("return", line),
                n(HELD, line),
                tok(TokenKind::Newline, line),
            ]
        };
        body.push(out[open].clone());
        body.extend([
            n(HELD, line),
            tok(TokenKind::Eq, line),
            tok(TokenKind::LBracket, line),
            tok(TokenKind::RBracket, line),
            tok(TokenKind::Newline, line),
        ]);
        let mut k = open + 1;
        while k < close {
            let t = &out[k];
            let here = t.line;
            let first = starts_line(&out, k);
            let word = ident(Some(t));
            if matches!(word, Some("print" | "input")) && is(out.get(k + 1), &TokenKind::LParen)
                || matches!(t.kind, TokenKind::Kw(Keyword::Print))
            {
                return Err(LangError::ParseError {
                    line: here,
                    msg: "This function yields its values and prints between them: Ahsare works a generator out to its end before the first value is used, so the lines would come in another order. Print where the values are used, or call a function that prints".into(),
                });
            }
            let endless = matches!(t.kind, TokenKind::Kw(Keyword::While))
                && matches!(
                    out.get(k + 1).map(|t| &t.kind),
                    Some(TokenKind::Kw(Keyword::True) | TokenKind::Int(1))
                )
                || matches!(t.kind, TokenKind::Kw(Keyword::While))
                    && ident(out.get(k + 1)) == Some("True");
            if endless {
                let end = block_end(&out, k);
                let leaves = out[k..end].iter().any(|t| {
                    matches!(&t.kind, TokenKind::Ident(w) if w == "break" || w == "return" || w == "raise")
                        || matches!(t.kind, TokenKind::Kw(Keyword::Return))
                });
                if !leaves {
                    return Err(LangError::ParseError {
                        line: here,
                        msg: "This generator never ends: Ahsare works a generator out to its end before the first value is used. Give it a limit (`while a < limit:`), or write the loop where the values are used".into(),
                    });
                }
            }
            if first && word == Some("yield") {
                // `yield x; i += 1`: the line goes on after the `;`.
                let end = import_end(&out, k);
                if ident(out.get(k + 1)) == Some("from") {
                    // `yield from xs`: `held += list(xs)`.
                    body.extend([
                        n(HELD, here),
                        tok(TokenKind::PlusEq, here),
                        n("list", here),
                        tok(TokenKind::LParen, here),
                    ]);
                    body.extend(out[k + 2..end].iter().cloned());
                    body.push(tok(TokenKind::RParen, here));
                } else {
                    body.extend([
                        n(HELD, here),
                        tok(TokenKind::Dot, here),
                        n("append", here),
                        tok(TokenKind::LParen, here),
                        tok(TokenKind::LParen, here),
                    ]);
                    body.extend(out[k + 1..end].iter().cloned());
                    body.push(tok(TokenKind::RParen, here));
                    body.push(tok(TokenKind::RParen, here));
                }
                k = end;
                continue;
            }
            let returns =
                word == Some("return") || matches!(t.kind, TokenKind::Kw(Keyword::Return));
            if first && returns && !is(out.get(k + 1), &TokenKind::Newline) {
                return Err(LangError::ParseError {
                    line: here,
                    msg: "A generator's `return` takes no value here".into(),
                });
            }
            body.push(t.clone());
            if first && returns {
                body.push(n(HELD, here));
            }
            k += 1;
        }
        let mut last = give(line);
        last[0] = tok(TokenKind::Kw(Keyword::Return), line);
        body.extend(last);
        body.push(out[close].clone());
        out.splice(open..=close, body);
        any = true;
    }
    Ok(any.then_some(out))
}

/// Where the block of the line at `at` ends.
fn block_end(tokens: &[Token], at: usize) -> usize {
    let mut depth = 0usize;
    let mut k = line_end(tokens, at) + 1;
    while k < tokens.len() {
        match tokens[k].kind {
            TokenKind::Indent => depth += 1,
            TokenKind::Dedent => depth = depth.saturating_sub(1),
            _ => {}
        }
        if depth == 0 {
            return k;
        }
        k += 1;
    }
    k
}

/// `p.read_text()`, `d.strftime(..)`: the function of the library for a method of a path or
/// a date, in a program that imports them. `fields` asks for a member without brackets.
pub(crate) fn member(name: &str, field: bool) -> Option<String> {
    let uses = uses();
    let (path, date) = if field {
        ("__pl_pathf_", "__pl_dtf_")
    } else {
        ("__pl_path_", "__pl_dt_")
    };
    let own = !matches!(name, "slash" | "ext" | "set");
    if uses.paths && own && is_member(path, name) {
        return Some(format!("{path}{name}"));
    }
    if uses.dates && own && is_member(date, name) {
        return Some(format!("{date}{name}"));
    }
    None
}
