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
const MODULES: [&str; 33] = [
    "stat",
    "filecmp",
    "html",
    "concurrent",
    "concurrent.futures",
    "contextlib",
    "decimal",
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
            let typed = i > 0 && matches!(tokens[i - 1].kind, TokenKind::Colon | TokenKind::Arrow);
            if matches!(next, Some(TokenKind::Eq)) && !typed {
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
            let error = |n: &str| {
                n.ends_with("Error")
                    || n.ends_with("Expired")
                    || n == "InvalidOperation"
                    || n == "DivisionByZero"
            };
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
            // `os` has more names in Python than the library knows.
            let inside = if chain.first() == Some(&"path") && chain.len() > 1 {
                Some(("os.path", chain[1]))
            } else {
                chain.first().filter(|c| **c != "path").map(|c| ("os", *c))
            };
            if let (Bound::Module(m), Some((module, missing))) = (bound, inside) {
                if m == "os" && !crate::habits::reads_name(tokens, i) {
                    return Err(LangError::ParseError {
                        line,
                        msg: format!(
                            "`{module}.{missing}` is not in Ahsare's library; `{module}` has: {}",
                            members(module)
                        ),
                    });
                }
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
    // `C = collections.Counter`: every `C(..)` is that kind, when the name is nothing else.
    let mut at = 0;
    while at + 3 < out.len() {
        let other = ident(out.get(at)).map(str::to_string);
        let kind = ident(out.get(at + 2)).filter(|k| KINDS.contains(k));
        if let (Some(other), Some(_), true) = (
            other,
            kind,
            starts_line(&out, at)
                && is(out.get(at + 1), &TokenKind::Eq)
                && is(out.get(at + 3), &TokenKind::Newline),
        ) {
            let calls = (0..out.len()).all(|k| {
                k == at
                    || ident(out.get(k)) != Some(other.as_str())
                    || is(out.get(k + 1), &TokenKind::LParen)
                        && !matches!(
                            out.get(k.wrapping_sub(1)).map(|t| &t.kind),
                            Some(TokenKind::Dot | TokenKind::Kw(Keyword::Fn))
                        )
                        && !matches!(ident(out.get(k.wrapping_sub(1))), Some("def" | "class"))
            });
            if calls {
                let kind = out[at + 2].kind.clone();
                for t in &mut out {
                    if matches!(&t.kind, TokenKind::Ident(w) if *w == other) {
                        t.kind = kind.clone();
                    }
                }
                let line = out[at].line;
                out.splice(at..at + 3, [name("pass", line)]);
            }
        }
        at += 1;
    }
    Some(out)
}

/// Reads the imports, `yield` and `with` of a program and adds what it uses of the library.
/// `None` when it has none of them.
pub(crate) fn splice(tokens: &[Token]) -> Result<Option<Vec<Token>>, LangError> {
    let plain = plain_words(tokens);
    let tokens = plain.as_deref().unwrap_or(tokens);
    let tried = suppressed(tokens);
    let plain = tried.or(plain.clone());
    let tokens = plain.as_deref().unwrap_or(tokens);
    let dressed = dress_classes(tokens)?.or_else(|| plain.clone());
    let read = splice_read(dressed.as_deref().unwrap_or(tokens))?;
    Ok(read.or(dressed))
}

/// `with suppress(KeyError):` is a `try` whose handler does nothing.
fn suppressed(tokens: &[Token]) -> Option<Vec<Token>> {
    if !tokens
        .iter()
        .any(|t| matches!(&t.kind, TokenKind::Ident(w) if w == "contextlib"))
    {
        return None;
    }
    let mut out = tokens.to_vec();
    let mut any = false;
    let mut from = 0;
    while let Some(at) =
        (from..out.len()).find(|&i| ident(out.get(i)) == Some("with") && starts_line(&out, i))
    {
        from = at + 1;
        let head = match (ident(out.get(at + 1)), ident(out.get(at + 3))) {
            (Some("suppress"), _) => at + 2,
            (Some("contextlib"), Some("suppress")) if is(out.get(at + 2), &TokenKind::Dot) => {
                at + 4
            }
            _ => continue,
        };
        let end = line_end(&out, at);
        if !is(out.get(head), &TokenKind::LParen)
            || !is(out.get(end.wrapping_sub(1)), &TokenKind::Colon)
            || !is(out.get(end + 1), &TokenKind::Indent)
        {
            continue;
        }
        let line = out[at].line;
        let kinds: Vec<Token> = out[head..end - 1].to_vec();
        let close = block_end(&out, at) + 1;
        let mut handler = vec![name("except", line)];
        handler.extend(kinds);
        handler.extend([
            tok(TokenKind::Colon, line),
            tok(TokenKind::Newline, line),
            tok(TokenKind::Indent, line),
            name("pass", line),
            tok(TokenKind::Newline, line),
            tok(TokenKind::Dedent, line),
        ]);
        out.splice(close.min(out.len())..close.min(out.len()), handler);
        out.splice(at..end, [name("try", line), tok(TokenKind::Colon, line)]);
        any = true;
    }
    any.then_some(out)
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
    // Where a handler names it, `sys.exit(n)` is an error that travels to it.
    let exits = |i: usize| {
        ident(tokens.get(i)) == Some("sys")
            && is(tokens.get(i + 1), &TokenKind::Dot)
            && ident(tokens.get(i + 2)) == Some("exit")
            && is(tokens.get(i + 3), &TokenKind::LParen)
    };
    if !(0..tokens.len()).any(|i| dots(i) || leaves(i) || kept && exits(i)) {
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
        if kept && (leaves(i) || exits(i)) {
            i += if leaves(i) { 2 } else { 3 };
            out.push(name("__py_leave", line));
            out.push(tok(TokenKind::LParen, line));
            let given = is(tokens.get(i), &TokenKind::LParen);
            if given {
                i += 1;
            }
            if !given || is(tokens.get(i), &TokenKind::RParen) {
                out.push(name("None", line));
            }
            if !given {
                out.push(tok(TokenKind::RParen, line));
            }
            continue;
        }
        if leaves(i) {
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
    // The library's own generators (`itertools.count`) come in with it.
    if yields || work.iter().any(|t| word(t, "yield")) {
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
/// that walks it, sums it or makes it a list; a function that prints between its values is
/// refused. One that never ends gives as many values as its caller asks for and is run again
/// for more (docs/DESIGN_V91.md): it may not change anything outside itself.
fn generators(tokens: &[Token]) -> Result<Option<Vec<Token>>, LangError> {
    const HELD: &str = "__py_yielded";
    let mut out = tokens.to_vec();
    let mut any = false;
    let endless_names = endless_generators(tokens);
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
        // A loop that never ends, in a function that changes nothing outside itself: the
        // function gives as many values as its caller asked for (`__py_genb`).
        let endless = ident(out.get(head + 1)).is_some_and(|f| endless_names.contains(f));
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
        if endless {
            body.extend([
                n(BUDGET, line),
                tok(TokenKind::Eq, line),
                n(crate::pyrt::GENB_FN, line),
                tok(TokenKind::LParen, line),
                tok(TokenKind::RParen, line),
                tok(TokenKind::Newline, line),
            ]);
        }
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
            if !endless && endless_loop(&out, k) {
                return Err(LangError::ParseError {
                    line: here,
                    msg: "This generator never ends and changes what is outside it: Ahsare runs a generator that never ends again for more values, which would change it again. Give it a limit (`while a < limit:`), or write the loop where the values are used".into(),
                });
            }
            if first && word == Some("yield") && endless {
                // Full once it holds what the caller asked for: `return` before the next.
                body.extend([
                    tok(TokenKind::Kw(Keyword::If), here),
                    n("len", here),
                    tok(TokenKind::LParen, here),
                    n(HELD, here),
                    tok(TokenKind::RParen, here),
                    tok(TokenKind::Ge, here),
                    n(BUDGET, here),
                    tok(TokenKind::Colon, here),
                    tok(TokenKind::Kw(Keyword::Return), here),
                    n(HELD, here),
                    tok(TokenKind::Newline, here),
                ]);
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
            // A bare `return`, also after `if done:` on the same line: what it yielded.
            let bare = matches!(
                out.get(k + 1).map(|t| &t.kind),
                Some(TokenKind::Newline | TokenKind::Semicolon)
            );
            if returns && (first || bare) {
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
    if !endless_names.is_empty() {
        out = endless_callers(out, &endless_names);
    }
    Ok(any.then_some(out))
}

/// The name a generator that never ends keeps the number of values asked of it under.
const BUDGET: &str = "__py_budget";

/// The generators that never end and change nothing outside themselves: a `while True:`
/// that nothing leaves, or a `for` over one of them (`enumerate` of one too) that nothing
/// leaves, worked out until no more are found.
fn endless_generators(tokens: &[Token]) -> HashSet<String> {
    // Every function with a `yield` of its own: its name and body.
    let mut gens: Vec<(String, usize, usize)> = Vec::new();
    for k in 0..tokens.len() {
        if ident(tokens.get(k)) != Some("def") || !starts_line(tokens, k) {
            continue;
        }
        let Some(f) = ident(tokens.get(k + 1)) else {
            continue;
        };
        let open = line_end(tokens, k) + 1;
        if !is(tokens.get(open), &TokenKind::Indent) {
            continue;
        }
        let close = block_end(tokens, k);
        let mut depth = 0usize;
        let mut own = false;
        let mut j = open + 1;
        while j < close {
            if ident(tokens.get(j)) == Some("def") && starts_line(tokens, j) {
                j = block_end(tokens, j);
                continue;
            }
            match tokens[j].kind {
                TokenKind::Indent => depth += 1,
                TokenKind::Dedent => depth = depth.saturating_sub(1),
                _ => {}
            }
            own |= ident(tokens.get(j)) == Some("yield") && starts_line(tokens, j);
            j += 1;
        }
        if own && replayable(&tokens[open + 1..close]) {
            gens.push((f.to_string(), open, close));
        }
    }
    let mut endless: HashSet<String> = HashSet::new();
    loop {
        let before = endless.len();
        for (f, open, close) in &gens {
            if !endless.contains(f)
                && (open + 1..*close).any(|k| endless_loop_with(tokens, k, &endless))
            {
                endless.insert(f.clone());
            }
        }
        if endless.len() == before {
            return endless;
        }
    }
}

/// Whether the line at `k` is a `while True:` (or `while 1:`) loop that nothing leaves.
fn endless_loop(tokens: &[Token], k: usize) -> bool {
    endless_loop_with(tokens, k, &HashSet::new())
}

/// [`endless_loop`], or a `for` over a call of a generator in `endless` (or `enumerate` of
/// one) that nothing leaves.
fn endless_loop_with(tokens: &[Token], k: usize, endless: &HashSet<String>) -> bool {
    let t = &tokens[k];
    let named = |at: usize| ident(tokens.get(at)).is_some_and(|w| endless.contains(w));
    let over = matches!(t.kind, TokenKind::Kw(Keyword::For))
        && starts_line(tokens, k)
        && (k + 1..line_end(tokens, k)).any(|j| {
            ident(tokens.get(j)) == Some("in")
                && (named(j + 1) || ident(tokens.get(j + 1)) == Some("enumerate") && named(j + 3))
        });
    let head = over
        || matches!(t.kind, TokenKind::Kw(Keyword::While))
            && (matches!(
                tokens.get(k + 1).map(|t| &t.kind),
                Some(TokenKind::Kw(Keyword::True) | TokenKind::Int(1))
            ) || ident(tokens.get(k + 1)) == Some("True"))
            && is(tokens.get(k + 2), &TokenKind::Colon);
    if !head {
        return false;
    }
    let end = block_end(tokens, k);
    !tokens[k..end].iter().any(|t| {
        matches!(&t.kind, TokenKind::Ident(w) if w == "break" || w == "return" || w == "raise")
            || matches!(t.kind, TokenKind::Kw(Keyword::Return))
    })
}

/// Whether running a generator's body again changes nothing a caller can see: it names no
/// `global`, `nonlocal` or `self`, opens nothing, and changes in place only what it made.
fn replayable(body: &[Token]) -> bool {
    const CHANGES: &[&str] = &[
        "append",
        "extend",
        "insert",
        "pop",
        "remove",
        "clear",
        "update",
        "add",
        "discard",
        "setdefault",
        "sort",
        "reverse",
        "popitem",
        "appendleft",
        "popleft",
        "write",
    ];
    let mut made: HashSet<&str> = HashSet::new();
    for (k, t) in body.iter().enumerate() {
        let Some(w) = ident(Some(t)) else {
            continue;
        };
        if matches!(
            w,
            "global" | "nonlocal" | "self" | "open" | "input" | "exec" | "eval"
        ) {
            return false;
        }
        // `name = ...` at the start of a line: a value of its own.
        if starts_line(body, k) && is(body.get(k + 1), &TokenKind::Eq) {
            made.insert(w);
        }
        // `name.change(...)` or `name[...] = ...` of a value it did not make.
        let changed = is(body.get(k + 1), &TokenKind::Dot)
            && ident(body.get(k + 2)).is_some_and(|m| CHANGES.contains(&m))
            && is(body.get(k + 3), &TokenKind::LParen)
            || starts_line(body, k) && is(body.get(k + 1), &TokenKind::LBracket) && {
                let end = line_end(body, k);
                body[k..end].iter().any(|t| {
                    matches!(
                        t.kind,
                        TokenKind::Eq | TokenKind::PlusEq | TokenKind::MinusEq
                    )
                })
            };
        if changed && !made.contains(w) {
            return false;
        }
    }
    true
}

/// The callers of generators that never end, rewritten to ask for as many values as they
/// use: `for x in g(..):` takes them in growing parts, running `g` again for more;
/// `islice(g(..), .., stop)` and `next(g(..))` ask for `stop` and one.
/// The library's step of a generator kept in a name (`pylib.py`).
const GEN_NEXT: &str = "__pl_gen_next";

/// `__pl_gen_next(name, default, has_default)`.
fn gen_next(held: Token, default: Option<Vec<Token>>, line: usize) -> Vec<Token> {
    let mut v = vec![
        name(GEN_NEXT, line),
        tok(TokenKind::LParen, line),
        held,
        tok(TokenKind::Comma, line),
    ];
    match default {
        Some(d) => {
            v.extend(d);
            v.extend([
                tok(TokenKind::Comma, line),
                tok(TokenKind::Kw(Keyword::True), line),
            ]);
        }
        None => v.extend([
            tok(TokenKind::LParen, line),
            tok(TokenKind::RParen, line),
            tok(TokenKind::Comma, line),
            tok(TokenKind::Kw(Keyword::False), line),
        ]),
    }
    v.push(tok(TokenKind::RParen, line));
    v
}

/// `lambda __py_a0=x, __py_a1=y: g(__py_a0, k=__py_a1)` for the call `g(x, k=y)`: the
/// arguments worked out once, where the generator is made, as Python binds them (a name of a
/// comprehension is not seen by a `lambda` run later). A call with `*` or `**` keeps
/// `lambda: g(..)`.
fn made_later(call: &[Token], line: usize) -> Vec<Token> {
    let plain = || {
        let mut v = vec![name("lambda", line), tok(TokenKind::Colon, line)];
        v.extend(call.iter().cloned());
        v
    };
    if call.len() < 3 || !is(call.get(1), &TokenKind::LParen) {
        return plain();
    }
    let mut args: Vec<&[Token]> = Vec::new();
    let mut from = 2;
    let mut depth = 0usize;
    for (j, t) in call.iter().enumerate().skip(2) {
        match t.kind {
            TokenKind::LParen | TokenKind::LBracket | TokenKind::LBrace => depth += 1,
            TokenKind::RParen | TokenKind::RBracket | TokenKind::RBrace if depth > 0 => depth -= 1,
            TokenKind::Comma | TokenKind::RParen if depth == 0 => {
                if j > from {
                    args.push(&call[from..j]);
                }
                from = j + 1;
            }
            _ => {}
        }
    }
    if args
        .iter()
        .any(|a| matches!(a[0].kind, TokenKind::Star | TokenKind::StarStar))
    {
        return plain();
    }
    let mut head = vec![name("lambda", line)];
    let mut body = vec![call[0].clone(), tok(TokenKind::LParen, line)];
    for (n, a) in args.iter().enumerate() {
        let hidden = name(&format!("__py_a{n}"), line);
        if n > 0 {
            head.push(tok(TokenKind::Comma, line));
            body.push(tok(TokenKind::Comma, line));
        }
        // `k=y` keeps its name in the call.
        let value = if ident(a.first()).is_some() && is(a.get(1), &TokenKind::Eq) {
            body.extend([a[0].clone(), tok(TokenKind::Eq, line)]);
            &a[2..]
        } else {
            &a[..]
        };
        head.extend([hidden.clone(), tok(TokenKind::Eq, line)]);
        head.extend(value.iter().cloned());
        body.push(hidden);
    }
    head.push(tok(TokenKind::Colon, line));
    body.push(tok(TokenKind::RParen, line));
    head.extend(body);
    head
}

/// `{"__py_gen": True, "make": lambda: g(..), "items": [], "at": 0, "budget": 0, "done":
/// False}`: a generator that never ends kept as a value, walked by `__pl_gen_next`.
fn held_map(call: &[Token], line: usize) -> Vec<Token> {
    let text = |s: &str, line: usize| tok(TokenKind::Str(vec![StrPart::Lit(s.to_string())]), line);
    let mut out = vec![tok(TokenKind::LBrace, line)];
    let fields: [(&str, Vec<Token>); 6] = [
        ("__py_gen", vec![tok(TokenKind::Kw(Keyword::True), line)]),
        ("make", made_later(call, line)),
        (
            "items",
            vec![
                tok(TokenKind::LBracket, line),
                tok(TokenKind::RBracket, line),
            ],
        ),
        ("at", vec![tok(TokenKind::Int(0), line)]),
        ("budget", vec![tok(TokenKind::Int(0), line)]),
        ("done", vec![tok(TokenKind::Kw(Keyword::False), line)]),
    ];
    for (n, (key, value)) in fields.into_iter().enumerate() {
        if n > 0 {
            out.push(tok(TokenKind::Comma, line));
        }
        out.extend([text(key, line), tok(TokenKind::Colon, line)]);
        out.extend(value);
    }
    out.push(tok(TokenKind::RBrace, line));
    out
}

/// Where the call at `at` (a name and its brackets) ends, on the same line.
fn call_close(tokens: &[Token], at: usize) -> Option<usize> {
    if !is(tokens.get(at + 1), &TokenKind::LParen) {
        return None;
    }
    let mut depth = 0usize;
    for (k, t) in tokens.iter().enumerate().skip(at + 1) {
        match t.kind {
            TokenKind::LParen | TokenKind::LBracket | TokenKind::LBrace => depth += 1,
            TokenKind::RParen | TokenKind::RBracket | TokenKind::RBrace => {
                depth -= 1;
                if depth == 0 {
                    return Some(k + 1);
                }
            }
            TokenKind::Newline | TokenKind::Eof => return None,
            _ => {}
        }
    }
    None
}

/// The library's test of a generator kept as a value (`pylib.py`).
const IS_GEN: &str = "__pl_is_gen";

/// The library's `next` of a value that may be a generator kept as a value (`pylib.py`).
const GEN_OR_NEXT: &str = "__pl_gen_or_next";

/// A generator that never ends handed to a function of the program (`take(primes(), 10)`),
/// where that function only walks the parameter with `for` loops it leaves (`break`,
/// `return`) and `next`: the call hands the generator kept as a value
/// ([`held_map`]), and each such loop reads `if __pl_is_gen(p):` a loop over a kept
/// generator (by a hidden name, which the caller's rewrite walks by `next`), `else:` the
/// loop as it was (docs/DESIGN_V165.md). The hidden names are given back.
fn endless_params(
    tokens: Vec<Token>,
    endless: &HashSet<String>,
) -> (Vec<Token>, HashSet<String>, bool) {
    let mut passed: HashSet<String> = HashSet::new();
    // Each plain function's name, its parameters, and the walks of each it can take.
    struct Walks {
        params: Vec<String>,
        // Parameter index → the `for` lines (token index) over it.
        fors: HashMap<usize, Vec<usize>>,
    }
    let mut fns: HashMap<String, Walks> = HashMap::new();
    let mut twice: HashSet<String> = HashSet::new();
    for k in 0..tokens.len() {
        if ident(tokens.get(k)) != Some("def") || !starts_line(&tokens, k) {
            continue;
        }
        let Some(f) = ident(tokens.get(k + 1)) else {
            continue;
        };
        if fns.contains_key(f) {
            twice.insert(f.to_string());
        }
        let Some(close) = call_close(&tokens, k + 1) else {
            continue;
        };
        // Plain names only, up to the first default.
        let mut params = Vec::new();
        let mut plain = true;
        let mut j = k + 3;
        while j < close - 1 {
            match (&tokens[j].kind, tokens.get(j + 1).map(|t| &t.kind)) {
                (TokenKind::Ident(p), Some(TokenKind::Comma | TokenKind::RParen)) => {
                    params.push(p.clone());
                    j += 2;
                }
                (TokenKind::Ident(_), Some(TokenKind::Eq)) => break,
                _ => {
                    plain = false;
                    break;
                }
            }
        }
        let open = line_end(&tokens, k) + 1;
        if !plain || !is(tokens.get(open), &TokenKind::Indent) {
            continue;
        }
        let end = block_end(&tokens, k);
        let body = &tokens[open..end];
        // A generator is left as it is.
        if body.iter().any(|t| ident(Some(t)) == Some("__py_yielded")) {
            continue;
        }
        let mut fors: HashMap<usize, Vec<usize>> = HashMap::new();
        for (n, p) in params.iter().enumerate() {
            let mut lines = Vec::new();
            let mut fit = true;
            let mut j = open + 1;
            while j < end && fit {
                if ident(tokens.get(j)) != Some(p.as_str()) {
                    j += 1;
                    continue;
                }
                // `for target in p:` with a block that leaves it and names `p` no more.
                let head = (open..j)
                    .rev()
                    .find(|&h| starts_line(&tokens, h))
                    .filter(|&h| {
                        matches!(tokens[h].kind, TokenKind::Kw(Keyword::For))
                            && ident(tokens.get(j - 1)) == Some("in")
                            && is(tokens.get(j + 1), &TokenKind::Colon)
                            && is(tokens.get(j + 2), &TokenKind::Newline)
                            && is(tokens.get(j + 3), &TokenKind::Indent)
                    });
                if let Some(h) = head {
                    let stop = block_end(&tokens, h);
                    let block = &tokens[j + 3..stop];
                    let leaves = block.iter().any(|t| {
                        matches!(&t.kind, TokenKind::Ident(w) if w == "break" || w == "return")
                            || matches!(t.kind, TokenKind::Kw(Keyword::Return))
                    });
                    let named = block.iter().any(|t| {
                        ident(Some(t)) == Some(p.as_str())
                            || ident(Some(t)) == Some("def")
                            || ident(Some(t)) == Some("lambda")
                    });
                    let with_else = matches!(
                        tokens.get(stop + 1).map(|t| &t.kind),
                        Some(TokenKind::Kw(Keyword::Else))
                    ) || matches!(
                        tokens.get(stop).map(|t| &t.kind),
                        Some(TokenKind::Kw(Keyword::Else))
                    );
                    if leaves && !named && !with_else {
                        lines.push(h);
                        j = stop;
                        continue;
                    }
                }
                // `next(p)` and `next(p, default)`.
                if ident(tokens.get(j.wrapping_sub(2))) == Some("next")
                    && is(tokens.get(j - 1), &TokenKind::LParen)
                    && matches!(
                        tokens.get(j + 1).map(|t| &t.kind),
                        Some(TokenKind::RParen | TokenKind::Comma)
                    )
                {
                    lines.push(j - 2);
                    j += 1;
                    continue;
                }
                fit = false;
            }
            if fit && !lines.is_empty() {
                fors.insert(n, lines);
            }
        }
        // A walk inside the block of another is copied with that block unchanged: such a
        // parameter is left as it is.
        let spans: Vec<(usize, usize)> = fors
            .values()
            .flatten()
            .filter(|&&h| matches!(tokens[h].kind, TokenKind::Kw(Keyword::For)))
            .map(|&h| (h, block_end(&tokens, h)))
            .collect();
        fors.retain(|_, lines| {
            !lines
                .iter()
                .any(|&l| spans.iter().any(|&(h, e)| l > h && l < e))
        });
        if !fors.is_empty() {
            fns.insert(f.to_string(), Walks { params, fors });
        }
    }
    for f in &twice {
        fns.remove(f);
    }
    if fns.is_empty() {
        return (tokens, passed, false);
    }
    // Names that hold such a generator: `name = g(..)` on a line of its own.
    let held: HashSet<String> = (0..tokens.len())
        .filter(|&k| {
            starts_line(&tokens, k)
                && is(tokens.get(k + 1), &TokenKind::Eq)
                && ident(tokens.get(k + 2)).is_some_and(|g| endless.contains(g))
                && call_close(&tokens, k + 2)
                    .is_some_and(|e| is(tokens.get(e), &TokenKind::Newline))
        })
        .filter_map(|k| ident(tokens.get(k)).map(str::to_string))
        .collect();
    // Calls that hand such a function a generator that never ends where it walks it: a
    // call of one, kept as a value here, or a name that holds one.
    let mut handed: HashMap<usize, Vec<(usize, usize)>> = HashMap::new(); // call → arg spans
    let mut used: HashMap<String, HashSet<usize>> = HashMap::new();
    for k in 0..tokens.len() {
        let Some(f) = ident(tokens.get(k)) else {
            continue;
        };
        let Some(w) = fns.get(f) else {
            continue;
        };
        if k > 0
            && (is(tokens.get(k - 1), &TokenKind::Dot) || ident(tokens.get(k - 1)) == Some("def"))
        {
            continue;
        }
        let Some(close) = call_close(&tokens, k) else {
            continue;
        };
        // The positional arguments, split at their top-level commas.
        let mut spans = Vec::new();
        let mut from = k + 2;
        let mut depth = 0usize;
        for (j, t) in tokens.iter().enumerate().take(close).skip(k + 2) {
            match t.kind {
                TokenKind::LParen | TokenKind::LBracket | TokenKind::LBrace => depth += 1,
                TokenKind::RParen | TokenKind::RBracket | TokenKind::RBrace if depth > 0 => {
                    depth -= 1
                }
                TokenKind::Comma | TokenKind::RParen if depth == 0 => {
                    spans.push((from, j));
                    from = j + 1;
                }
                _ => {}
            }
        }
        for (n, &(a, b)) in spans.iter().enumerate() {
            let endless_call = ident(tokens.get(a)).is_some_and(|g| endless.contains(g))
                && call_close(&tokens, a) == Some(b);
            let held_name = b == a + 1 && ident(tokens.get(a)).is_some_and(|h| held.contains(h));
            if (endless_call || held_name) && w.fors.contains_key(&n) && n < w.params.len() {
                if endless_call {
                    handed.entry(k).or_default().push((a, b));
                }
                used.entry(f.to_string()).or_default().insert(n);
            }
        }
    }
    if used.is_empty() {
        return (tokens, passed, false);
    }
    // The `for` lines to give two ways, by where they start.
    let mut twin: HashMap<usize, String> = HashMap::new();
    for (f, ns) in &used {
        let w = &fns[f];
        for n in ns {
            for &h in &w.fors[n] {
                twin.insert(h, w.params[*n].clone());
            }
        }
    }
    let mut out: Vec<Token> = Vec::with_capacity(tokens.len() + 64);
    let mut i = 0;
    let mut count = 0usize;
    let mut any = false;
    while i < tokens.len() {
        if let Some(spans) = handed.get(&i) {
            // The call up to its end, with each handed generator kept as a value.
            let close = call_close(&tokens, i).unwrap_or(i + 1);
            let mut j = i;
            for &(a, b) in spans {
                out.extend(tokens[j..a].iter().cloned());
                out.extend(held_map(&tokens[a..b], tokens[a].line));
                j = b;
            }
            out.extend(tokens[j..close].iter().cloned());
            i = close;
            continue;
        }
        if twin.contains_key(&i) && ident(tokens.get(i)) == Some("next") {
            // `__pl_gen_or_next(p, default, has_default)`.
            let line = tokens[i].line;
            let all = call_close(&tokens, i).unwrap_or(i + 1);
            let default =
                is(tokens.get(i + 3), &TokenKind::Comma).then(|| tokens[i + 4..all - 1].to_vec());
            let mut call = gen_next(tokens[i + 2].clone(), default, line);
            call[0] = name(GEN_OR_NEXT, line);
            out.extend(call);
            any = true;
            i = all;
            continue;
        }
        if let Some(p) = twin.get(&i) {
            let line = tokens[i].line;
            let stop = block_end(&tokens, i);
            let in_at = (i + 1..stop)
                .find(|&k| {
                    ident(tokens.get(k)) == Some("in") && ident(tokens.get(k + 1)) == Some(p)
                })
                .unwrap_or(i + 1);
            count += 1;
            any = true;
            let hidden = format!("__py_gp{count}");
            passed.insert(hidden.clone());
            let nl = || tok(TokenKind::Newline, line);
            // `if __pl_is_gen(p):`
            out.extend([
                tok(TokenKind::Kw(Keyword::If), line),
                name(IS_GEN, line),
                tok(TokenKind::LParen, line),
                name(p, line),
                tok(TokenKind::RParen, line),
                tok(TokenKind::Colon, line),
                nl(),
                tok(TokenKind::Indent, line),
                name(&hidden, line),
                tok(TokenKind::Eq, line),
                name(p, line),
                nl(),
            ]);
            // The `for` over the hidden name, then the block with its own end.
            out.extend(tokens[i..=in_at].iter().cloned());
            out.push(name(&hidden, line));
            out.extend(tokens[in_at + 2..=stop].iter().cloned());
            out.extend([
                tok(TokenKind::Dedent, line),
                tok(TokenKind::Kw(Keyword::Else), line),
                tok(TokenKind::Colon, line),
                nl(),
                tok(TokenKind::Indent, line),
            ]);
            out.extend(tokens[i..=stop].iter().cloned());
            out.push(tok(TokenKind::Dedent, line));
            i = stop + 1;
            continue;
        }
        out.push(tokens[i].clone());
        i += 1;
    }
    (out, passed, any)
}

fn endless_callers(tokens: Vec<Token>, endless: &HashSet<String>) -> Vec<Token> {
    let (tokens, passed, gave) = endless_params(tokens, endless);
    let is_endless = |t: Option<&Token>| ident(t).is_some_and(|w| endless.contains(w));
    // Where the call at `at` (a name and its brackets) ends.
    let call_end = |tokens: &[Token], at: usize| -> Option<usize> {
        if !is(tokens.get(at + 1), &TokenKind::LParen) {
            return None;
        }
        let mut depth = 0usize;
        for (k, t) in tokens.iter().enumerate().skip(at + 1) {
            match t.kind {
                TokenKind::LParen | TokenKind::LBracket | TokenKind::LBrace => depth += 1,
                TokenKind::RParen | TokenKind::RBracket | TokenKind::RBrace => {
                    depth -= 1;
                    if depth == 0 {
                        return Some(k + 1);
                    }
                }
                TokenKind::Newline | TokenKind::Eof => return None,
                _ => {}
            }
        }
        None
    };
    // `[__py_setgenb(budget), g(..)][1]`: the call, with what it is asked for set first.
    let asked = |budget: Vec<Token>, call: &[Token], line: usize| -> Vec<Token> {
        let mut v = vec![
            tok(TokenKind::LBracket, line),
            name(crate::pyrt::SETGENB_FN, line),
            tok(TokenKind::LParen, line),
        ];
        v.extend(budget);
        v.extend([tok(TokenKind::RParen, line), tok(TokenKind::Comma, line)]);
        v.extend(call.iter().cloned());
        v.extend([
            tok(TokenKind::RBracket, line),
            tok(TokenKind::LBracket, line),
            tok(TokenKind::Int(1), line),
            tok(TokenKind::RBracket, line),
        ]);
        v
    };
    // `name = g(..)` on a line of its own: the name holds the generator, walked by `next`.
    let held: HashSet<String> = (0..tokens.len())
        .filter(|&k| {
            starts_line(&tokens, k)
                && ident(tokens.get(k)).is_some()
                && is(tokens.get(k + 1), &TokenKind::Eq)
                && is_endless(tokens.get(k + 2))
                && call_end(&tokens, k + 2).is_some_and(|e| is(tokens.get(e), &TokenKind::Newline))
        })
        .filter_map(|k| ident(tokens.get(k)).map(str::to_string))
        .chain(passed.iter().cloned())
        .collect();
    let is_held = |t: Option<&Token>| ident(t).is_some_and(|w| held.contains(w));
    let mut out: Vec<Token> = Vec::with_capacity(tokens.len() + 64);
    let mut count = 0usize;
    let mut i = 0;
    while i < tokens.len() {
        let t = &tokens[i];
        let line = t.line;
        // `name = g(..)`: `name = {"__py_gen": True, "make": lambda: g(..), ...}`, what
        // `next(name)` takes its values from, asking `g` again for more (`__py_next`).
        if starts_line(&tokens, i)
            && is_held(Some(t))
            && is(tokens.get(i + 1), &TokenKind::Eq)
            && is_endless(tokens.get(i + 2))
        {
            if let Some(e) =
                call_end(&tokens, i + 2).filter(|&e| is(tokens.get(e), &TokenKind::Newline))
            {
                out.extend([t.clone(), tok(TokenKind::Eq, line)]);
                out.extend(held_map(&tokens[i + 2..e], line));
                i = e;
                continue;
            }
        }
        // `for target in name:` over such a name: its values one by one, by `next`.
        if matches!(t.kind, TokenKind::Kw(Keyword::For)) && starts_line(&tokens, i) {
            let in_at = (i + 1..line_end(&tokens, i)).find(|&k| ident(tokens.get(k)) == Some("in"));
            if let Some(in_at) = in_at.filter(|&k| {
                is_held(tokens.get(k + 1))
                    && is(tokens.get(k + 2), &TokenKind::Colon)
                    && is(tokens.get(k + 3), &TokenKind::Newline)
                    && is(tokens.get(k + 4), &TokenKind::Indent)
            }) {
                count += 1;
                let (got, end_mark) = (format!("__py_g{count}_got"), format!("__py_g{count}_end"));
                let nl = || tok(TokenKind::Newline, line);
                out.extend([
                    name(&end_mark, line),
                    tok(TokenKind::Eq, line),
                    tok(TokenKind::LBracket, line),
                    tok(TokenKind::RBracket, line),
                    nl(),
                    tok(TokenKind::Kw(Keyword::While), line),
                    tok(TokenKind::Kw(Keyword::True), line),
                    tok(TokenKind::Colon, line),
                    nl(),
                    tok(TokenKind::Indent, line),
                    name(&got, line),
                    tok(TokenKind::Eq, line),
                    name(GEN_NEXT, line),
                    tok(TokenKind::LParen, line),
                    tokens[in_at + 1].clone(),
                    tok(TokenKind::Comma, line),
                    name(&end_mark, line),
                    tok(TokenKind::Comma, line),
                    tok(TokenKind::Kw(Keyword::True), line),
                    tok(TokenKind::RParen, line),
                    nl(),
                    tok(TokenKind::Kw(Keyword::If), line),
                    name(&got, line),
                    name("is", line),
                    name(&end_mark, line),
                    tok(TokenKind::Colon, line),
                    name("break", line),
                    nl(),
                ]);
                out.extend(tokens[i + 1..in_at].iter().cloned());
                out.extend([tok(TokenKind::Eq, line), name(&got, line), nl()]);
                // The block as it was, without its own `Indent`: it stands in the `while`.
                i = in_at + 5;
                continue;
            }
        }
        // `next(name)` and `next(name, default)` of such a name.
        if ident(Some(t)) == Some("next")
            && is(tokens.get(i + 1), &TokenKind::LParen)
            && is_held(tokens.get(i + 2))
        {
            if let Some(all) = call_end(&tokens, i) {
                let default = is(tokens.get(i + 3), &TokenKind::Comma)
                    .then(|| tokens[i + 4..all - 1].to_vec());
                if is(tokens.get(i + 3), &TokenKind::RParen) || default.is_some() {
                    out.extend(gen_next(tokens[i + 2].clone(), default, line));
                    i = all;
                    continue;
                }
            }
        }
        // `islice(name, stop)` and `islice(name, start, stop)` of such a name.
        if matches!(ident(Some(t)), Some("islice" | "__pl_itertools_islice"))
            && is(tokens.get(i + 1), &TokenKind::LParen)
            && is_held(tokens.get(i + 2))
            && is(tokens.get(i + 3), &TokenKind::Comma)
        {
            if let Some(all) = call_end(&tokens, i) {
                let rest = &tokens[i + 4..all - 1];
                let comma = rest.iter().position(|t| matches!(t.kind, TokenKind::Comma));
                let (start, stop) = match comma {
                    Some(c) => (rest[..c].to_vec(), rest[c + 1..].to_vec()),
                    None => (Vec::new(), rest.to_vec()),
                };
                if !stop.is_empty() && !stop.iter().any(|t| matches!(t.kind, TokenKind::Comma)) {
                    // `[next(name) for __py_k in range(stop)][start:]`
                    out.extend([tok(TokenKind::LBracket, line)]);
                    out.extend(gen_next(tokens[i + 2].clone(), None, line));
                    out.extend([
                        tok(TokenKind::Kw(Keyword::For), line),
                        name("__py_k", line),
                        name("in", line),
                        name("range", line),
                        tok(TokenKind::LParen, line),
                    ]);
                    out.extend(stop);
                    out.extend([tok(TokenKind::RParen, line), tok(TokenKind::RBracket, line)]);
                    if !start.is_empty() {
                        out.push(tok(TokenKind::LBracket, line));
                        out.extend(start);
                        out.extend([tok(TokenKind::Colon, line), tok(TokenKind::RBracket, line)]);
                    }
                    i = all;
                    continue;
                }
            }
        }
        // `islice(g(..), stop)`, `islice(g(..), start, stop[, step])`.
        let slicer = matches!(ident(Some(t)), Some("islice" | "__pl_itertools_islice"));
        if slicer && is(tokens.get(i + 1), &TokenKind::LParen) && is_endless(tokens.get(i + 2)) {
            if let (Some(gend), Some(all)) = (call_end(&tokens, i + 2), call_end(&tokens, i)) {
                // The arguments after the generator, split at their top-level commas.
                let mut args: Vec<Vec<Token>> = Vec::new();
                let mut depth = 0usize;
                for t in &tokens[gend..all - 1] {
                    match t.kind {
                        TokenKind::Comma if depth == 0 => {
                            args.push(Vec::new());
                            continue;
                        }
                        TokenKind::LParen | TokenKind::LBracket | TokenKind::LBrace => depth += 1,
                        TokenKind::RParen | TokenKind::RBracket | TokenKind::RBrace => depth -= 1,
                        _ => {}
                    }
                    if let Some(last) = args.last_mut() {
                        last.push(t.clone());
                    }
                }
                let stop = match args.len() {
                    1 => Some(args[0].clone()),
                    2 | 3 => Some(args[1].clone()),
                    _ => None,
                };
                if let Some(stop) =
                    stop.filter(|s| !s.is_empty() && ident(s.first()) != Some("None"))
                {
                    out.extend(tokens[i..i + 2].iter().cloned());
                    let mut budget = vec![tok(TokenKind::LParen, line)];
                    budget.extend(stop);
                    budget.push(tok(TokenKind::RParen, line));
                    out.extend(asked(budget, &tokens[i + 2..gend], line));
                    out.extend(tokens[gend..all].iter().cloned());
                    i = all;
                    continue;
                }
            }
        }
        // `zip(xs, g(..))`: as many values as the other lists have, when they are plain
        // names, texts, lists or `range(..)` and `len(..)` of them, worked out twice.
        if ident(Some(t)) == Some("zip") && is(tokens.get(i + 1), &TokenKind::LParen) {
            if let Some(all) = call_end(&tokens, i) {
                let mut args: Vec<(usize, usize)> = Vec::new();
                let mut depth = 0usize;
                let mut from = i + 2;
                for (k, arg) in tokens.iter().enumerate().take(all - 1).skip(i + 2) {
                    match arg.kind {
                        TokenKind::Comma if depth == 0 => {
                            args.push((from, k));
                            from = k + 1;
                        }
                        TokenKind::LParen | TokenKind::LBracket | TokenKind::LBrace => depth += 1,
                        TokenKind::RParen | TokenKind::RBracket | TokenKind::RBrace => depth -= 1,
                        _ => {}
                    }
                }
                args.push((from, all - 1));
                let endless_arg = |&(a, b): &(usize, usize)| {
                    is_endless(tokens.get(a)) && call_end(&tokens, a) == Some(b)
                };
                let plain = |&(a, b): &(usize, usize)| {
                    let part = &tokens[a..b];
                    part.iter().all(|t| match &t.kind {
                        TokenKind::Ident(w) => !endless.contains(w),
                        TokenKind::Int(_) | TokenKind::Str(_) | TokenKind::Comma => true,
                        TokenKind::LParen | TokenKind::RParen => true,
                        TokenKind::LBracket | TokenKind::RBracket => true,
                        TokenKind::Plus | TokenKind::Minus | TokenKind::Dot => true,
                        TokenKind::Colon => true,
                        _ => false,
                    }) && !part.windows(2).any(|w| {
                        ident(Some(&w[0])).is_some_and(|n| !matches!(n, "range" | "len"))
                            && is(Some(&w[1]), &TokenKind::LParen)
                    })
                };
                let gens = args.iter().filter(|a| endless_arg(a)).count();
                let others: Vec<&(usize, usize)> =
                    args.iter().filter(|a| !endless_arg(a)).collect();
                if gens >= 1 && !others.is_empty() && others.iter().all(|a| plain(a)) {
                    // `len(a)`, or `min(len(a), len(b))` of the others.
                    let mut budget = Vec::new();
                    if others.len() > 1 {
                        budget.extend([name("min", line), tok(TokenKind::LParen, line)]);
                    }
                    for (n, (a, b)) in others.iter().enumerate() {
                        if n > 0 {
                            budget.push(tok(TokenKind::Comma, line));
                        }
                        budget.extend([name("len", line), tok(TokenKind::LParen, line)]);
                        budget.extend(tokens[*a..*b].iter().cloned());
                        budget.push(tok(TokenKind::RParen, line));
                    }
                    if others.len() > 1 {
                        budget.push(tok(TokenKind::RParen, line));
                    }
                    out.extend([name("zip", line), tok(TokenKind::LParen, line)]);
                    for (n, arg) in args.iter().enumerate() {
                        if n > 0 {
                            out.push(tok(TokenKind::Comma, line));
                        }
                        if endless_arg(arg) {
                            out.extend(asked(budget.clone(), &tokens[arg.0..arg.1], line));
                        } else {
                            out.extend(tokens[arg.0..arg.1].iter().cloned());
                        }
                    }
                    out.push(tok(TokenKind::RParen, line));
                    i = all;
                    continue;
                }
            }
        }
        // `next(g(..))`: its first value.
        if ident(Some(t)) == Some("next")
            && is(tokens.get(i + 1), &TokenKind::LParen)
            && is_endless(tokens.get(i + 2))
        {
            if let Some(gend) = call_end(&tokens, i + 2) {
                if is(tokens.get(gend), &TokenKind::RParen) {
                    out.extend(asked(
                        vec![tok(TokenKind::Int(1), line)],
                        &tokens[i + 2..gend],
                        line,
                    ));
                    out.extend([
                        tok(TokenKind::LBracket, line),
                        tok(TokenKind::Int(0), line),
                        tok(TokenKind::RBracket, line),
                    ]);
                    i = gend + 1;
                    continue;
                }
            }
        }
        // `for target in g(..):` and its block.
        if matches!(t.kind, TokenKind::Kw(Keyword::For)) && starts_line(&tokens, i) {
            let in_at = (i + 1..line_end(&tokens, i)).find(|&k| ident(tokens.get(k)) == Some("in"));
            // `g(..)`, or `enumerate(g(..))` and `enumerate(g(..), start)`: where the call
            // starts and ends, the `:` of the line, and the start of the count.
            let walked = in_at.and_then(|k| {
                if is_endless(tokens.get(k + 1)) {
                    let gend = call_end(&tokens, k + 1)?;
                    return Some((k + 1, gend, gend, None));
                }
                if ident(tokens.get(k + 1)) == Some("enumerate")
                    && is(tokens.get(k + 2), &TokenKind::LParen)
                    && is_endless(tokens.get(k + 3))
                {
                    let gend = call_end(&tokens, k + 3)?;
                    let eend = call_end(&tokens, k + 1)?;
                    let from: Vec<Token> = if is(tokens.get(gend), &TokenKind::Comma) {
                        tokens[gend + 1..eend - 1].to_vec()
                    } else {
                        Vec::new()
                    };
                    return Some((k + 3, gend, eend, Some(from)));
                }
                None
            });
            if let (Some(in_at), Some((gstart, gend, colon, counted))) = (in_at, walked) {
                if is(tokens.get(colon), &TokenKind::Colon)
                    && is(tokens.get(colon + 1), &TokenKind::Newline)
                    && is(tokens.get(colon + 2), &TokenKind::Indent)
                {
                    count += 1;
                    let v = |what: &str| format!("__py_g{count}_{what}");
                    let (at, budget, stop, part) = (v("at"), v("budget"), v("stop"), v("part"));
                    let nl = || tok(TokenKind::Newline, line);
                    let set = |var: &str, value: Vec<Token>| {
                        let mut s = vec![name(var, line), tok(TokenKind::Eq, line)];
                        s.extend(value);
                        s.push(tok(TokenKind::Newline, line));
                        s
                    };
                    out.extend(set(&at, vec![tok(TokenKind::Int(0), line)]));
                    out.extend(set(&budget, vec![tok(TokenKind::Int(16), line)]));
                    out.extend(set(&stop, vec![tok(TokenKind::Kw(Keyword::False), line)]));
                    out.extend([
                        tok(TokenKind::Kw(Keyword::While), line),
                        tok(TokenKind::Kw(Keyword::Not), line),
                        name(&stop, line),
                        tok(TokenKind::Colon, line),
                        nl(),
                        tok(TokenKind::Indent, line),
                    ]);
                    let call = vec![name(&budget, line)];
                    out.extend(set(&part, asked(call, &tokens[gstart..gend], line)));
                    out.extend(set(
                        &stop,
                        vec![
                            name("len", line),
                            tok(TokenKind::LParen, line),
                            name(&part, line),
                            tok(TokenKind::RParen, line),
                            tok(TokenKind::Lt, line),
                            name(&budget, line),
                        ],
                    ));
                    out.extend(set(
                        &budget,
                        vec![
                            name(&budget, line),
                            tok(TokenKind::Star, line),
                            tok(TokenKind::Int(2), line),
                        ],
                    ));
                    // `for target in part[at:]:`, or `in enumerate(part[at:], first):` with
                    // the count of the first value worked out before the loop.
                    let first = v("first");
                    if let Some(from) = &counted {
                        let mut start = vec![name(&at, line)];
                        if !from.is_empty() {
                            start
                                .extend([tok(TokenKind::Plus, line), tok(TokenKind::LParen, line)]);
                            start.extend(from.iter().cloned());
                            start.push(tok(TokenKind::RParen, line));
                        }
                        out.extend(set(&first, start));
                    }
                    out.extend(tokens[i..=in_at].iter().cloned());
                    let rest = [
                        name(&part, line),
                        tok(TokenKind::LBracket, line),
                        name(&at, line),
                        tok(TokenKind::Colon, line),
                        tok(TokenKind::RBracket, line),
                    ];
                    match &counted {
                        None => out.extend(rest),
                        Some(_) => {
                            out.extend([name("enumerate", line), tok(TokenKind::LParen, line)]);
                            out.extend(rest);
                            out.extend([tok(TokenKind::Comma, line), name(&first, line)]);
                            out.push(tok(TokenKind::RParen, line));
                        }
                    }
                    out.extend([
                        tok(TokenKind::Colon, line),
                        nl(),
                        tok(TokenKind::Indent, line),
                        name(&at, line),
                        tok(TokenKind::PlusEq, line),
                        tok(TokenKind::Int(1), line),
                        nl(),
                    ]);
                    // The block, its own `break`s also ending the parts.
                    let end = block_end(&tokens, i);
                    let mut k = colon + 3;
                    while k < end {
                        let b = &tokens[k];
                        let inner = starts_line(&tokens, k)
                            && matches!(b.kind, TokenKind::Kw(Keyword::For | Keyword::While));
                        if inner {
                            let e = block_end(&tokens, k).min(end);
                            out.extend(tokens[k..e].iter().cloned());
                            k = e;
                            continue;
                        }
                        if matches!(&b.kind, TokenKind::Ident(w) if w == "break") {
                            out.extend([
                                name(&stop, b.line),
                                tok(TokenKind::Eq, b.line),
                                tok(TokenKind::Kw(Keyword::True), b.line),
                                tok(TokenKind::Semicolon, b.line),
                            ]);
                        }
                        out.push(b.clone());
                        k += 1;
                    }
                    // The block's own end closes the `for`; one more closes the `while`.
                    out.push(tok(TokenKind::Dedent, line));
                    i = end;
                    continue;
                }
            }
        }
        out.push(t.clone());
        i += 1;
    }
    if !held.is_empty() || gave {
        // The library's step of a kept generator, before the end of the file.
        let mut wanted = BTreeSet::from([GEN_NEXT.to_string()]);
        if gave {
            wanted.insert(IS_GEN.to_string());
            wanted.insert(GEN_OR_NEXT.to_string());
        }
        if let Ok(piece) = library(wanted) {
            let end = out
                .iter()
                .rposition(|t| matches!(t.kind, TokenKind::Eof))
                .unwrap_or(out.len());
            let tail = out.split_off(end);
            if out
                .last()
                .is_some_and(|t| !matches!(t.kind, TokenKind::Newline | TokenKind::Dedent))
            {
                out.push(tok(TokenKind::Newline, 0));
            }
            out.extend(piece);
            out.extend(tail);
        }
    }
    out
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
