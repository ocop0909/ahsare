//! One-line suggestions for errors that usually come from another language's habits.
//!
//! A model that writes Ahsare has seen far more Python and JavaScript, so its first mistakes
//! are predictable: `def`, `True`, `range(n)`, `xs.length`, `f"..."`. Each hint names the
//! Ahsare spelling, so the next attempt is right and no documentation has to be loaded.
//!
//! - A syntax error carries its hint in the message ([`explain_parse_error`]).
//! - An unknown name, a missing method and a few type errors get a `help` line in the
//!   diagnostic and in the JSON check report ([`hint`]). Their messages stay as they are,
//!   because every engine prints the same first line.

use crate::error::LangError;
use crate::lexer::{Keyword, Token, TokenKind};

/// The hint for an error whose text is fixed by the engines, if it has one.
pub(crate) fn hint(err: &LangError) -> Option<&'static str> {
    match err {
        LangError::UnknownSymbol(name) => symbol_hint(name),
        LangError::RuntimeError(msg) => message_hint(msg),
        _ => None,
    }
}

/// Adds the hint for a syntax error to its message. `tokens` are the tokens of the program.
pub(crate) fn explain_parse_error(err: LangError, tokens: &[Token], python: bool) -> LangError {
    let LangError::ParseError { line, msg } = err else {
        return err;
    };
    let on_line: Vec<&TokenKind> = tokens
        .iter()
        .filter(|t| t.line == line)
        .map(|t| &t.kind)
        .filter(|k| !matches!(k, TokenKind::Indent | TokenKind::Dedent))
        .collect();
    if python {
        let msg = match missing_module(&on_line) {
            Some(module) => format!("Ahsare has no module `{module}`. {PYTHON_GOES_ON}"),
            None => format!("{msg}. {PYTHON_GOES_ON}"),
        };
        return LangError::ParseError { line, msg };
    }
    let msg = match parse_hint(&msg, &on_line) {
        Some(h) => format!("{msg}. {h}"),
        None => msg,
    };
    LangError::ParseError { line, msg }
}

/// What follows an error in a program read by Python's rules. The spellings below are the
/// other language's: to a Python program they are wrong, and whoever reads them goes on to
/// read a guide they have no use for.
const PYTHON_GOES_ON: &str =
    "Write this part another way; the rest of the file stays plain Python (no guide to read)";

/// [`PYTHON_GOES_ON`] for a name nothing stands behind.
pub(crate) const PYTHON_NAME: &str = "it is given no value here, or it is a part of Python that Ahsare lacks: write this line another way; the rest of the file stays plain Python (no guide to read)";

/// The module of an `import` the parser could not read.
fn missing_module(ks: &[&TokenKind]) -> Option<String> {
    let word = |i: usize| match ks.get(i) {
        Some(TokenKind::Ident(s)) => Some(s.as_str()),
        _ => None,
    };
    if !matches!(word(0), Some("import" | "from")) {
        return None;
    }
    let mut out = word(1)?.to_string();
    let mut i = 2;
    while let (Some(TokenKind::Dot), Some(next)) = (ks.get(i), word(i + 1)) {
        out.push('.');
        out.push_str(next);
        i += 2;
    }
    Some(out)
}

fn parse_hint(msg: &str, ks: &[&TokenKind]) -> Option<&'static str> {
    let word_at = |i: usize, words: &[&str]| matches!(ks.get(i), Some(TokenKind::Ident(s)) if words.contains(&s.as_str()));
    let has_word = |word: &str| {
        ks.iter()
            .any(|k| matches!(k, TokenKind::Ident(s) if s == word))
    };
    let pair = |a: &dyn Fn(&TokenKind) -> bool, b: &dyn Fn(&TokenKind) -> bool| {
        ks.windows(2).any(|w| a(w[0]) && b(w[1]))
    };
    let names_something = matches!(ks.get(1), Some(TokenKind::Ident(_)));
    let starts_with = |k: Keyword| matches!(ks.first(), Some(TokenKind::Kw(f)) if *f == k);

    if word_at(0, &["def", "function", "func", "fun"]) && names_something {
        return Some("Hint: a function starts with `fn`: `fn name(a, b):`, or `name(a, b) = expr` on one line");
    }
    if word_at(0, &["class", "struct", "record", "type"]) && names_something {
        return Some("Hint: a record is declared with `model Name(field, field)`");
    }
    if word_at(0, &["import", "from", "using", "require", "include"]) && names_something {
        return Some("Hint: `import` takes a file path in quotes (`import \"lib/geo\"`); the math, text and list functions are built in and need no import");
    }
    if word_at(0, &["switch", "match", "case"]) {
        return Some("Hint: there is no `match`: use `if` / `elif` / `else`");
    }
    if word_at(0, &["global", "nonlocal"]) {
        return Some("Hint: a function already sees the script's names; `total += x` updates one, and a name declared with `var` at the top can be assigned");
    }
    if word_at(0, &["del"]) {
        return Some(
            "Hint: remove with a method: `xs.pop(i)`, `xs.remove(value)`, `m.remove(key)`",
        );
    }
    if word_at(0, &["assert"]) {
        return Some("Hint: there is no `assert`: state it as a contract line at the top of the function (`requires cond` for what the caller owes, `ensures cond` for what the function promises), or write `if not cond: raise \"message\"`");
    }
    if word_at(
        0,
        &[
            "requires",
            "gerektirir",
            "ensures",
            "sağlar",
            "example",
            "örnek",
        ],
    ) {
        return Some("Hint: `requires`, `ensures` and `example` lines stand at the top of a block function's body, before its first statement, one condition per line");
    }
    if has_word("lambda")
        || pair(&|a| matches!(a, TokenKind::Eq), &|b| {
            matches!(b, TokenKind::Gt)
        })
    {
        return Some("Hint: there are no anonymous functions: use `[expr for x in xs]`, `xs where cond` and `xs by key` (the element is `it`) or a named function");
    }
    if pair(&|a| matches!(a, TokenKind::Plus), &|b| {
        matches!(b, TokenKind::Plus)
    }) {
        return Some("Hint: there is no `++`: write `x += 1`");
    }
    if matches!(
        ks,
        [.., TokenKind::Minus, TokenKind::Minus, TokenKind::Newline]
    ) || matches!(ks, [.., TokenKind::Minus, TokenKind::Minus])
    {
        return Some("Hint: there is no `--`: write `x -= 1`");
    }
    if starts_with(Keyword::For) && matches!(ks.get(1), Some(TokenKind::LParen)) {
        return Some(
            "Hint: a counting loop is `for i in 0..n:` (the end is excluded) or `for i in 1 to n:`",
        );
    }
    if starts_with(Keyword::Else) && matches!(ks.get(1), Some(TokenKind::Kw(Keyword::If))) {
        return Some("Hint: write `elif cond:` instead of `else if`");
    }
    if starts_with(Keyword::Print) && msg.starts_with("Expected `(`") {
        return Some(
            "Hint: `print` is a function: `print(a, b)`; a line that is only a value prints it too",
        );
    }
    if starts_with(Keyword::Fn) && msg.starts_with("Expected `)`, found Eq") {
        return Some("Hint: parameters have no default values: pass every argument");
    }
    if msg.contains("found LBrace") && msg.starts_with("Expected `:`") {
        return Some("Hint: a block starts with `:` and an indented body; there are no braces");
    }
    if msg.contains("found Ident(\"then\")") || msg.contains("found Ident(\"do\")") {
        return Some("Hint: a block starts with `:` (`if cond:`) and an indented body");
    }
    if msg.contains("found Ident(\"as\")") && word_at(0, &["except", "yakala"]) {
        return Some("Hint: write `except e:`; `e` is the error message as text, and there are no exception types");
    }
    if msg.contains("found Ident(\"is\")") {
        return Some("Hint: compare with `==` and `!=`; there is no `is`");
    }
    if pair(
        &|a| matches!(a, TokenKind::Ident(s) if s == "f" || s == "F"),
        &|b| matches!(b, TokenKind::Str(_)),
    ) {
        return Some(
            "Hint: a string interpolates without a prefix: `\"{name}\"`, not `f\"{name}\"`",
        );
    }
    if msg.contains("top-level token Kw(Return)") {
        return Some("Hint: `return` belongs inside a function; a script ends at its last line");
    }
    if matches!(ks, [TokenKind::Ident(_), TokenKind::Colon, ..]) && msg.contains("found Colon") {
        return Some("Hint: annotate with `let x: Int = 3`; the types are `Int`, `Float`, `Bool` and `String`");
    }
    None
}

fn symbol_hint(name: &str) -> Option<&'static str> {
    Some(match name {
        "True" | "False" | "TRUE" | "FALSE" => "write `true` / `false` in lower case (`doğru` / `yanlış`)",
        "None" | "null" | "nil" | "undefined" | "NULL" => "there is no null value: give a fallback with `a else b`, or use a value such as `-1` or `\"\"`",
        "range" | "xrange" => "write a range as `0..n` (the end is excluded) or `1 to n` (the end is included)",
        "dict" | "list" | "tuple" | "Map" | "List" | "Array" => "write the literal: `[]` is an empty list and `{}` an empty map",
        "set" | "Set" => "there are no sets: keep a list and test with `v in xs`, or use the keys of a map",
        "math" | "Math" => "the math functions are built in: `sqrt(x)`, `floor(x)`, `ceil(x)`, `round(x, 2)`, `abs(x)`, `x ** y`",
        "self" | "this" => "a method reads and updates its fields by their plain names",
        "it" => "`it` is the current element inside `xs where cond` and inside a nameless loop `for xs:`",
        "read_line" | "readline" | "stdin" => "a line of standard input is `input()`, all of it `sys.stdin.read()`; a file is read with `open(path).read()`",
        "sys" | "os" => "of `sys` and `os` a program has `sys.argv`, `sys.exit(n)`, `sys.stdin`, `sys.stdout.write(text)` and `os.path.exists(path)`",
        "input" => "`input()` takes no argument or one, the prompt",
        "console" | "println" | "printf" | "puts" | "echo" | "printn" => "print with `print(a, b)`; a line that is only a value prints it too",
        "format" | "sprintf" => "interpolate instead: `\"{name}: {round(value, 2)}\"`",
        "string" | "String" | "toString" | "repr" => "`str(x)` turns a value into text, and `\"{x}\"` interpolates it",
        "length" | "size" | "count" => "`len(x)` or `x.len` gives the number of elements; `x.count(v)` counts one value",
        "map" | "filter" | "reduce" | "forEach" => "functions are not values: use `[f(x) for x in xs]`, `xs where cond` or `sum(xs)`",
        "isinstance" | "typeof" => "`type(x)` gives the type name as text: `type(x) == \"Int\"`",
        "ValueError" | "Exception" | "Error" | "KeyError" | "TypeError" | "RuntimeError" | "IndexError" => "there are no exception types: `raise \"message\"` raises, and `except e:` binds the message",
        "elif" | "elsif" | "elseif" => "write `elif cond:` on the line after the `if` block, at the same indentation",
        "append" | "push" => "append with the method: `xs.push(v)`",
        "pass" | "geç" => "`pass` stands alone on its line; here it is used as a name",
        "result" | "sonuç" => "`result` is the returned value inside an `ensures` line; elsewhere it is an ordinary name that must be assigned first",
        "old" | "eski" => "`old(x)` is the value `x` had when the function was entered; it is known only inside an `ensures` line",
        "requires" | "gerektirir" | "ensures" | "sağlar" | "example" | "örnek" => "a contract line stands at the top of a function body: `requires cond`, `ensures cond`, `example f(1) == 2`",
        _ => return None,
    })
}

/// The hint for a type name borrowed from another language (`int`, `str`).
pub(crate) fn type_hint(name: &str) -> &'static str {
    match name {
        "int" | "float" | "bool" | "str" | "string" | "Str" | "Integer" | "Boolean" | "Double"
        | "list" | "dict" => ". Hint: type names are capitalised: `Int`, `Float`, `Bool`, `String`",
        _ => "",
    }
}

/// The name between the first pair of backticks after `prefix`, when `msg` starts with it.
fn quoted_after<'a>(msg: &'a str, prefix: &str) -> Option<&'a str> {
    let rest = msg.split_once(prefix)?.1;
    rest.split_once('`').map(|(name, _)| name)
}

fn message_hint(msg: &str) -> Option<&'static str> {
    if msg.starts_with(crate::error::REQUIRES_FAILED) {
        return Some("the call on the marked line passes a value the function does not accept: fix the call, or test the value before it. No `try` and no `else` takes this error");
    }
    if msg.starts_with(crate::error::INVARIANT_FAILED) {
        return Some("the loop's own `invariant` line does not hold at the head of this pass (or where the loop ended): the pass before it broke it, or the loop was reached with it already false");
    }
    if msg.starts_with(crate::error::DECREASES_FAILED) {
        return Some("a `decreases` line names an amount that is 0 or more and gets smaller on every pass; here it did not, so nothing shows that the loop ends");
    }
    if msg.starts_with(crate::error::ENSURES_FAILED) {
        return Some("the function returned something its own `ensures` line rules out: the fault is in its body (the marked line is where it returned), not in the caller");
    }
    if let Some(method) = quoted_after(msg, "has no method `.") {
        return member_hint(method.trim_end_matches("()"));
    }
    if let Some(field) = quoted_after(msg, "Cannot access field `") {
        return member_hint(field);
    }
    if msg.starts_with("Method `.get()` expects 2") {
        return Some(
            "`m.get(key, default)` takes the default too; `m[key] else default` does the same",
        );
    }
    if msg == "Cannot apply `+` to String and Int"
        || msg == "Cannot apply `+` to Int and String"
        || msg == "Cannot apply `+` to String and Float"
        || msg == "Cannot apply `+` to Float and String"
    {
        return Some("convert the number first, `str(n)`, or interpolate: `\"{text}{n}\"`");
    }
    None
}

/// A method or property name from another language, and its Ahsare spelling.
fn member_hint(name: &str) -> Option<&'static str> {
    Some(match name {
        "length" | "size" | "Length" => "use `len(x)` or `x.len`",
        "strip" | "lstrip" | "rstrip" | "trimEnd" | "trimStart" => {
            "`text.trim` removes the spaces at both ends"
        }
        "add" | "push_back" | "addLast" => "`xs.push(v)` appends a value",
        "extend" | "concat" | "addAll" => "join two lists with `+`: `xs = xs + ys`",
        "has" | "has_key" | "includes" | "include" | "containsKey" => {
            "use `x.contains(v)` or `v in x`"
        }
        "toUpperCase" | "to_upper" | "upcase" | "toUpper" => "use `text.upper`",
        "toLowerCase" | "to_lower" | "downcase" | "toLower" => "use `text.lower`",
        "startsWith" => "use `text.starts_with(part)`",
        "endsWith" => "use `text.ends_with(part)`",
        "indexOf" | "index_of" => "`text.find(part)` and `xs.index(v)` give the position, or -1",
        "substring" | "substr" => "slice with a range: `text[a..b]`",
        "map" | "filter" | "reduce" | "forEach" | "each" => {
            "functions are not values: use `[f(x) for x in xs]`, `xs where cond` or `for x in xs:`"
        }
        "toString" | "to_string" | "to_s" => "use `str(x)`, or interpolate with `\"{x}\"`",
        "format" => "interpolate instead: `\"{name}: {value}\"`",
        "splitlines" => "use `text.lines`",
        "delete" | "del" | "erase" | "discard" | "unset" => {
            "use `m.remove(key)` or `xs.remove(value)`"
        }
        "first" | "head" => "use `xs[0]`",
        "last" => "use `xs[-1]`",
        "isEmpty" | "is_empty" | "empty" => "an empty list, map or text is false: `if not xs:`",
        "items" | "entries" => "`for key, value in m:` walks a map",
        "sorted_by" | "sort_by" | "sortBy" => {
            "`sorted` orders numbers, texts and lists of them: sort `[key, value]` pairs"
        }
        "isdigit" | "isnumeric" => {
            "`int(text) else -1` converts, with a fallback when the text is not a number"
        }
        "title" | "capitalize" => "combine `text[0..1].upper` with `text[1:]`",
        _ => return None,
    })
}
