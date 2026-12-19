//! Bilingual (Turkish + English) indentation-aware lexer for Ahsare.

use crate::LangError;

/// Bilingual keywords supported interchangeably in English and Turkish.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Keyword {
    Fn,
    Let,
    Var,
    Sync,
    If,
    Else,
    While,
    For,
    Return,
    View,
    Route,
    Model,
    Uses,
    Secret,
    True,
    False,
    And,
    Or,
    Not,
    Print,
}

/// Segment inside a lexed string token.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StrPart {
    /// Literal text.
    Lit(String),
    /// Unparsed expression source inside `{...}` along with its 1-based line number.
    Expr { src: String, line: usize },
}

/// Lexical token kinds.
#[derive(Clone, Debug, PartialEq)]
pub enum TokenKind {
    // Structural / Indentation
    Indent,
    Dedent,
    Newline,
    Eof,

    // Keywords & Identifiers
    Kw(Keyword),
    Ident(String),

    // Literals
    Int(i64),
    Float(f64),
    Str(Vec<StrPart>),

    // Operators & Delimiters
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    PlusEq,
    MinusEq,
    StarEq,
    /// `**`: power.
    StarStar,
    SlashEq,
    PercentEq,
    Eq,
    EqEq,
    BangEq,
    Bang,
    Lt,
    Le,
    Gt,
    Ge,
    AmpAmp,
    PipePipe,
    LParen,
    RParen,
    LBracket,
    RBracket,
    LBrace,
    RBrace,
    Colon,
    Semicolon,
    Comma,
    Dot,
    DotDot,
    Arrow,
    /// `@`: matrix multiplication.
    At,
}

/// A single token with its 1-based source line.
#[derive(Clone, Debug, PartialEq)]
pub struct Token {
    pub kind: TokenKind,
    pub line: usize,
}

/// Whether the text after a `//` reads as the rest of a Python floor division (`// 2`,
/// `// 2)`, `// 10 + 1:`): a number, then only digits, brackets and operators. Such a
/// "comment" after a value is a division written in another language, and silently dropping
/// it would change the result.
fn is_division_tail(rest: &str) -> bool {
    rest.starts_with(|c: char| c.is_ascii_digit())
        && rest
            .chars()
            .all(|c| c.is_ascii_digit() || "_. )]:,+*%".contains(c))
}

/// Tokenizes Ahsare source code with Python-style indentation tracking.
pub fn lex(src: &str) -> Result<Vec<Token>, LangError> {
    LAST_SOURCE.with(|last| {
        let keep = CONTRACT_WORDS.iter().any(|w| src.contains(w));
        *last.borrow_mut() = std::rc::Rc::from(if keep { src } else { "" });
    });
    lex_with_base_line(src, 1, true)
}

/// The words that start a contract line (`requires x > 0`) or an example line, English then
/// Turkish. They are ordinary names everywhere else.
pub(crate) const REQUIRES_WORDS: [&str; 2] = ["requires", "gerektirir"];
/// See [`REQUIRES_WORDS`].
pub(crate) const ENSURES_WORDS: [&str; 2] = ["ensures", "sağlar"];
/// See [`REQUIRES_WORDS`].
pub(crate) const EXAMPLE_WORDS: [&str; 2] = ["example", "örnek"];
/// The words that start a line at the head of a loop body: what every pass keeps true
/// (`invariant lo <= hi`) and an amount that gets smaller on every pass (`decreases hi - lo`).
pub(crate) const INVARIANT_WORDS: [&str; 2] = ["invariant", "değişmez"];
/// See [`INVARIANT_WORDS`].
pub(crate) const DECREASES_WORDS: [&str; 2] = ["decreases", "azalır"];
const CONTRACT_WORDS: [&str; 10] = [
    "requires",
    "gerektirir",
    "ensures",
    "sağlar",
    "example",
    "örnek",
    "invariant",
    "değişmez",
    "decreases",
    "azalır",
];

thread_local! {
    /// The text of the program lexed last on this thread, kept when it has a contract word:
    /// the message of a broken contract line quotes the condition as it was written, and a
    /// token only knows its line.
    static LAST_SOURCE: std::cell::RefCell<std::rc::Rc<str>> =
        std::cell::RefCell::new(std::rc::Rc::from(""));
}

/// The program [`lex`] saw last on this thread (empty when it has no contract word).
pub(crate) fn last_source() -> std::rc::Rc<str> {
    LAST_SOURCE.with(|last| last.borrow().clone())
}

/// Tokenizes an inline expression snippet (e.g. inside `{...}` interpolation) without indentation tokens.
/// Tokenizes source that is not the program being run (the helper functions of
/// `habit_calls.rs`): the program's own text stays the one contract lines are read from.
pub(crate) fn lex_plain(src: &str) -> Result<Vec<Token>, LangError> {
    lex_with_base_line(src, 1, true)
}

pub fn lex_inline_expr(src: &str, base_line: usize) -> Result<Vec<Token>, LangError> {
    lex_with_base_line(src, base_line, false)
}

fn lex_with_base_line(
    src: &str,
    base_line: usize,
    track_indentation: bool,
) -> Result<Vec<Token>, LangError> {
    // A UTF-8 byte-order mark (written by some Windows editors) is not part of the program.
    let src = src.strip_prefix('\u{feff}').unwrap_or(src);
    // `"""text"""` over one or several lines becomes an ordinary one-line string.
    let joined = crate::habits::join_triple_quotes(src);
    let src = joined.as_deref().unwrap_or(src);
    let mut tokens = Vec::new();
    let mut indent_stack: Vec<usize> = vec![0];
    let mut paren_depth: usize = 0;

    let lines: Vec<&str> = src.split('\n').collect();

    for (idx, raw_line) in lines.iter().enumerate() {
        let line_no = base_line + idx;
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);

        let chars: Vec<char> = line.chars().collect();
        let mut pos = 0;
        let mut indent = 0usize;

        while pos < chars.len() {
            match chars[pos] {
                ' ' => {
                    indent += 1;
                    pos += 1;
                }
                '\t' => {
                    indent += 4;
                    pos += 1;
                }
                _ => break,
            }
        }

        // Skip blank lines or comment-only lines (`# ...` or `// ...`).
        if pos >= chars.len()
            || chars[pos] == '#'
            || (chars[pos] == '/' && pos + 1 < chars.len() && chars[pos + 1] == '/')
        {
            continue;
        }

        if track_indentation && paren_depth == 0 {
            let current_indent = *indent_stack.last().unwrap_or(&0);
            if indent > current_indent {
                indent_stack.push(indent);
                tokens.push(Token {
                    kind: TokenKind::Indent,
                    line: line_no,
                });
            } else if indent < current_indent {
                while indent < *indent_stack.last().unwrap_or(&0) {
                    indent_stack.pop();
                    tokens.push(Token {
                        kind: TokenKind::Dedent,
                        line: line_no,
                    });
                }
                if *indent_stack.last().unwrap_or(&0) != indent {
                    return Err(LangError::LexError {
                        line: line_no,
                        msg: format!("Inconsistent indentation (got {indent} spaces)"),
                    });
                }
            }
        }

        let line_start_tok_count = tokens.len();

        while pos < chars.len() {
            let ch = chars[pos];

            if ch == ' ' || ch == '\t' {
                pos += 1;
                continue;
            }

            // Line comments
            if ch == '#' || (ch == '/' && pos + 1 < chars.len() && chars[pos + 1] == '/') {
                if ch == '/' {
                    let after_value = tokens.last().is_some_and(|t| {
                        t.line == line_no
                            && matches!(
                                t.kind,
                                TokenKind::Int(_)
                                    | TokenKind::Float(_)
                                    | TokenKind::Ident(_)
                                    | TokenKind::RParen
                                    | TokenKind::RBracket
                            )
                    });
                    let rest: String = chars[pos + 2..].iter().collect();
                    // What follows a `#` is a comment either way.
                    let rest = rest.split('#').next().unwrap_or("");
                    // After a value, `//` followed by what reads as the rest of an
                    // expression is the floor division of other languages (`n // 2`,
                    // `total // count`, `x //= 2`). The token pass decides with the names
                    // the program binds whether a tail made of words is one (`crate::habits`).
                    if after_value
                        && (is_division_tail(rest.trim())
                            || crate::habits::reads_as_expression(rest.trim()))
                    {
                        tokens.push(Token {
                            kind: TokenKind::Ident(crate::habits::FLOOR_DIV.to_string()),
                            line: line_no,
                        });
                        pos += 2;
                        continue;
                    }
                }
                break;
            }

            match ch {
                '(' => {
                    paren_depth += 1;
                    tokens.push(Token {
                        kind: TokenKind::LParen,
                        line: line_no,
                    });
                    pos += 1;
                }
                ')' => {
                    paren_depth = paren_depth.saturating_sub(1);
                    tokens.push(Token {
                        kind: TokenKind::RParen,
                        line: line_no,
                    });
                    pos += 1;
                }
                '[' => {
                    paren_depth += 1;
                    tokens.push(Token {
                        kind: TokenKind::LBracket,
                        line: line_no,
                    });
                    pos += 1;
                }
                ']' => {
                    paren_depth = paren_depth.saturating_sub(1);
                    tokens.push(Token {
                        kind: TokenKind::RBracket,
                        line: line_no,
                    });
                    pos += 1;
                }
                '{' => {
                    paren_depth += 1;
                    tokens.push(Token {
                        kind: TokenKind::LBrace,
                        line: line_no,
                    });
                    pos += 1;
                }
                '}' => {
                    paren_depth = paren_depth.saturating_sub(1);
                    tokens.push(Token {
                        kind: TokenKind::RBrace,
                        line: line_no,
                    });
                    pos += 1;
                }
                ':' => {
                    tokens.push(Token {
                        kind: TokenKind::Colon,
                        line: line_no,
                    });
                    pos += 1;
                }
                ';' => {
                    tokens.push(Token {
                        kind: TokenKind::Semicolon,
                        line: line_no,
                    });
                    pos += 1;
                }
                ',' => {
                    tokens.push(Token {
                        kind: TokenKind::Comma,
                        line: line_no,
                    });
                    pos += 1;
                }
                '.' => {
                    if pos + 1 < chars.len() && chars[pos + 1] == '.' {
                        tokens.push(Token {
                            kind: TokenKind::DotDot,
                            line: line_no,
                        });
                        pos += 2;
                    } else {
                        tokens.push(Token {
                            kind: TokenKind::Dot,
                            line: line_no,
                        });
                        pos += 1;
                    }
                }
                '+' => {
                    if pos + 1 < chars.len() && chars[pos + 1] == '=' {
                        tokens.push(Token {
                            kind: TokenKind::PlusEq,
                            line: line_no,
                        });
                        pos += 2;
                    } else {
                        tokens.push(Token {
                            kind: TokenKind::Plus,
                            line: line_no,
                        });
                        pos += 1;
                    }
                }
                '-' => {
                    if pos + 1 < chars.len() && chars[pos + 1] == '=' {
                        tokens.push(Token {
                            kind: TokenKind::MinusEq,
                            line: line_no,
                        });
                        pos += 2;
                    } else if pos + 1 < chars.len() && chars[pos + 1] == '>' {
                        tokens.push(Token {
                            kind: TokenKind::Arrow,
                            line: line_no,
                        });
                        pos += 2;
                    } else {
                        tokens.push(Token {
                            kind: TokenKind::Minus,
                            line: line_no,
                        });
                        pos += 1;
                    }
                }
                '*' => {
                    if pos + 1 < chars.len() && chars[pos + 1] == '=' {
                        tokens.push(Token {
                            kind: TokenKind::StarEq,
                            line: line_no,
                        });
                        pos += 2;
                    } else if pos + 1 < chars.len() && chars[pos + 1] == '*' {
                        tokens.push(Token {
                            kind: TokenKind::StarStar,
                            line: line_no,
                        });
                        pos += 2;
                    } else {
                        tokens.push(Token {
                            kind: TokenKind::Star,
                            line: line_no,
                        });
                        pos += 1;
                    }
                }
                '/' => {
                    if pos + 1 < chars.len() && chars[pos + 1] == '=' {
                        tokens.push(Token {
                            kind: TokenKind::SlashEq,
                            line: line_no,
                        });
                        pos += 2;
                    } else {
                        tokens.push(Token {
                            kind: TokenKind::Slash,
                            line: line_no,
                        });
                        pos += 1;
                    }
                }
                '%' => {
                    if pos + 1 < chars.len() && chars[pos + 1] == '=' {
                        tokens.push(Token {
                            kind: TokenKind::PercentEq,
                            line: line_no,
                        });
                        pos += 2;
                    } else {
                        tokens.push(Token {
                            kind: TokenKind::Percent,
                            line: line_no,
                        });
                        pos += 1;
                    }
                }
                '@' => {
                    tokens.push(Token {
                        kind: TokenKind::At,
                        line: line_no,
                    });
                    pos += 1;
                }
                '\'' => {
                    // Single-quoted raw string: no escapes, no interpolation, one line.
                    let start = pos + 1;
                    let mut end = start;
                    while end < chars.len() && chars[end] != '\'' && chars[end] != '\n' {
                        end += 1;
                    }
                    if end >= chars.len() || chars[end] != '\'' {
                        return Err(LangError::LexError {
                            line: line_no,
                            msg: "Unterminated single-quoted string".into(),
                        });
                    }
                    let text: String = chars[start..end].iter().collect();
                    let parts = if text.is_empty() {
                        Vec::new()
                    } else {
                        vec![StrPart::Lit(text)]
                    };
                    tokens.push(Token {
                        kind: TokenKind::Str(parts),
                        line: line_no,
                    });
                    pos = end + 1;
                }
                '=' => {
                    if pos + 1 < chars.len() && chars[pos + 1] == '=' {
                        tokens.push(Token {
                            kind: TokenKind::EqEq,
                            line: line_no,
                        });
                        pos += 2;
                    } else {
                        tokens.push(Token {
                            kind: TokenKind::Eq,
                            line: line_no,
                        });
                        pos += 1;
                    }
                }
                '!' => {
                    if pos + 1 < chars.len() && chars[pos + 1] == '=' {
                        tokens.push(Token {
                            kind: TokenKind::BangEq,
                            line: line_no,
                        });
                        pos += 2;
                    } else {
                        tokens.push(Token {
                            kind: TokenKind::Bang,
                            line: line_no,
                        });
                        pos += 1;
                    }
                }
                '<' => {
                    if pos + 1 < chars.len() && chars[pos + 1] == '=' {
                        tokens.push(Token {
                            kind: TokenKind::Le,
                            line: line_no,
                        });
                        pos += 2;
                    } else {
                        tokens.push(Token {
                            kind: TokenKind::Lt,
                            line: line_no,
                        });
                        pos += 1;
                    }
                }
                '>' => {
                    if pos + 1 < chars.len() && chars[pos + 1] == '=' {
                        tokens.push(Token {
                            kind: TokenKind::Ge,
                            line: line_no,
                        });
                        pos += 2;
                    } else {
                        tokens.push(Token {
                            kind: TokenKind::Gt,
                            line: line_no,
                        });
                        pos += 1;
                    }
                }
                '&' => {
                    if pos + 1 < chars.len() && chars[pos + 1] == '&' {
                        tokens.push(Token {
                            kind: TokenKind::AmpAmp,
                            line: line_no,
                        });
                        pos += 2;
                    } else {
                        return Err(LangError::LexError {
                            line: line_no,
                            msg: "Unexpected `&` (use `and` / `ve` or `&&`)".into(),
                        });
                    }
                }
                '|' => {
                    if pos + 1 < chars.len() && chars[pos + 1] == '|' {
                        tokens.push(Token {
                            kind: TokenKind::PipePipe,
                            line: line_no,
                        });
                        pos += 2;
                    } else {
                        // `case 1 | 2:` in a `match` block: the alternatives of one case.
                        if matches!(
                            tokens.get(line_start_tok_count).map(|t| &t.kind),
                            Some(TokenKind::Ident(w)) if w == "case"
                        ) {
                            tokens.push(Token {
                                kind: TokenKind::Ident(crate::habits::CASE_OR.to_string()),
                                line: line_no,
                            });
                            pos += 1;
                            continue;
                        }
                        return Err(LangError::LexError {
                            line: line_no,
                            msg: "Unexpected `|` (use `or` / `veya` or `||`)".into(),
                        });
                    }
                }
                '"' => {
                    let (parts, next_pos) = lex_string(&chars, pos + 1, line_no, '"', false)?;
                    tokens.push(Token {
                        kind: TokenKind::Str(parts),
                        line: line_no,
                    });
                    pos = next_pos;
                }
                c if c.is_ascii_digit() => {
                    let (tok, next_pos) = lex_number(&chars, pos, line_no)?;
                    tokens.push(tok);
                    pos = next_pos;
                }
                c if is_ident_start(c) => {
                    let start = pos;
                    pos += 1;
                    while pos < chars.len() && is_ident_continue(chars[pos]) {
                        pos += 1;
                    }
                    let word: String = chars[start..pos].iter().collect();
                    // `f"{name}"` / `f'{name}'`: the prefix another language needs for what
                    // every Ahsare string does. In such a string `{{` and `}}` are braces.
                    if matches!(word.as_str(), "f" | "F" | "rf" | "fr")
                        && pos < chars.len()
                        && (chars[pos] == '"' || chars[pos] == '\'')
                    {
                        let (parts, next_pos) =
                            lex_string(&chars, pos + 1, line_no, chars[pos], true)?;
                        tokens.push(Token {
                            kind: TokenKind::Str(parts),
                            line: line_no,
                        });
                        pos = next_pos;
                        continue;
                    }
                    let kind = match keyword_from_str(&word) {
                        // `model`, `view` and `route` open a declaration only as the first
                        // word of a line with a name (or a view's title) after them. Anywhere
                        // else they are ordinary names: `model = load()`, `route["id"]`.
                        Some(kw @ (Keyword::Model | Keyword::View | Keyword::Route))
                            if !(tokens.len() == line_start_tok_count
                                && declaration_follows(&chars, pos, kw == Keyword::View)) =>
                        {
                            TokenKind::Ident(word)
                        }
                        Some(kw) => TokenKind::Kw(kw),
                        None => TokenKind::Ident(word),
                    };
                    tokens.push(Token {
                        kind,
                        line: line_no,
                    });
                }
                other => {
                    return Err(LangError::LexError {
                        line: line_no,
                        msg: if other == '?' {
                            "Unexpected character `?`. Hint: a conditional value is `a if cond else b`".to_string()
                        } else {
                            format!("Unexpected character `{other}`")
                        },
                    });
                }
            }
        }

        if track_indentation && paren_depth == 0 && tokens.len() > line_start_tok_count {
            tokens.push(Token {
                kind: TokenKind::Newline,
                line: line_no,
            });
        }
    }

    if track_indentation {
        let eof_line = base_line + lines.len().saturating_sub(1);
        while indent_stack.len() > 1 {
            indent_stack.pop();
            tokens.push(Token {
                kind: TokenKind::Dedent,
                line: eof_line,
            });
        }
    }

    tokens.push(Token {
        kind: TokenKind::Eof,
        line: base_line + lines.len().saturating_sub(1),
    });
    Ok(tokens)
}

fn is_ident_start(ch: char) -> bool {
    ch.is_alphabetic() || ch == '_'
}

fn is_ident_continue(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

/// Whether what follows a declaration word (after blanks) can be the declared thing: a name
/// or a quoted title, and for a view also the `:` of a view without either (`view:`).
fn declaration_follows(chars: &[char], mut pos: usize, colon_too: bool) -> bool {
    let blanks = pos;
    while pos < chars.len() && (chars[pos] == ' ' || chars[pos] == '\t') {
        pos += 1;
    }
    match chars.get(pos) {
        Some(':') => colon_too,
        Some(c) => pos > blanks && (is_ident_start(*c) || *c == '"'),
        None => false,
    }
}

fn keyword_from_str(word: &str) -> Option<Keyword> {
    match word {
        "fn" | "işlev" => Some(Keyword::Fn),
        "let" | "tanım" => Some(Keyword::Let),
        "var" | "değişken" => Some(Keyword::Var),
        "sync" | "eşzamanlı" => Some(Keyword::Sync),
        "if" | "eğer" => Some(Keyword::If),
        "else" | "değilse" => Some(Keyword::Else),
        "while" | "döngü" => Some(Keyword::While),
        "for" | "için" => Some(Keyword::For),
        "return" | "döndür" => Some(Keyword::Return),
        "view" | "ekran" => Some(Keyword::View),
        "route" | "rota" => Some(Keyword::Route),
        "model" | "yapı" => Some(Keyword::Model),
        "uses" | "yetki" => Some(Keyword::Uses),
        "secret" | "gizli" => Some(Keyword::Secret),
        "true" | "doğru" => Some(Keyword::True),
        "false" | "yanlış" => Some(Keyword::False),
        "and" | "ve" => Some(Keyword::And),
        "or" | "veya" => Some(Keyword::Or),
        "not" | "değil" => Some(Keyword::Not),
        "print" | "println" | "yaz" => Some(Keyword::Print),
        _ => None,
    }
}

fn lex_number(chars: &[char], start: usize, line_no: usize) -> Result<(Token, usize), LangError> {
    let mut pos = start;
    let mut raw = String::new();
    let mut is_float = false;

    while pos < chars.len() {
        let c = chars[pos];
        if c.is_ascii_digit() {
            raw.push(c);
            pos += 1;
        } else if c == '_' {
            pos += 1;
        } else if c == '.' && !is_float && pos + 1 < chars.len() && chars[pos + 1].is_ascii_digit()
        {
            is_float = true;
            raw.push('.');
            pos += 1;
        } else {
            break;
        }
    }
    // `1e3`, `2.5E-4`: an exponent makes the literal a float. It needs a digit after the
    // `e` (and its sign), so a name that follows a number is still a name.
    if pos < chars.len() && (chars[pos] == 'e' || chars[pos] == 'E') {
        let signed = matches!(chars.get(pos + 1), Some('+' | '-'));
        let digits = pos + 1 + usize::from(signed);
        if chars.get(digits).is_some_and(char::is_ascii_digit) {
            is_float = true;
            raw.push('e');
            if signed {
                raw.push(chars[pos + 1]);
            }
            pos = digits;
            while pos < chars.len() && (chars[pos].is_ascii_digit() || chars[pos] == '_') {
                if chars[pos] != '_' {
                    raw.push(chars[pos]);
                }
                pos += 1;
            }
        }
    }

    if is_float {
        let val = raw.parse::<f64>().map_err(|e| LangError::LexError {
            line: line_no,
            msg: format!("Invalid float literal `{raw}`: {e}"),
        })?;
        if !val.is_finite() {
            return Err(LangError::LexError {
                line: line_no,
                msg: "Float literal is out of range".into(),
            });
        }
        Ok((
            Token {
                kind: TokenKind::Float(val),
                line: line_no,
            },
            pos,
        ))
    } else {
        let val = raw.parse::<i64>().map_err(|e| LangError::LexError {
            line: line_no,
            msg: format!("Invalid integer literal `{raw}`: {e}"),
        })?;
        Ok((
            Token {
                kind: TokenKind::Int(val),
                line: line_no,
            },
            pos,
        ))
    }
}

/// Lexes a string up to its closing `quote`. `prefixed` is a string written with the `f`
/// prefix of another language, where a doubled brace is a brace.
fn lex_string(
    chars: &[char],
    mut pos: usize,
    line_no: usize,
    quote: char,
    prefixed: bool,
) -> Result<(Vec<StrPart>, usize), LangError> {
    let mut parts = Vec::new();
    let mut current_lit = String::new();

    while pos < chars.len() {
        let c = chars[pos];
        match c {
            c if c == quote => {
                if !current_lit.is_empty() {
                    parts.push(StrPart::Lit(current_lit));
                }
                return Ok((parts, pos + 1));
            }
            '{' | '}' if prefixed && chars.get(pos + 1) == Some(&c) => {
                current_lit.push(c);
                pos += 2;
            }
            '}' if prefixed => {
                current_lit.push('}');
                pos += 1;
            }
            '\\' => {
                pos += 1;
                if pos >= chars.len() {
                    return Err(LangError::LexError {
                        line: line_no,
                        msg: "Unterminated escape sequence in string".into(),
                    });
                }
                let esc = chars[pos];
                match esc {
                    'n' => current_lit.push('\n'),
                    't' => current_lit.push('\t'),
                    'r' => current_lit.push('\r'),
                    '\\' => current_lit.push('\\'),
                    '"' => current_lit.push('"'),
                    '\'' => current_lit.push('\''),
                    '{' => current_lit.push('{'),
                    '}' => current_lit.push('}'),
                    other => {
                        return Err(LangError::LexError {
                            line: line_no,
                            msg: format!("Unknown escape sequence `\\{other}`"),
                        });
                    }
                }
                pos += 1;
            }
            '{' => {
                if !current_lit.is_empty() {
                    parts.push(StrPart::Lit(std::mem::take(&mut current_lit)));
                }
                pos += 1;
                let expr_start = pos;
                let mut brace_depth = 1usize;
                let mut in_nested_str = false;
                let mut in_raw_str = false;
                while pos < chars.len() && brace_depth > 0 {
                    let ic = chars[pos];
                    if in_raw_str {
                        if ic == '\'' {
                            in_raw_str = false;
                        }
                    } else if in_nested_str {
                        if ic == '\\' && pos + 1 < chars.len() {
                            pos += 2;
                            continue;
                        }
                        if ic == '"' {
                            in_nested_str = false;
                        }
                    } else {
                        match ic {
                            '"' => in_nested_str = true,
                            '\'' => in_raw_str = true,
                            '{' => brace_depth += 1,
                            '}' => {
                                brace_depth -= 1;
                                if brace_depth == 0 {
                                    break;
                                }
                            }
                            _ => {}
                        }
                    }
                    pos += 1;
                }
                if brace_depth != 0 {
                    return Err(LangError::LexError {
                        line: line_no,
                        msg: "Unterminated `{...}` interpolation in string".into(),
                    });
                }
                let expr_src: String = chars[expr_start..pos].iter().collect();
                parts.push(StrPart::Expr {
                    src: expr_src,
                    line: line_no,
                });
                pos += 1; // skip '}'
            }
            other => {
                current_lit.push(other);
                pos += 1;
            }
        }
    }

    Err(LangError::LexError {
        line: line_no,
        msg: "Unterminated string literal".into(),
    })
}
