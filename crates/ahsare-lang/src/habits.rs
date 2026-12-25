//! Spellings from other languages that mean what Ahsare already has (docs/DESIGN_V21.md).
//!
//! A model that writes Ahsare has written far more Python. Until this round a habit of that
//! kind (`def`, `True`, `f"{x}"`, `x is None`, `except ValueError as e:`, `import math`) was
//! answered with an error and a hint that names the Ahsare spelling, which costs a round of
//! running, reading and writing again. Now the spelling is taken and given the meaning the
//! hint named.
//!
//! The rule that keeps every existing program as it is: a spelling is only taken where the
//! program was an error before. `def name(` at the start of a line, a name followed by a
//! string, `x is y` were syntax errors; `True`, `None`, `range`, `__name__` are taken only
//! in a program that binds no such name, where they were unknown symbols.
//!
//! This file works on tokens, before the parser: [`normalize`] rewrites them, and
//! [`join_triple_quotes`] runs before the lexer. What needs the syntax tree (default and
//! named arguments, `lambda`, `match`) is in the parser and in `habit_calls.rs`.

use crate::lexer::{Keyword, StrPart, Token, TokenKind};
use std::collections::HashSet;

/// The token the lexer writes for `//` when it is a floor division.
pub(crate) const FLOOR_DIV: &str = "//";
/// The token the lexer writes for the `|` between the alternatives of a `case`.
pub(crate) const CASE_OR: &str = "|";

/// The tokens of `a is b` and `a is not b` between two objects.
pub(crate) const IS_MARK: &str = "__is";
pub(crate) const IS_NOT_MARK: &str = "__is_not";

/// Whether the text after a `//` that follows a value reads as the rest of an expression:
/// names, numbers, operators and brackets, with no two words side by side (a comment is
/// prose) and nothing an expression cannot hold. [`normalize`] then looks at the names.
pub(crate) fn reads_as_expression(rest: &str) -> bool {
    if rest.is_empty() {
        return false;
    }
    let mut last_was_word = false;
    let mut gap = false;
    // Brackets the tail opens must close in it (it may close ones opened before it): a
    // comment with an open bracket would swallow the lines after it.
    let mut open = 0i32;
    let mut chars = rest.chars().peekable();
    // `x //= 2`: the assignment form.
    let mut any = false;
    if chars.peek() == Some(&'=') {
        chars.next();
        any = true;
    }
    // Whether the character before this one is a digit.
    let mut after_digit = false;
    while let Some(c) = chars.next() {
        if c == ' ' {
            gap = true;
            after_digit = false;
            continue;
        }
        if c.is_ascii_alphanumeric() || c == '_' {
            let mut last = c;
            let mut word = String::from(c);
            while let Some(n) = chars.peek().copied() {
                if !(n.is_ascii_alphanumeric() || n == '_') {
                    break;
                }
                last = n;
                word.push(n);
                chars.next();
            }
            // `[v // 3 for v in vals]`, `n // 2 if odd else n`: a word that joins two
            // parts of an expression stands where an operator does.
            if gap
                && last_was_word
                && matches!(word.as_str(), "for" | "in" | "if" | "else" | "and" | "or")
            {
                last_was_word = false;
                after_digit = false;
                continue;
            }
            if last_was_word && gap {
                return false;
            }
            // A name, or a number in a tail that has a `-` set off by spaces (`2 - 1`).
            any |= !c.is_ascii_digit();
            last_was_word = true;
            after_digit = last.is_ascii_digit();
        } else if c == '"' || c == '\'' {
            // A text is an operand like a name (`two(m // 60) + ":" + two(m % 60)`); it
            // does not by itself make the tail an expression.
            if last_was_word && gap {
                return false;
            }
            let mut closed = false;
            while let Some(n) = chars.next() {
                if n == '\\' && c == '"' {
                    chars.next();
                } else if n == c {
                    closed = true;
                    break;
                }
            }
            if !closed {
                return false;
            }
            last_was_word = true;
            after_digit = false;
        } else if "()[].,+-*/%<>=!:".contains(c) {
            // `2024-01-01` after a value is a date in a comment, not a subtraction.
            if c == '-' && after_digit && chars.peek().is_some_and(char::is_ascii_digit) {
                return false;
            }
            any |= c == '-' && gap;
            match c {
                '(' | '[' => open += 1,
                ')' | ']' => open = (open - 1).max(0),
                _ => {}
            }
            last_was_word = false;
            after_digit = false;
        } else {
            return false;
        }
        gap = false;
    }
    any && open == 0
}

/// The lines of `source` on which a `//` is read as a floor division.
pub(crate) fn floor_division_lines(source: &str) -> HashSet<usize> {
    let Ok(tokens) = crate::lexer::lex_plain(source) else {
        return HashSet::new();
    };
    normalize(&tokens, false)
        .iter()
        .filter(|t| is_word(Some(t), FLOOR_DIV))
        .map(|t| t.line)
        .collect()
}

/// `src` with every triple-quoted string written as an ordinary string on one line, or
/// `None` when it has none. The lines such a string spanned are left empty, so every later
/// line keeps its number.
pub(crate) fn join_triple_quotes(src: &str) -> Option<String> {
    if !src.contains("\"\"\"") && !src.contains("'''") {
        return None;
    }
    let chars: Vec<char> = src.chars().collect();
    let mut out = String::with_capacity(src.len() + 16);
    let mut i = 0;
    let mut changed = false;
    let mut depth = 0usize;
    let triple = |at: usize, q: char| chars[at..].starts_with(&[q, q, q]);
    while i < chars.len() {
        let c = chars[i];
        match c {
            '#' => {
                while i < chars.len() && chars[i] != '\n' {
                    out.push(chars[i]);
                    i += 1;
                }
            }
            '"' | '\'' if triple(i, c) => {
                let Some(len) = chars[i + 3..].windows(3).position(|w| w == [c, c, c]) else {
                    // Unterminated: the lexer reports it.
                    return None;
                };
                let body = &chars[i + 3..i + 3 + len];
                // Alone on its line and outside brackets it is a description (or a
                // comment written as text): nothing to run, where a one-line text alone
                // on a line would be printed.
                let before = out.rsplit('\n').next().unwrap_or("");
                let after: String = chars[i + 3 + len + 3..]
                    .iter()
                    .take_while(|c| **c != '\n')
                    .collect();
                let after = after.trim();
                if depth == 0
                    && before.chars().all(|c| c == ' ' || c == '\t')
                    && (after.is_empty() || after.starts_with('#'))
                {
                    out.push_str("pass");
                    i += 3 + len + 3;
                    while i < chars.len() && chars[i] != '\n' {
                        out.push(chars[i]);
                        i += 1;
                    }
                    for _ in 0..body.iter().filter(|c| **c == '\n').count() {
                        out.push('\n');
                    }
                    changed = true;
                    continue;
                }
                let prefixed = out.ends_with(['f', 'F'])
                    && !out[..out.len() - 1].ends_with(|p: char| p.is_alphanumeric() || p == '_');
                out.push('"');
                let mut k = 0;
                let mut lines = 0;
                while k < body.len() {
                    match body[k] {
                        '\n' => {
                            out.push_str("\\n");
                            lines += 1;
                        }
                        '\r' => {}
                        '"' => out.push_str("\\\""),
                        '{' | '}' if !prefixed => {
                            out.push('\\');
                            out.push(body[k]);
                        }
                        '\\' => {
                            let known = matches!(
                                body.get(k + 1),
                                Some('n' | 't' | 'r' | '\\' | '"' | '\'' | '{' | '}')
                            );
                            if known {
                                out.push('\\');
                                out.push(body[k + 1]);
                                k += 1;
                            } else {
                                out.push_str("\\\\");
                            }
                        }
                        other => out.push(other),
                    }
                    k += 1;
                }
                out.push('"');
                i += 3 + len + 3;
                // The rest of the closing line stays on the opening line; the lines the
                // string took are given back as empty ones after it.
                while i < chars.len() && chars[i] != '\n' {
                    out.push(chars[i]);
                    i += 1;
                }
                for _ in 0..lines {
                    out.push('\n');
                }
                changed = true;
            }
            '"' => {
                out.push(c);
                i += 1;
                while i < chars.len() && chars[i] != '"' && chars[i] != '\n' {
                    if chars[i] == '\\' && i + 1 < chars.len() {
                        out.push(chars[i]);
                        i += 1;
                    }
                    out.push(chars[i]);
                    i += 1;
                }
                if i < chars.len() && chars[i] == '"' {
                    out.push('"');
                    i += 1;
                }
            }
            '\'' => {
                out.push(c);
                i += 1;
                while i < chars.len() && chars[i] != '\'' && chars[i] != '\n' {
                    out.push(chars[i]);
                    i += 1;
                }
                if i < chars.len() && chars[i] == '\'' {
                    out.push('\'');
                    i += 1;
                }
            }
            _ => {
                match c {
                    '(' | '[' | '{' => depth += 1,
                    ')' | ']' | '}' => depth = depth.saturating_sub(1),
                    _ => {}
                }
                out.push(c);
                i += 1;
            }
        }
    }
    changed.then_some(out)
}

/// The lines of the program as written on which a function is declared with `def`.
/// The names Python's `global` lines ask for, in a program that has no name `global` of its
/// own. [`normalize_with`] takes those lines out (a function then sets the script's name).
pub(crate) fn global_names(tokens: &[Token]) -> Vec<String> {
    if !tokens.iter().any(|t| is_word(Some(t), "global")) || bound_names(tokens).contains("global")
    {
        return Vec::new();
    }
    let mut out: Vec<String> = Vec::new();
    for (i, t) in tokens.iter().enumerate() {
        if is_word(Some(t), "global") && starts_line(tokens, i) {
            for k in i + 1..line_end(tokens, i) {
                if let Some(name) = ident(tokens.get(k)) {
                    if !out.iter().any(|n| n == name) {
                        out.push(name.to_string());
                    }
                }
            }
        }
    }
    out
}

pub(crate) fn def_lines(tokens: &[Token]) -> Vec<usize> {
    let mut lines = Vec::new();
    for (i, t) in tokens.iter().enumerate() {
        if is_word(Some(t), "def")
            && starts_line(tokens, i)
            && ident(tokens.get(i + 1)).is_some()
            && is(tokens.get(i + 2), &TokenKind::LParen)
        {
            lines.push(t.line);
        }
    }
    lines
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

fn is_word(t: Option<&Token>, word: &str) -> bool {
    ident(t) == Some(word)
}

fn starts_line(tokens: &[Token], at: usize) -> bool {
    at == 0
        || matches!(
            tokens[at - 1].kind,
            TokenKind::Newline | TokenKind::Indent | TokenKind::Dedent | TokenKind::Semicolon
        )
}

/// The index of the token that closes the bracket opened at `open`.
fn closing(tokens: &[Token], open: usize) -> Option<usize> {
    let mut depth = 0usize;
    for (i, t) in tokens.iter().enumerate().skip(open) {
        match t.kind {
            TokenKind::LParen | TokenKind::LBracket | TokenKind::LBrace => depth += 1,
            TokenKind::RParen | TokenKind::RBracket | TokenKind::RBrace => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Some(i);
                }
            }
            TokenKind::Newline | TokenKind::Eof if depth == 0 => return None,
            _ => {}
        }
    }
    None
}

/// The index of the `Newline` (or end) that ends the line `from` is on.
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

/// The names a program binds somewhere: assigned, declared, a parameter, a loop variable.
/// A habit word that is one of them is the program's own name and is left alone.
fn bound_names(tokens: &[Token]) -> HashSet<&str> {
    let mut bound = HashSet::new();
    for (i, t) in tokens.iter().enumerate() {
        let TokenKind::Ident(name) = &t.kind else {
            continue;
        };
        let next = tokens.get(i + 1).map(|t| &t.kind);
        let prev = i.checked_sub(1).map(|p| &tokens[p].kind);
        let assigned = matches!(
            next,
            Some(
                TokenKind::Eq
                    | TokenKind::PlusEq
                    | TokenKind::MinusEq
                    | TokenKind::StarEq
                    | TokenKind::SlashEq
                    | TokenKind::PercentEq
            )
        );
        let declared = matches!(
            prev,
            Some(TokenKind::Kw(
                Keyword::Let | Keyword::Var | Keyword::For | Keyword::Model
            ))
        ) || (matches!(prev, Some(TokenKind::Kw(Keyword::Fn)))
            && matches!(next, Some(TokenKind::LParen)))
            || matches!(prev, Some(TokenKind::Ident(p)) if p == "def" || p == "mut" || p == "as");
        // `a, b = ..` at the start of a line and `for a, b in ..`: every name of the list.
        let listed = (starts_line(tokens, i) || matches!(prev, Some(TokenKind::Kw(Keyword::For))))
            && matches!(next, Some(TokenKind::Comma))
            && {
                let mut k = i;
                let mut names = Vec::new();
                while let (Some(n), true) = (
                    ident(tokens.get(k)),
                    k == i || matches!(tokens[k - 1].kind, TokenKind::Comma),
                ) {
                    names.push(n);
                    k += 1;
                    if matches!(tokens.get(k).map(|t| &t.kind), Some(TokenKind::Comma)) {
                        k += 1;
                    } else {
                        break;
                    }
                }
                let ends = matches!(tokens.get(k).map(|t| &t.kind), Some(TokenKind::Eq))
                    || matches!(ident(tokens.get(k)), Some("in" | "içinde"));
                if ends {
                    bound.extend(names);
                }
                ends
            };
        if assigned || declared || listed {
            bound.insert(name.as_str());
        }
    }
    // Parameters of every function head: `fn name(a, b)`, `def name(a, b)`, `name(a) = ..`.
    let mut i = 0;
    while i < tokens.len() {
        let head = matches!(tokens[i].kind, TokenKind::Kw(Keyword::Fn))
            || (is_word(tokens.get(i), "def") && starts_line(tokens, i));
        if head && matches!(tokens.get(i + 2).map(|t| &t.kind), Some(TokenKind::LParen)) {
            if let Some(close) = closing(tokens, i + 2) {
                let mut depth = 0usize;
                for k in i + 2..close {
                    match &tokens[k].kind {
                        TokenKind::LParen | TokenKind::LBracket => depth += 1,
                        TokenKind::RParen | TokenKind::RBracket => depth -= 1,
                        TokenKind::Ident(name)
                            if depth == 1
                                && matches!(
                                    tokens[k - 1].kind,
                                    TokenKind::LParen | TokenKind::Comma
                                ) =>
                        {
                            bound.insert(name.as_str());
                        }
                        _ => {}
                    }
                }
                i = close;
            }
        }
        i += 1;
    }
    bound
}

/// Type names of other languages that stand in an annotation. Python does not check them, so
/// they are dropped; Ahsare's own (`Int`, `Float`, `Bool`, `String`, a model's name) stay.
fn is_foreign_type(name: &str) -> bool {
    matches!(
        name,
        "int"
            | "float"
            | "str"
            | "list"
            | "dict"
            | "tuple"
            | "set"
            | "object"
            | "bytes"
            | "bytearray"
            | "None"
            | "Any"
            | "Optional"
            | "Union"
            | "Iterable"
            | "Iterator"
            | "Sequence"
            | "Callable"
            | "Mapping"
            | "Dict"
            | "Tuple"
            | "Set"
    )
}

/// Where a type annotation that starts at `at` ends (exclusive): the name, a bracketed part
/// (`list[int]`, `dict[str, int]`), and `| None` alternatives.
fn foreign_type_end(tokens: &[Token], at: usize) -> Option<usize> {
    let name = ident(tokens.get(at))?;
    // `List[int]` is Python's because what is in its brackets is; a bare `List` and
    // `List[Int]` are Ahsare's.
    let bracketed = matches!(
        tokens.get(at + 1).map(|t| &t.kind),
        Some(TokenKind::LBracket)
    );
    let foreign_list = || name == "List" && bracketed && foreign_type_end(tokens, at + 2).is_some();
    if !(is_foreign_type(name) || foreign_list()) {
        return None;
    }
    let mut end = at + 1;
    if bracketed {
        end = closing(tokens, at + 1)? + 1;
    }
    Some(end)
}

/// The math functions a program may write as `math.name(..)`: the built-in of that name.
const MATH_FUNCTIONS: [&str; 18] = [
    "sqrt", "floor", "ceil", "pow", "gcd", "fabs", "sin", "cos", "tan", "asin", "acos", "atan",
    "atan2", "exp", "log", "log2", "log10", "hypot",
];

/// Modules whose import line is dropped: what a program uses of them is built in or mapped
/// by [`normalize`] and `habit_calls.rs`.
fn is_known_module(name: &str) -> bool {
    matches!(
        name,
        "math"
            | "json"
            | "typing"
            | "__future__"
            | "sys"
            | "os"
            | "time"
            | "heapq"
            | "collections"
            | "bisect"
            | "threading"
            | "dataclasses"
            | "functools"
            | "re"
    )
}

/// Modules whose names [`outside_name`] reads (docs/DESIGN_V22.md).
fn is_outside_module(name: &str) -> bool {
    matches!(
        name,
        "sys" | "os" | "time" | "heapq" | "collections" | "bisect" | "threading" | "re"
    )
}

/// `sys.argv`, `sys.stdout.write`, `os.path.exists`, `time.time`, `heapq.heappush` at
/// `at`: how many tokens the dotted name takes, the function that stands for it, and
/// whether the name is a value (`sys.argv`), so that the call's brackets are added.
fn outside_name(tokens: &[Token], at: usize) -> Option<(usize, &'static str, bool)> {
    use crate::habit_calls::{NOP, STDIN_LINE, STDIN_LINES, STDIN_READ};
    use crate::pyrt::{ARGV_FN, ERR_FN, EXISTS_FN, EXIT_FN, NOW_FN, OUT_FN};
    let dot = |k: usize| is(tokens.get(k), &TokenKind::Dot);
    let module = ident(tokens.get(at))?;
    let first = if dot(at + 1) {
        ident(tokens.get(at + 2))?
    } else {
        return None;
    };
    let second = if dot(at + 3) {
        ident(tokens.get(at + 4))
    } else {
        None
    };
    if let Some(second) = second {
        let name = match (module, first, second) {
            ("sys", "stdout", "write") => OUT_FN,
            ("sys", "stderr", "write") => ERR_FN,
            ("sys", "stdout" | "stderr", "flush") => NOP,
            ("sys", "stdin", "read") => STDIN_READ,
            ("sys", "stdin", "readline") => STDIN_LINE,
            ("sys", "stdin", "readlines") => STDIN_LINES,
            ("os", "path", "exists" | "isfile") => EXISTS_FN,
            _ => return None,
        };
        return Some((5, name, false));
    }
    let (name, value) = match (module, first) {
        ("sys", "argv") => (ARGV_FN, true),
        ("sys", "exit") => (EXIT_FN, false),
        ("sys", "setrecursionlimit") => (NOP, false),
        // `for line in sys.stdin:`.
        ("sys", "stdin") => (STDIN_LINES, true),
        ("time", "time" | "perf_counter" | "monotonic") => (NOW_FN, false),
        ("heapq", "heappush") => ("__py_heappush", false),
        ("heapq", "heappop") => ("__py_heappop", false),
        ("heapq", "heapify") => ("__py_heapify", false),
        ("heapq", "nsmallest") => ("__py_nsmallest", false),
        ("heapq", "nlargest") => ("__py_nlargest", false),
        ("bisect", "bisect_left") => ("bisect_left", false),
        ("bisect", "bisect_right" | "bisect") => ("bisect_right", false),
        ("bisect", "insort" | "insort_right") => ("insort", false),
        ("bisect", "insort_left") => ("insort_left", false),
        ("collections", "deque") => ("deque", false),
        // `re.findall(..)` and the rest, settled by `habit_calls.rs` (docs/DESIGN_V34.md).
        ("re", "search") => ("__py_re_search", false),
        ("re", "match") => ("__py_re_match", false),
        ("re", "fullmatch") => ("__py_re_fullmatch", false),
        ("re", "findall") => ("__py_re_findall", false),
        ("re", "finditer") => ("__py_re_finditer", false),
        ("re", "sub") => ("__py_re_sub", false),
        ("re", "subn") => ("__py_re_subn", false),
        ("re", "split") => ("__py_re_split", false),
        ("re", "compile") => ("__py_re_compile", false),
        ("re", "escape") => ("__py_re_escape", false),
        ("re", "I" | "IGNORECASE") => ("__py_re_flag_i", true),
        ("re", "M" | "MULTILINE") => ("__py_re_flag_m", true),
        ("re", "S" | "DOTALL") => ("__py_re_flag_s", true),
        ("re", "X" | "VERBOSE") => ("__py_re_flag_x", true),
        ("re", "A" | "ASCII" | "U" | "UNICODE") => ("__py_re_flag_none", true),
        // `threading.Thread(target=main).start()` under a larger stack: the call of `main`.
        ("threading", "stack_size") => (NOP, false),
        ("threading", "Thread") => (crate::habit_calls::THREAD, false),
        _ => return None,
    };
    Some((3, name, value))
}

/// Whether the dotted name at `at` is one this file reads.
pub(crate) fn reads_name(tokens: &[Token], at: usize) -> bool {
    outside_name(tokens, at).is_some()
}

fn is_error_type(name: &str) -> bool {
    name == "Exception"
        || name == "KeyboardInterrupt"
        || name == "StopIteration"
        || name == "InvalidOperation"
        || name == "DivisionByZero"
        || (name.len() > 5 && (name.ends_with("Error") || name.ends_with("Exception")))
}

fn tok(kind: TokenKind, line: usize) -> Token {
    Token { kind, line }
}

/// `for i, (name, n) in enumerate(pairs):` as `for i, __p1 in enumerate(pairs):` with
/// `name, n = __p1` as the first line of the body. `None` when no loop is written so.
fn unnest_loop_names(tokens: &[Token]) -> Option<Vec<Token>> {
    let nested_head = |at: usize| -> Option<(usize, usize)> {
        // The loop's `in`, and the end of its line when the body follows indented.
        let end = line_end(tokens, at);
        let mut depth = 0usize;
        let mut word = None;
        for (k, t) in tokens.iter().enumerate().take(end).skip(at + 1) {
            match &t.kind {
                TokenKind::LParen => depth += 1,
                TokenKind::RParen => depth = depth.saturating_sub(1),
                TokenKind::Ident(w) if depth == 0 && w == "in" => {
                    word = Some(k);
                    break;
                }
                TokenKind::Ident(_) | TokenKind::Comma => {}
                _ => return None,
            }
        }
        let word = word?;
        let whole =
            is(tokens.get(at + 1), &TokenKind::LParen) && closing(tokens, at + 1) == Some(word - 1);
        let any = tokens[at + 1..word]
            .iter()
            .any(|t| matches!(t.kind, TokenKind::LParen));
        let body_follows = is(tokens.get(end.wrapping_sub(1)), &TokenKind::Colon)
            && is(tokens.get(end + 1), &TokenKind::Indent);
        (any && !whole && body_follows).then_some((word, end))
    };
    if !tokens.iter().enumerate().any(|(i, t)| {
        matches!(t.kind, TokenKind::Kw(Keyword::For))
            && starts_line(tokens, i)
            && nested_head(i).is_some()
    }) {
        return None;
    }
    let mut out: Vec<Token> = Vec::with_capacity(tokens.len() + 16);
    let mut count = 0usize;
    let mut i = 0;
    while i < tokens.len() {
        let t = &tokens[i];
        let head = if matches!(t.kind, TokenKind::Kw(Keyword::For)) && starts_line(tokens, i) {
            nested_head(i)
        } else {
            None
        };
        let Some((word, end)) = head else {
            out.push(t.clone());
            i += 1;
            continue;
        };
        let line = t.line;
        out.push(t.clone());
        let mut unpack: Vec<Token> = Vec::new();
        let mut k = i + 1;
        while k < word {
            if is(tokens.get(k), &TokenKind::LParen) {
                let close = closing(tokens, k).unwrap_or(word - 1).min(word - 1);
                count += 1;
                let hidden = format!("__p{count}");
                out.push(tok(TokenKind::Ident(hidden.clone()), line));
                unpack.extend(tokens[k + 1..close].iter().cloned());
                unpack.push(tok(TokenKind::Eq, line));
                unpack.push(tok(TokenKind::Ident(hidden), line));
                unpack.push(tok(TokenKind::Newline, line));
                k = close + 1;
            } else {
                out.push(tokens[k].clone());
                k += 1;
            }
        }
        // The rest of the head, its line's end and the indent, then the unpacking lines.
        out.extend(tokens[word..=end + 1].iter().cloned());
        out.append(&mut unpack);
        i = end + 2;
    }
    Some(out)
}

/// `x, (y, z) = pair` as `x, __q1 = pair` and `y, z = __q1` on a line of its own. `None`
/// when no line is written so.
fn unnest_assigned(tokens: &[Token]) -> Option<Vec<Token>> {
    // The group's brackets, the `=` and the end of the line.
    let nested = |at: usize| -> Option<(usize, usize, usize, usize)> {
        if !starts_line(tokens, at)
            || !matches!(tokens[at].kind, TokenKind::Ident(_) | TokenKind::LParen)
        {
            return None;
        }
        let end = line_end(tokens, at);
        let mut depth = 0usize;
        let mut group = None;
        for k in at..end {
            match &tokens[k].kind {
                TokenKind::LParen => {
                    if depth == 0 && group.is_none() {
                        // A call's bracket follows a name.
                        if k > at && !matches!(tokens[k - 1].kind, TokenKind::Comma) {
                            return None;
                        }
                        group = Some((k, closing(tokens, k)?));
                    }
                    depth += 1;
                }
                TokenKind::RParen => depth = depth.checked_sub(1)?,
                TokenKind::Ident(_) | TokenKind::Comma => {}
                TokenKind::Eq if depth == 0 => {
                    let (open, close) = group?;
                    // `(a, b) = pair` has no name beside its group: it reads as it is.
                    let alone = open == at && close + 1 == k;
                    return (!alone).then_some((open, close, k, end));
                }
                _ => return None,
            }
        }
        None
    };
    (0..tokens.len()).find_map(nested)?;
    let mut out: Vec<Token> = Vec::with_capacity(tokens.len() + 8);
    let mut count = 0usize;
    let mut i = 0;
    while i < tokens.len() {
        let Some((open, close, _, end)) = nested(i) else {
            out.push(tokens[i].clone());
            i += 1;
            continue;
        };
        count += 1;
        let line = tokens[i].line;
        let hidden = tok(TokenKind::Ident(format!("__q{count}")), line);
        out.extend(tokens[i..open].iter().cloned());
        out.push(hidden.clone());
        out.extend(tokens[close + 1..end].iter().cloned());
        out.push(tok(TokenKind::Newline, line));
        out.extend(tokens[open + 1..close].iter().cloned());
        out.push(tok(TokenKind::Eq, line));
        out.push(hidden);
        i = end;
    }
    // A second group of the same line, or one inside the first.
    Some(unnest_assigned(&out).unwrap_or(out))
}

/// Rewrites the tokens of a program (or, with `inline`, of an expression inside a string)
/// so that the habits this file knows read as Ahsare.
pub(crate) fn normalize(tokens: &[Token], inline: bool) -> Vec<Token> {
    normalize_with(tokens, inline, false)
}

/// `()` as Python means it: a tuple with nothing in it.
pub(crate) const EMPTY_TUPLE: &str = "__py_empty_tuple";

/// Whether the handlers of the program tell kinds of error apart (docs/DESIGN_V26.md): a
/// file read by Python's rules, or one with a `try` that has two `except` lines (which was an
/// error before).
pub(crate) fn tells_kinds(tokens: &[Token], python: bool) -> bool {
    if python {
        return true;
    }
    let mut depth = 0usize;
    let mut last: Option<usize> = None;
    for (i, t) in tokens.iter().enumerate() {
        match t.kind {
            TokenKind::Indent => depth += 1,
            TokenKind::Dedent => depth = depth.saturating_sub(1),
            TokenKind::Newline | TokenKind::Eof => {}
            _ if starts_line(tokens, i) => {
                let clause = is_word(Some(t), "except") || is_word(Some(t), "yakala");
                if clause && last == Some(depth) {
                    return true;
                }
                if clause {
                    last = Some(depth);
                } else if last.is_some_and(|d| depth <= d) {
                    last = None;
                }
            }
            _ => {}
        }
    }
    false
}

/// `raise Kind("..") from err`: what follows `from` goes (Python keeps it as the cause).
fn without_raise_causes(tokens: &[Token]) -> Option<Vec<Token>> {
    let mut cut: Vec<(usize, usize)> = Vec::new();
    for (i, t) in tokens.iter().enumerate() {
        if (is_word(Some(t), "raise") || is_word(Some(t), "fırlat")) && starts_line(tokens, i) {
            let end = line_end(tokens, i);
            let mut depth = 0usize;
            for (k, token) in tokens.iter().enumerate().take(end).skip(i + 1) {
                match token.kind {
                    TokenKind::LParen | TokenKind::LBracket | TokenKind::LBrace => depth += 1,
                    TokenKind::RParen | TokenKind::RBracket | TokenKind::RBrace => {
                        depth = depth.saturating_sub(1)
                    }
                    TokenKind::Ident(ref w) if w == "from" && depth == 0 && k > i + 1 => {
                        cut.push((k, end));
                        break;
                    }
                    _ => {}
                }
            }
        }
    }
    if cut.is_empty() {
        return None;
    }
    let mut out = Vec::with_capacity(tokens.len());
    let mut i = 0;
    for (from, end) in cut {
        out.extend_from_slice(&tokens[i..from]);
        i = end;
    }
    out.extend_from_slice(&tokens[i..]);
    Some(out)
}

/// The kinds an `except` line names, joined with commas, and the name it binds; `None` for
/// the language's own `except e:`.
fn except_kinds(tokens: &[Token], at: usize, colon: usize) -> Option<(String, Option<Token>)> {
    let as_at = (at + 1..colon).find(|k| is_word(tokens.get(*k), "as"));
    let names_end = as_at.unwrap_or(colon);
    let bound = as_at
        .filter(|a| a + 2 == colon)
        .map(|a| tokens[a + 1].clone());
    if as_at.is_none() && names_end == at + 2 {
        // `except e:` binds `e`; `except ValueError:` names a kind.
        let word = ident(tokens.get(at + 1))?;
        let kind =
            is_error_type(word) || word.chars().next().is_some_and(|c| c.is_ascii_uppercase());
        if !kind {
            return None;
        }
    }
    let mut kinds: Vec<String> = Vec::new();
    for k in at + 1..names_end {
        if let Some(word) = ident(tokens.get(k)) {
            if !is(tokens.get(k + 1), &TokenKind::Dot) {
                let word = match word {
                    "IOError" | "EnvironmentError" => "OSError",
                    w => w,
                };
                kinds.push(word.to_string());
            }
        }
    }
    let kinds = if kinds.iter().any(|k| k == "BaseException") {
        String::new()
    } else {
        kinds.join(",")
    };
    Some((kinds, bound))
}

/// `s |= t`, `s &= t`, `s ^= t` as `s = s | (t)` (docs/DESIGN_V33.md).
fn bit_assignments(tokens: &[Token], python: bool) -> Option<Vec<Token>> {
    let is_op = |t: &Token| {
        matches!(&t.kind, TokenKind::Ident(w) if w == crate::lexer::BAR_MARK
            || w == crate::lexer::AMP_MARK
            || w == crate::lexer::CARET_MARK)
    };
    let found = tokens
        .windows(2)
        .any(|w| is_op(&w[0]) && matches!(w[1].kind, TokenKind::Eq));
    if !found {
        return None;
    }
    let mut out = Vec::with_capacity(tokens.len() + 8);
    let mut i = 0;
    while i < tokens.len() {
        if starts_line(tokens, i)
            && !matches!(
                tokens[i].kind,
                TokenKind::Indent | TokenKind::Dedent | TokenKind::Newline
            )
        {
            let end = line_end(tokens, i);
            let end = (i..end)
                .find(|k| matches!(tokens[*k].kind, TokenKind::Semicolon))
                .unwrap_or(end);
            let at = (i..end.saturating_sub(1))
                .find(|k| is_op(&tokens[*k]) && matches!(tokens[k + 1].kind, TokenKind::Eq));
            if let Some(at) = at {
                let line = tokens[at].line;
                let target = &tokens[i..at];
                out.extend_from_slice(target);
                out.push(tok(TokenKind::Eq, line));
                let bar =
                    matches!(&tokens[at].kind, TokenKind::Ident(w) if w == crate::lexer::BAR_MARK);
                let caret = matches!(&tokens[at].kind, TokenKind::Ident(w) if w == crate::lexer::CARET_MARK);
                let amp =
                    matches!(&tokens[at].kind, TokenKind::Ident(w) if w == crate::lexer::AMP_MARK);
                if python && (bar || caret || amp) {
                    // `seen |= more` changes the set or the map itself; so do `s ^= t` and
                    // `s &= t` of two sets.
                    let name = if bar {
                        "__py_ior"
                    } else if caret {
                        "__py_ixor"
                    } else {
                        "__py_iand"
                    };
                    out.push(tok(TokenKind::Ident(name.into()), line));
                    out.push(tok(TokenKind::LParen, line));
                    out.extend_from_slice(target);
                    out.push(tok(TokenKind::Comma, line));
                    out.extend_from_slice(&tokens[at + 2..end]);
                    out.push(tok(TokenKind::RParen, line));
                    i = end;
                    continue;
                }
                out.extend_from_slice(target);
                out.push(tokens[at].clone());
                out.push(tok(TokenKind::LParen, line));
                out.extend_from_slice(&tokens[at + 2..end]);
                out.push(tok(TokenKind::RParen, line));
                i = end;
                continue;
            }
        }
        out.push(tokens[i].clone());
        i += 1;
    }
    Some(out)
}

pub(crate) fn normalize_with(tokens: &[Token], inline: bool, python: bool) -> Vec<Token> {
    // A program that uses none of the words and marks is returned as it is.
    let trigger = |t: &Token| match &t.kind {
        TokenKind::Ident(s) => matches!(
            s.as_str(),
            "def"
                | "True"
                | "False"
                | "None"
                | "is"
                | "except"
                | "import"
                | "from"
                | "__name__"
                | "math"
                | "json"
                | "sys"
                | "os"
                | "time"
                | "heapq"
                | "collections"
                | "bisect"
                | "raise"
                | "global"
                | FLOOR_DIV
                | crate::lexer::BAR_MARK
                | crate::lexer::AMP_MARK
                | crate::lexer::CARET_MARK
        ),
        TokenKind::Str(_) | TokenKind::StarStar | TokenKind::Colon | TokenKind::Arrow => true,
        _ => false,
    };
    // `x = ()` is a tuple in a program of Python's, whatever else is in it.
    let empty_tuple = python
        && tokens
            .windows(2)
            .any(|t| is(t.first(), &TokenKind::LParen) && is(t.get(1), &TokenKind::RParen));
    if !tokens.iter().any(trigger) && !empty_tuple && (inline || unnest_assigned(tokens).is_none())
    {
        return tokens.to_vec();
    }
    let bits;
    let tokens = match bit_assignments(tokens, python) {
        Some(changed) => {
            bits = changed;
            &bits[..]
        }
        None => tokens,
    };
    let uncaused;
    let tokens = match without_raise_causes(tokens) {
        Some(changed) => {
            uncaused = changed;
            &uncaused[..]
        }
        None => tokens,
    };
    let kinds = !inline && tells_kinds(tokens, python);
    let unnested;
    let tokens = match if inline {
        None
    } else {
        unnest_loop_names(tokens)
    } {
        Some(changed) => {
            unnested = changed;
            &unnested[..]
        }
        None => tokens,
    };
    let split;
    let tokens = match if inline {
        None
    } else {
        unnest_assigned(tokens)
    } {
        Some(changed) => {
            split = changed;
            &split[..]
        }
        None => tokens,
    };
    let bound = bound_names(tokens);
    let free = |word: &str| !bound.contains(word);
    // A model the program declares is a type of its own, whatever its name.
    let models: Vec<&str> = tokens
        .windows(2)
        .filter(|w| matches!(w[0].kind, TokenKind::Kw(Keyword::Model)))
        .filter_map(|w| ident(Some(&w[1])))
        .collect();
    // `class AppError(Exception):`: the program's own kinds, whose class says what they take.
    let own_errors: Vec<&str> = tokens
        .windows(2)
        .filter(|w| is_word(Some(&w[0]), "class"))
        .filter_map(|w| ident(Some(&w[1])))
        .collect();
    let not_a_model = |word: &str| !models.contains(&word);
    let mut out: Vec<Token> = Vec::with_capacity(tokens.len() + 8);
    // Names `global` lines ask for: their first top-level assignment becomes a `var`.
    let mut globals: Vec<&str> = Vec::new();
    for (i, t) in tokens.iter().enumerate() {
        if is_word(Some(t), "global") && starts_line(tokens, i) && free("global") {
            let end = line_end(tokens, i);
            for k in i + 1..end {
                if let Some(name) = ident(tokens.get(k)) {
                    globals.push(name);
                }
            }
        }
    }
    let mut depth_indent = 0usize;
    // The brackets of the function head being read, where `name: type` is a parameter.
    let mut head: Option<(usize, usize)> = None;
    let mut i = 0;
    while i < tokens.len() {
        let t = &tokens[i];
        let line = t.line;
        let at_start = !inline && starts_line(tokens, i);
        match &t.kind {
            TokenKind::Indent => depth_indent += 1,
            TokenKind::Dedent => depth_indent = depth_indent.saturating_sub(1),
            _ => {}
        }
        if at_start
            && (matches!(t.kind, TokenKind::Kw(Keyword::Fn)) || is_word(Some(t), "def"))
            && is(tokens.get(i + 2), &TokenKind::LParen)
        {
            head = closing(tokens, i + 2).map(|close| (i + 2, close));
        }
        let in_head = head.is_some_and(|(open, close)| i > open && i < close);
        match &t.kind {
            // `def name(`: a function.
            TokenKind::Ident(w)
                if w == "def"
                    && at_start
                    && ident(tokens.get(i + 1)).is_some()
                    && is(tokens.get(i + 2), &TokenKind::LParen) =>
            {
                out.push(tok(TokenKind::Kw(Keyword::Fn), line));
            }
            // `fn = table.get(name)`: the word is a name wherever no function's head follows.
            TokenKind::Kw(Keyword::Fn)
                if !(ident(tokens.get(i + 1)).is_some()
                    && is(tokens.get(i + 2), &TokenKind::LParen))
                    && !is(tokens.get(i + 1), &TokenKind::LParen) =>
            {
                out.push(tok(TokenKind::Ident("fn".into()), line));
            }
            TokenKind::Ident(w) if w == "True" && free("True") => {
                out.push(tok(TokenKind::Kw(Keyword::True), line));
            }
            TokenKind::Ident(w) if w == "False" && free("False") => {
                out.push(tok(TokenKind::Kw(Keyword::False), line));
            }
            // `()` where a value stands is Python's empty tuple; `None` below is not.
            TokenKind::LParen
                if python
                    && is(tokens.get(i + 1), &TokenKind::RParen)
                    && !(i > 0
                        && matches!(
                            tokens[i - 1].kind,
                            TokenKind::Ident(_)
                                | TokenKind::RParen
                                | TokenKind::RBracket
                                | TokenKind::Str(_)
                                | TokenKind::Kw(Keyword::Print | Keyword::Secret | Keyword::Fn)
                        )
                        && !matches!(
                            ident(tokens.get(i - 1)),
                            Some(
                                "in" | "is"
                                    | "and"
                                    | "or"
                                    | "not"
                                    | "return"
                                    | "yield"
                                    | "else"
                                    | "if"
                            )
                        )) =>
            {
                out.push(tok(TokenKind::Ident(EMPTY_TUPLE.into()), line));
                i += 2;
                continue;
            }
            // `None` is the empty value `()`.
            TokenKind::Ident(w) if w == "None" && free("None") => {
                out.push(tok(TokenKind::LParen, line));
                out.push(tok(TokenKind::RParen, line));
            }
            TokenKind::Ident(w)
                if w == "__name__"
                    && free("__name__")
                    && !(i > 0 && is(tokens.get(i - 1), &TokenKind::Dot)) =>
            {
                out.push(tok(
                    TokenKind::Str(vec![StrPart::Lit("__main__".into())]),
                    line,
                ));
            }
            // `a is b`, `a is not b`: after a value, where a name cannot stand.
            TokenKind::Ident(w)
                if w == "is"
                    && free("is")
                    && i > 0
                    && matches!(
                        tokens[i - 1].kind,
                        TokenKind::Ident(_)
                            | TokenKind::RParen
                            | TokenKind::RBracket
                            | TokenKind::Str(_)
                            | TokenKind::Int(_)
                            | TokenKind::Float(_)
                            | TokenKind::Kw(Keyword::True | Keyword::False | Keyword::Fn)
                    )
                    && !starts_line(tokens, i) =>
            {
                // `x is None`: the value; `a is b` in a file of Python's rules: the object.
                let same = |at: usize, yes: bool| {
                    let literal =
                        matches!(
                            tokens.get(at).map(|t| &t.kind),
                            Some(
                                TokenKind::Kw(Keyword::True | Keyword::False)
                                    | TokenKind::Int(_)
                                    | TokenKind::Str(_)
                            )
                        ) || matches!(ident(tokens.get(at)), Some("None" | "True" | "False"));
                    match (python && !literal, yes) {
                        (true, true) => tok(TokenKind::Ident(IS_MARK.into()), line),
                        (true, false) => tok(TokenKind::Ident(IS_NOT_MARK.into()), line),
                        (false, true) => tok(TokenKind::EqEq, line),
                        (false, false) => tok(TokenKind::BangEq, line),
                    }
                };
                if matches!(
                    tokens.get(i + 1).map(|t| &t.kind),
                    Some(TokenKind::Kw(Keyword::Not))
                ) {
                    out.push(same(i + 2, false));
                    i += 1;
                } else {
                    out.push(same(i + 1, true));
                }
            }
            // `except Kind as e:`, `except (A, B) as e:`, `except (A, B):`: there are no
            // kinds of error, the handler takes them all.
            TokenKind::Ident(w) if (w == "except" || w == "yakala") && at_start && kinds => {
                // Each handler carries the kinds it takes as a text: `except e "A,B":`, `""`
                // for all (docs/DESIGN_V26.md).
                let end = line_end(tokens, i);
                let colon = (i + 1..end)
                    .rev()
                    .find(|k| matches!(tokens[*k].kind, TokenKind::Colon));
                if let Some(colon) = colon {
                    out.push(t.clone());
                    let text = |s: String| tok(TokenKind::Str(vec![StrPart::Lit(s)]), line);
                    match except_kinds(tokens, i, colon) {
                        _ if colon == i + 1 => out.push(text(String::new())),
                        None => {
                            out.push(tokens[i + 1].clone());
                            out.push(text(String::new()));
                        }
                        Some((names, bound)) => {
                            out.extend(bound);
                            out.push(text(names));
                        }
                    }
                    i = colon;
                    continue;
                }
            }
            TokenKind::Ident(w) if (w == "except" || w == "yakala") && at_start => {
                out.push(t.clone());
                let end = line_end(tokens, i);
                let colon = (i + 1..end)
                    .rev()
                    .find(|k| matches!(tokens[*k].kind, TokenKind::Colon));
                if let Some(colon) = colon {
                    let as_at = (i + 1..colon).find(|k| is_word(tokens.get(*k), "as"));
                    match as_at {
                        Some(as_at) if as_at + 2 == colon => {
                            out.push(tokens[as_at + 1].clone());
                            i = colon;
                            continue;
                        }
                        None if is(tokens.get(i + 1), &TokenKind::LParen) => {
                            i = colon;
                            continue;
                        }
                        // `except module.Kind:` binds nothing.
                        None if colon > i + 2 => {
                            i = colon;
                            continue;
                        }
                        _ => {}
                    }
                }
            }
            // `import math`, `from typing import List`: nothing to load.
            TokenKind::Ident(w)
                if (w == "import" || w == "from")
                    && at_start
                    && ident(tokens.get(i + 1)).is_some_and(is_known_module)
                    && free(w) =>
            {
                // `import math; x = 1`: the line goes on after the `;`.
                let end = line_end(tokens, i);
                let end = (i..end)
                    .find(|k| matches!(tokens[*k].kind, TokenKind::Semicolon))
                    .unwrap_or(end);
                if depth_indent == 0 {
                    i = end + 1;
                } else {
                    // Inside a block the line stays, as one that does nothing.
                    out.push(tok(TokenKind::Ident("pass".into()), line));
                    i = end;
                }
                continue;
            }
            // `sys.argv`, `sys.exit(1)`, `sys.stdout.write(s)`, `os.path.exists(p)`,
            // `time.time()`, `heapq.heappush(h, v)`.
            TokenKind::Ident(w)
                if is_outside_module(w) && free(w) && outside_name(tokens, i).is_some() =>
            {
                if let Some((taken, name, value)) = outside_name(tokens, i) {
                    out.push(tok(TokenKind::Ident(name.to_string()), line));
                    if value {
                        out.push(tok(TokenKind::LParen, line));
                        out.push(tok(TokenKind::RParen, line));
                    }
                    i += taken;
                    continue;
                }
            }
            // `math.sqrt(x)`, `math.pi`.
            TokenKind::Ident(w)
                if w == "math" && free("math") && is(tokens.get(i + 1), &TokenKind::Dot) =>
            {
                match ident(tokens.get(i + 2)) {
                    Some("pi") => out.push(tok(TokenKind::Float(std::f64::consts::PI), line)),
                    Some("e") => out.push(tok(TokenKind::Float(std::f64::consts::E), line)),
                    Some("inf") => out.push(tok(TokenKind::Float(f64::INFINITY), line)),
                    Some("tau") => out.push(tok(TokenKind::Float(std::f64::consts::TAU), line)),
                    Some(name) if MATH_FUNCTIONS.contains(&name) => {
                        let name = if name == "fabs" { "abs" } else { name };
                        out.push(tok(TokenKind::Ident(name.to_string()), line));
                    }
                    _ => {
                        out.push(t.clone());
                        i += 1;
                        continue;
                    }
                }
                i += 3;
                continue;
            }
            // `json.dumps(x)`, `json.loads(text)`.
            TokenKind::Ident(w)
                if w == "json" && free("json") && is(tokens.get(i + 1), &TokenKind::Dot) =>
            {
                let name = match ident(tokens.get(i + 2)) {
                    Some("dumps") => "json_encode",
                    Some("loads") => "json_decode",
                    Some("load") => crate::habit_calls::JSON_LOAD,
                    Some("dump") => crate::habit_calls::JSON_DUMP,
                    _ => {
                        out.push(t.clone());
                        i += 1;
                        continue;
                    }
                };
                out.push(tok(TokenKind::Ident(name.to_string()), line));
                i += 3;
                continue;
            }
            // `raise ValueError("message")`: the message is what is raised.
            TokenKind::Ident(w)
                if w == "raise"
                    && (at_start
                        // `if n < 0: raise ValueError("x")`.
                        || i > 0 && !inline && is(tokens.get(i - 1), &TokenKind::Colon))
                    && ident(tokens.get(i + 1)).is_some_and(|n| {
                        is_error_type(n) && free(n) && !(kinds && own_errors.contains(&n))
                    }) =>
            {
                out.push(t.clone());
                let name = ident(tokens.get(i + 1)).unwrap_or_default();
                if kinds && is(tokens.get(i + 2), &TokenKind::LParen) {
                    // `raise ValueError("x")` raises `ValueError: x`, so a handler can tell
                    // its kind.
                    if let Some(close) = closing(tokens, i + 2) {
                        if close > i + 3 {
                            out.push(tok(TokenKind::Ident("__py_raised".into()), line));
                            out.push(tok(TokenKind::LParen, line));
                            out.push(tok(
                                TokenKind::Str(vec![StrPart::Lit(name.to_string())]),
                                line,
                            ));
                            out.push(tok(TokenKind::Comma, line));
                            out.push(tok(TokenKind::LParen, line));
                            out.extend(tokens[i + 3..close].iter().cloned());
                            out.push(tok(TokenKind::RParen, line));
                            out.push(tok(TokenKind::RParen, line));
                            i = close + 1;
                            continue;
                        }
                    }
                }
                if is(tokens.get(i + 2), &TokenKind::LParen) {
                    if let Some(close) = closing(tokens, i + 2) {
                        if close == i + 3 {
                            out.push(tok(
                                TokenKind::Str(vec![StrPart::Lit(name.to_string())]),
                                line,
                            ));
                        } else {
                            // The message keeps its brackets: `raise ("x")`.
                            out.extend(tokens[i + 2..=close].iter().cloned());
                        }
                        i = close + 1;
                        continue;
                    }
                } else {
                    out.push(tok(
                        TokenKind::Str(vec![StrPart::Lit(name.to_string())]),
                        line,
                    ));
                    i += 2;
                    continue;
                }
            }
            // `global total`: the line goes, and the script's `total = ..` is a `var`.
            TokenKind::Ident(w) if w == "global" && at_start && free("global") => {
                out.push(tok(TokenKind::Ident("pass".into()), line));
                i = line_end(tokens, i);
                continue;
            }
            TokenKind::Ident(name)
                if at_start
                    && depth_indent == 0
                    && globals.contains(&name.as_str())
                    && (is(tokens.get(i + 1), &TokenKind::Eq)
                        || (is(tokens.get(i + 1), &TokenKind::Colon)
                            && foreign_type_end(tokens, i + 2)
                                .is_some_and(|end| is(tokens.get(end), &TokenKind::Eq)))) =>
            {
                globals.retain(|g| g != name);
                out.push(tok(TokenKind::Kw(Keyword::Var), line));
                out.push(t.clone());
            }
            // A text alone on the first line of a function's body is its description.
            TokenKind::Str(_)
                if at_start
                    && i >= 2
                    && matches!(tokens[i - 1].kind, TokenKind::Indent)
                    && matches!(
                        tokens.get(i + 1).map(|t| &t.kind),
                        Some(TokenKind::Newline)
                    )
                    && opens_function(tokens, i - 1)
                    // A body that is only this text keeps it: it is the function's value.
                    && !matches!(
                        tokens.get(i + 2).map(|t| &t.kind),
                        Some(TokenKind::Dedent | TokenKind::Eof) | None
                    ) =>
            {
                i += 2;
                continue;
            }
            // `name: int` in a function head, `-> list[int]` after it, `total: float = 0`.
            TokenKind::Colon
                if foreign_type_end(tokens, i + 1).is_some()
                    && i > 0
                    && ident(tokens.get(i + 1)).is_some_and(not_a_model) =>
            {
                let end = foreign_type_end(tokens, i + 1).unwrap_or(i + 1);
                let end = skip_type_alternatives(tokens, end);
                let after = tokens.get(end).map(|t| &t.kind);
                let named = matches!(tokens[i - 1].kind, TokenKind::Ident(_));
                // A parameter of a function head, or `name: type = value` on its own line.
                let parameter = in_head
                    && matches!(
                        after,
                        Some(TokenKind::Comma | TokenKind::RParen | TokenKind::Eq)
                    );
                let statement = !inline
                    && i >= 1
                    && starts_line(tokens, i - 1)
                    && matches!(after, Some(TokenKind::Eq));
                if named && (parameter || statement) {
                    i = end;
                    continue;
                }
                out.push(t.clone());
            }
            TokenKind::Arrow
                if foreign_type_end(tokens, i + 1).is_some()
                    && ident(tokens.get(i + 1)).is_some_and(not_a_model) =>
            {
                let end = foreign_type_end(tokens, i + 1).unwrap_or(i + 1);
                let end = skip_type_alternatives(tokens, end);
                if matches!(tokens.get(end).map(|t| &t.kind), Some(TokenKind::Colon)) {
                    i = end;
                    continue;
                }
                out.push(t.clone());
            }
            // `x **= 2` and `x //= 2`: `x = x ** (2)`.
            TokenKind::StarStar | TokenKind::Ident(_)
                if (matches!(t.kind, TokenKind::StarStar) || is_word(Some(t), FLOOR_DIV))
                    && is(tokens.get(i + 1), &TokenKind::Eq) =>
            {
                let start = (0..i).rev().find(|k| starts_line(tokens, *k)).unwrap_or(0);
                let end = line_end(tokens, i);
                let target: Vec<Token> = tokens[start..i].to_vec();
                out.push(tok(TokenKind::Eq, line));
                out.extend(target);
                out.push(t.clone());
                out.push(tok(TokenKind::LParen, line));
                out.extend(tokens[i + 2..end].iter().cloned());
                out.push(tok(TokenKind::RParen, line));
                i = end;
                continue;
            }
            // `a // b`: a floor division when what follows is made of the program's names;
            // otherwise the rest of the line was a comment, as it always was.
            TokenKind::Ident(w) if w == FLOOR_DIV => {
                // In a bracket the lines after this one are no part of it.
                let end = (i + 1..line_end(tokens, i))
                    .find(|k| tokens[*k].line != t.line)
                    .unwrap_or_else(|| line_end(tokens, i));
                let known = tokens[i + 1..end].iter().enumerate().all(|(k, t)| {
                    let TokenKind::Ident(name) = &t.kind else {
                        return true;
                    };
                    let at = i + 1 + k;
                    // A name the program binds, a call, a module's or a value's member.
                    bound.contains(name.as_str())
                        || matches!(
                            name.as_str(),
                            "True" | "False" | "None" | "in" | "is" | "and" | "or" | FLOOR_DIV
                        )
                        || matches!(
                            tokens.get(at + 1).map(|t| &t.kind),
                            Some(TokenKind::LParen | TokenKind::Dot)
                        )
                        || matches!(tokens[at - 1].kind, TokenKind::Dot)
                });
                // Python has no comment of this kind (line 0: the library, written in it).
                if (known || python || line == 0) && end > i + 1 {
                    out.push(t.clone());
                } else {
                    // Drop the comment; brackets it seemed to close stay open for the
                    // parser to report, as before.
                    i = end;
                    continue;
                }
            }
            _ => out.push(t.clone()),
        }
        i += 1;
    }
    // `if __name__ == "__main__": main()`, or a `main` written with `def`: the program
    // starts its `main` itself, as in Python. A function of that name is otherwise started
    // after the script's last line, which would run it twice (or with no arguments); an
    // empty function with the Turkish entry name takes that start.
    let declares = |name: &str| {
        tokens.windows(2).any(|w| {
            (matches!(w[0].kind, TokenKind::Kw(Keyword::Fn)) || is_word(Some(&w[0]), "def"))
                && is_word(Some(&w[1]), name)
        })
    };
    let def_main = tokens
        .windows(2)
        .any(|w| is_word(Some(&w[0]), "def") && is_word(Some(&w[1]), "main"));
    let guarded = free("__name__") && tokens.iter().any(|t| is_word(Some(t), "__name__"));
    if !inline && (guarded || def_main) && declares("main") && !declares("ana") {
        let at = out
            .iter()
            .rposition(|t| {
                !matches!(
                    t.kind,
                    TokenKind::Eof | TokenKind::Newline | TokenKind::Dedent
                )
            })
            .map_or(0, |last| last + 1);
        // After the last statement, and after the blocks it closes.
        let at = at
            + out[at..]
                .iter()
                .take_while(|t| matches!(t.kind, TokenKind::Newline | TokenKind::Dedent))
                .count();
        let entry = [
            TokenKind::Kw(Keyword::Fn),
            TokenKind::Ident("ana".into()),
            TokenKind::LParen,
            TokenKind::RParen,
            TokenKind::Colon,
            TokenKind::Ident("pass".into()),
            TokenKind::Newline,
        ];
        out.splice(at..at, entry.into_iter().map(|kind| tok(kind, 0)));
    }
    out
}

/// After a type, `| None` and `| int` alternatives.
fn skip_type_alternatives(tokens: &[Token], mut end: usize) -> usize {
    while is_word(tokens.get(end), CASE_OR) {
        match foreign_type_end(tokens, end + 1) {
            Some(next) => end = next,
            None => break,
        }
    }
    end
}

/// Whether the block opened by the `Indent` at `indent` is the body of a function written
/// with `def`. Under `fn` a text alone on a line is printed, as it always was.
fn opens_function(tokens: &[Token], indent: usize) -> bool {
    // Back over the head line: `fn name(..) -> T:` then Newline, Indent.
    let Some(newline) = indent.checked_sub(1) else {
        return false;
    };
    if !matches!(tokens[newline].kind, TokenKind::Newline) {
        return false;
    }
    let start = (0..newline)
        .rev()
        .find(|k| starts_line(tokens, *k))
        .unwrap_or(0);
    is_word(tokens.get(start), "def")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tail_of_words_is_a_comment_and_a_tail_of_values_is_not() {
        assert!(reads_as_expression("count"));
        assert!(reads_as_expression("len(xs) + 1"));
        assert!(reads_as_expression("= 2"));
        assert!(
            !reads_as_expression("2"),
            "a number alone is the lexer's own rule"
        );
        assert!(!reads_as_expression("five apples"));
        assert!(!reads_as_expression("it's a comment"));
        assert!(!reads_as_expression("see \"x\""));
        assert!(!reads_as_expression(""));
        assert!(!reads_as_expression("---"));
        assert!(!reads_as_expression("2024-01-01"));
        assert!(!reads_as_expression("3 retries allowed"));
        assert!(reads_as_expression("2 - 1"));
        assert!(!reads_as_expression("see (above"));
        assert!(reads_as_expression("60) + \":\" + two(m % 60)"));
        assert!(!reads_as_expression("\"half\" of it"));
        assert!(!reads_as_expression("\"see the note\""));
        assert!(!reads_as_expression("say \"open"));
        assert!(reads_as_expression("3 for v in vals]"));
        assert!(reads_as_expression("2 if n > 0 else 0"));
        assert!(!reads_as_expression("for the record"));
    }

    #[test]
    fn triple_quoted_text_becomes_one_line_and_later_lines_keep_their_numbers() {
        assert_eq!(join_triple_quotes("x = \"a\"\n"), None);
        let src = "x = \"\"\"One.\n    Two {x}.\"\"\"\nprint(x)\n";
        let joined = join_triple_quotes(src).unwrap();
        assert_eq!(joined, "x = \"One.\\n    Two \\{x\\}.\"\n\nprint(x)\n");
        assert_eq!(joined.lines().count(), src.lines().count());
        // Alone on its line it is a description: nothing to run.
        let src = "fn f():\n    \"\"\"One.\n    Two.\"\"\"  # why\n    return 1\n";
        assert_eq!(
            join_triple_quotes(src).unwrap(),
            "fn f():\n    pass  # why\n\n    return 1\n"
        );
        // Inside brackets it is a value.
        assert_eq!(
            join_triple_quotes("xs = [\n    \"\"\"a\"\"\"\n]\n").unwrap(),
            "xs = [\n    \"a\"\n]\n"
        );
        // A `#` comment and an ordinary string that hold the marks are left alone.
        assert_eq!(join_triple_quotes("# \"\"\" no\nx = 1\n"), None);
    }
}
