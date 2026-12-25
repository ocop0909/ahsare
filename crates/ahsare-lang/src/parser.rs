//! Indentation- and colon-driven recursive-descent parser for bilingual Ahsare.

use crate::ast::*;
use crate::desugar::{MethodDecl, ENSURES_MARK, REQUIRES_MARK, SHOW_MARK};
use crate::lexer::{
    lex_inline_expr, Keyword, StrPart, Token, TokenKind, DECREASES_WORDS, ENSURES_WORDS,
    EXAMPLE_WORDS, INVARIANT_WORDS, REQUIRES_WORDS,
};
use crate::stdlib;
use crate::value::resolve_unit_name;
use crate::LangError;
use ahsare_ast::{CapabilityMask, DimVec};

/// What a line or a loop gives several parts of a value to.
enum Pattern {
    Place(Expr),
    /// `*rest`.
    Rest(Expr),
    Many(Vec<Pattern>),
}

/// The names of a pattern in a comprehension, each with the expression that reads its part.
fn named_parts(p: &Pattern, value: Expr, line: usize, out: &mut Vec<(String, Expr)>) {
    match p {
        Pattern::Place(Expr::Var(name, _)) => out.push((name.clone(), value)),
        Pattern::Place(_) | Pattern::Rest(_) => {}
        Pattern::Many(all) => {
            let rest = all.iter().position(|p| matches!(p, Pattern::Rest(_)));
            let n = all.len() as i64;
            for (at, p) in all.iter().enumerate() {
                let at = at as i64;
                if let Pattern::Rest(Expr::Var(name, _)) = p {
                    let end = match n - 1 - at {
                        0 => Expr::UnitLit(line),
                        after => Expr::IntLit(-after, line),
                    };
                    out.push((
                        name.clone(),
                        Expr::MethodCall {
                            target: Box::new(value.clone()),
                            method: "slice".into(),
                            args: vec![Expr::IntLit(at, line), end],
                            line,
                        },
                    ));
                    continue;
                }
                let at = if rest.is_some_and(|r| at > r as i64) {
                    at - n
                } else {
                    at
                };
                let part = Expr::Index {
                    target: Box::new(value.clone()),
                    index: Box::new(Expr::IntLit(at, line)),
                    line,
                };
                named_parts(p, part, line, out);
            }
        }
    }
}

fn put_parts(e: &mut Expr, parts: &[(String, Expr)]) {
    // What was set aside for its turn stands where it was read again: the outer one first,
    // which holds the inner ones.
    for (held, whole) in parts.iter().rev().filter(|(n, _)| n.starts_with(WHEN)) {
        crate::desugar::walk_expr(e, &mut |x| {
            if matches!(x, Expr::Var(name, _) if name == held) {
                *x = whole.clone();
            }
        });
    }
    crate::desugar::walk_expr(e, &mut |x| {
        if let Expr::Var(name, _) = x {
            if let Some((_, part)) = parts.iter().rev().find(|(n, _)| n == name) {
                *x = part.clone();
            }
        }
    });
}

/// How the hidden name of a [`Given::When`] starts.
const WHEN: &str = "__when_";
/// `for p in ps where p.age > 3`, `by p.age`: the condition or key names the element as the
/// loop does and not as `it` (docs/SHORT_FORMS.md).
#[inline(never)]
fn say_it_by_name(iter: &mut Expr, name: &str) {
    match iter {
        // `by` is a call that takes `[[key, it] for it in list]`.
        Expr::Call { name: f, args, .. } if f == stdlib::BY_FN && args.len() == 1 => {
            say_it_in(&mut args[0], name);
        }
        Expr::ListComp { .. } => say_it_in(iter, name),
        _ => {}
    }
}

/// The same for the comprehension a `where` or `by` was read as, and for the list it is over.
fn say_it_in(comp: &mut Expr, name: &str) {
    let Expr::ListComp {
        item,
        vars,
        iter,
        cond,
        ..
    } = comp
    else {
        return;
    };
    if vars.len() != 1 || vars[0] != IT || name == IT {
        return;
    }
    let (mut named, mut it) = (false, false);
    let mut look = |e: &mut Expr| {
        if let Expr::Var(n, _) = e {
            named |= n == name;
            it |= n == IT;
        }
    };
    if let Some(cond) = cond {
        crate::desugar::walk_expr(cond, &mut look);
    } else if let Expr::ListLit(pair, _) = &mut **item {
        // The key; the element after it is always `it`.
        if let Some(key) = pair.first_mut() {
            crate::desugar::walk_expr(key, &mut look);
        }
    }
    if named && !it {
        vars[0] = name.to_string();
        crate::desugar::walk_expr(item, &mut |e| {
            if let Expr::Var(n, _) = e {
                if n == IT {
                    *n = name.to_string();
                }
            }
        });
    }
    say_it_by_name(iter, name);
}

/// A method that gives a value works on a copy of its record, so a field it sets would be
/// lost: that is an error and not a silent loss.
#[inline(never)]
fn keeps_its_record(
    decl: &FnDecl,
    fields: &[ModelFieldDecl],
    model: &str,
) -> Result<(), LangError> {
    let own = |n: &str| fields.iter().any(|f| f.name == n) && decl.params.iter().all(|p| p.name != n);
    let mut open: Vec<&Stmt> = decl.body.iter().collect();
    while let Some(s) = open.pop() {
        let set = match s {
            Stmt::Assign { name, .. } | Stmt::CompoundAssign { name, .. } if own(name) => name,
            Stmt::FieldAssign {
                target: Expr::Var(on, _),
                field,
                ..
            } if on == "self" => field,
            Stmt::If {
                then_body,
                else_body,
                ..
            } => {
                open.extend(then_body.iter().chain(else_body));
                continue;
            }
            Stmt::While { body, .. } | Stmt::For { body, .. } => {
                open.extend(body);
                continue;
            }
            Stmt::Try { body, handler, .. } => {
                open.extend(body.iter().chain(handler));
                continue;
            }
            _ => continue,
        };
        return Err(LangError::ParseError {
            line: s.line(),
            msg: format!(
                "Method `{}` of `{model}` sets `{set}` and gives a value: change the record in a \
                 method without a value, and give the value in another",
                decl.name
            ),
        });
    }
    Ok(())
}

/// How the two errors about a case list start: that block was meant as one.
const CASES_END: &str = "A case list must end with";
const CASES_IF: &str = "Only the last line of a case list";

/// What `:=` gave inside the expression being read.
enum Given {
    /// `name := value`.
    Name(String, Expr),
    /// `a and b`, `a or b` or `x if c else y` with a `:=` in a part that may not be asked for:
    /// the hidden name that stands for the whole, the whole, and what is given in its right
    /// side (or in `x`) and in `y`.
    When(String, Expr, Vec<Given>, Vec<Given>),
}

impl Given {
    /// The lines that give the names, each in its turn.
    fn lines(self, line: usize, out: &mut Vec<Stmt>) {
        let set = |name: &str, value: Expr| Stmt::Assign {
            name: name.to_string(),
            value,
            line,
        };
        let block = |given: Vec<Given>, held: &str, value: Expr| {
            let mut body = Vec::new();
            given.into_iter().for_each(|g| g.lines(line, &mut body));
            body.push(set(held, value));
            body
        };
        match self {
            Given::Name(name, value) => out.push(set(&name, value)),
            Given::When(held, whole, first, second) => match whole {
                Expr::Binary {
                    op, left, right, ..
                } => {
                    let asked = Expr::Var(held.clone(), line);
                    let cond = if op == BinOp::Or {
                        Expr::Unary {
                            op: UnaryOp::Not,
                            expr: Box::new(asked),
                            line,
                        }
                    } else {
                        asked
                    };
                    out.push(set(&held, *left));
                    out.push(Stmt::If {
                        cond,
                        then_body: block(first, &held, *right),
                        else_body: Vec::new(),
                        line,
                    });
                }
                Expr::Cond {
                    cond,
                    then_expr,
                    else_expr,
                    ..
                } => out.push(Stmt::If {
                    cond: *cond,
                    then_body: block(first, &held, *then_expr),
                    else_body: block(second, &held, *else_expr),
                    line,
                }),
                other => out.push(set(&held, other)),
            },
        }
    }

    /// The names and what they stand for, for a comprehension.
    fn parts(self, out: &mut Vec<(String, Expr)>) {
        match self {
            Given::Name(name, value) => out.push((name, value)),
            Given::When(held, whole, first, second) => {
                first.into_iter().chain(second).for_each(|g| g.parts(out));
                out.push((held, whole));
            }
        }
    }
}

thread_local! {
    /// The text of a whole program and what it was read as, kept by the loader that read it
    /// to check it (`modules::bundle_from`) for the run that reads it next ([`take_read`]).
    static READ: std::cell::RefCell<Option<(String, u8, Program)>> = const { std::cell::RefCell::new(None) };
}

/// Keeps `program`, read from `text`, for the next [`take_read`] of the same text with the
/// same switches. Not a text with contract or loop lines: what proving finds goes into how
/// such a text is read.
pub(crate) fn keep_read(text: &str, program: Program) {
    if crate::lexer::has_contract_word(text) {
        return;
    }
    let switches = crate::desugar::reading_switches();
    READ.with(|r| *r.borrow_mut() = Some((text.to_string(), switches, program)));
}

/// The program [`keep_read`] kept, when it was read from `text` as it would be read now; it
/// is kept only once.
pub(crate) fn take_read(text: &str) -> Option<Program> {
    let switches = crate::desugar::reading_switches();
    READ.with(|r| match r.borrow_mut().take() {
        Some((kept, was, program)) if was == switches && kept == text => Some(program),
        _ => None,
    })
}

thread_local! {
    /// The lowest stack address the reading of a program may reach on this thread (0: no
    /// reading under way).
    static PARSE_FLOOR: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The stack a reading may use, as the interpreter watches its own (`stack.rs`): an
/// expression nested as deep as [`MAX_NESTING_DEPTH`] allows takes more stack than a thread a
/// host did not size has in a debug build on some systems, and that thread is not to
/// overflow.
struct StackFloor(usize);

impl StackFloor {
    fn set() -> Self {
        let outer = PARSE_FLOOR.with(std::cell::Cell::get);
        if outer == 0 {
            PARSE_FLOOR.with(|f| f.set(crate::stack::floor()));
        }
        StackFloor(outer)
    }

    /// Whether the reading has come down to its floor.
    fn reached() -> bool {
        // WebAssembly code cannot see its call stack (`stack.rs`).
        if cfg!(target_arch = "wasm32") {
            return false;
        }
        let floor = PARSE_FLOOR.with(std::cell::Cell::get);
        floor != 0 && crate::stack::here() < floor
    }
}

impl Drop for StackFloor {
    fn drop(&mut self) {
        PARSE_FLOOR.with(|f| f.set(self.0));
    }
}

/// Parses a slice of lexed [`Token`]s into a [`Program`].
pub fn parse(tokens: &[Token]) -> Result<Program, LangError> {
    // A program read by Python's rules ends with the lexer's mark after `Eof`
    // (docs/DESIGN_V25.md).
    let python = matches!(
        tokens.last().map(|t| &t.kind),
        Some(TokenKind::Ident(m)) if m == crate::lexer::PYTHON_RULES_MARK
    );
    let tokens = if python {
        &tokens[..tokens.len() - 1]
    } else {
        tokens
    };
    // Spellings of other languages are read as Ahsare first (docs/DESIGN_V21.md).
    // Python's modules, `yield` and `with` over a class (docs/DESIGN_V64.md).
    let _reading = crate::pylib::begin();
    let _floor = StackFloor::set();
    let spliced = crate::pylib::splice(tokens)?;
    let tokens = spliced.as_deref().unwrap_or(tokens);
    let written = tokens;
    let global_names = if python {
        crate::habits::global_names(tokens)
    } else {
        Vec::new()
    };
    let tokens = &crate::habits::normalize_with(tokens, false, python)[..];
    let mut parser = Parser {
        tokens,
        pos: 0,
        depth: 0,
        hidden: 0,
        no_show: 0,
        loops: 0,
        methods: Vec::new(),
        sigs: Vec::new(),
        raw: false,
        last_fn_value: false,
        fn_head: false,
        loop_head: false,
        fn_name: None,
        def_lines: crate::habits::def_lines(written),
        fn_line: 0,
        nested: Vec::new(),
        classes: Vec::new(),
        python,
        kinds: false,
        walrus: Vec::new(),
        kept: Vec::new(),
        handlers: Vec::new(),
        plain_words: declared_contract_words(tokens),
        examples: Vec::new(),
        example_fns: Vec::new(),
        global_names,
    };
    parser
        .parse_program()
        .map_err(|e| crate::hints::explain_parse_error(e, tokens, python))
}

/// The declarations of `tokens` as written, with no pass run over them.
pub(crate) fn parse_raw(tokens: &[Token]) -> Result<Program, LangError> {
    let _floor = StackFloor::set();
    let mut parser = Parser {
        tokens,
        pos: 0,
        depth: 0,
        hidden: 0,
        no_show: 1,
        loops: 0,
        methods: Vec::new(),
        sigs: Vec::new(),
        raw: true,
        last_fn_value: false,
        fn_head: false,
        loop_head: false,
        fn_name: None,
        def_lines: Vec::new(),
        fn_line: 0,
        nested: Vec::new(),
        classes: Vec::new(),
        python: false,
        kinds: false,
        walrus: Vec::new(),
        kept: Vec::new(),
        handlers: Vec::new(),
        plain_words: Vec::new(),
        examples: Vec::new(),
        example_fns: Vec::new(),
        global_names: Vec::new(),
    };
    parser.parse_program()
}

/// Maximum syntactic nesting (parenthesised/unary/postfix/binary expression depth plus nested
/// blocks) accepted by the parser. Every later stage (checker, interpreter, lowering, hashing,
/// AOT emission, drop glue) recurses over the AST, so unbounded depth would overflow the stack.
const MAX_NESTING_DEPTH: usize = 100;

/// Depth charged for every nested [`Parser::parse_expr`] call (parentheses, list literals, call
/// arguments), which are the most stack-hungry constructs in the parser.
const EXPR_DEPTH_COST: usize = 2;

/// Extra depth charged for every level of `"{...}"` string interpolation, whose sub-expression is
/// parsed and later evaluated through noticeably larger stack frames.
const INTERP_DEPTH_COST: usize = 4;

/// Name bound by `for xs:` and `xs where cond` to the current element.
pub const IT: &str = "it";

struct Parser<'a> {
    tokens: &'a [Token],
    pos: usize,
    depth: usize,
    /// Counter for the hidden names the parser introduces when it desugars `a, b = ...`
    /// and `for a, b in ...`.
    hidden: usize,
    /// Above zero inside `route` and `view` bodies, whose trailing value is the response, so a
    /// value line is not shown there.
    no_show: usize,
    /// Number of loops enclosing the statement being parsed (`break` / `continue` need one).
    loops: usize,
    /// Methods declared inside `model` blocks, turned into functions once the file is parsed.
    methods: Vec<MethodDecl>,
    /// The parameters of every function with their default values (docs/DESIGN_V21.md).
    sigs: Vec<crate::habit_calls::Signature>,
    /// The lines on which a function is declared with `def`: a line that only calls such a
    /// function shows nothing, as in Python (docs/DESIGN_V22.md).
    def_lines: Vec<usize>,
    /// The line of the function whose body is being parsed.
    fn_line: usize,
    /// Functions declared inside a function, and classes (docs/DESIGN_V24.md): both become
    /// plain functions once the file is parsed (`habit_lift.rs`).
    nested: Vec<crate::habit_lift::Nested>,
    classes: Vec<crate::habit_lift::ClassDecl>,
    /// The program is read by Python's rules (docs/DESIGN_V25.md).
    python: bool,
    /// A handler names kinds of error (docs/DESIGN_V26.md).
    kinds: bool,
    /// `(name := value)` read since the last statement: given before what they stand in.
    walrus: Vec<Given>,
    /// `def f(x, now=time.time())`: the lines that work out such a default, once, where the
    /// function stands.
    kept: Vec<Stmt>,
    /// The handlers being read that name kinds: the name each binds and the hidden name that
    /// holds the whole error, so that `raise` and `raise e` raise it again.
    handlers: Vec<(Option<String>, String)>,
    /// Only the declarations are wanted: no pass runs over them (the helper functions of
    /// `habit_calls.rs` are read this way).
    raw: bool,
    /// The names Python's `global` lines give the script (`habits::global_names`): a function
    /// that sets one sets the script's, wherever the script first sets it, or if only
    /// functions do.
    global_names: Vec<String>,
    /// Whether the last `fn` parsed was `fn name(...) = value`.
    last_fn_value: bool,
    /// Whether the line being parsed is in the head of a function body, where contract lines
    /// stand: no statement of the body has been parsed yet.
    fn_head: bool,
    /// Whether the line being parsed is in the head of a loop body, where `invariant` and
    /// `decreases` lines stand.
    loop_head: bool,
    /// The function whose body is being parsed.
    fn_name: Option<String>,
    /// Contract words the program declares as functions of its own: they stay ordinary names.
    plain_words: Vec<String>,
    /// The `example` lines met so far and the functions that evaluate them.
    examples: Vec<ExampleDecl>,
    example_fns: Vec<FnDecl>,
}

/// The kinds of contract line.
#[derive(Clone, Copy, PartialEq)]
enum ContractKind {
    Requires,
    Ensures,
    Example,
    /// `invariant cond` at the head of a loop body.
    Invariant,
    /// `decreases amount` at the head of a loop body.
    Decreases,
}

/// Contract words (`requires`, `ensures`, `example` and their Turkish forms) that the program
/// declares as functions (`fn example(x):`, `example(x) = ...`, a method) or as a model: there the word
/// keeps its old meaning everywhere, so no program written before contract lines changes.
fn declared_contract_words(tokens: &[Token]) -> Vec<String> {
    let mut found = Vec::new();
    for (i, t) in tokens.iter().enumerate() {
        let TokenKind::Ident(word) = &t.kind else {
            continue;
        };
        let is_word = REQUIRES_WORDS
            .iter()
            .chain(&ENSURES_WORDS)
            .chain(&EXAMPLE_WORDS)
            .chain(&INVARIANT_WORDS)
            .chain(&DECREASES_WORDS)
            .any(|w| w == word);
        if !is_word {
            continue;
        }
        // A model of that name: `requires(1, 2)` builds a record there.
        let after_model = i > 0 && matches!(tokens[i - 1].kind, TokenKind::Kw(Keyword::Model));
        if after_model {
            if !found.contains(word) {
                found.push(word.clone());
            }
            continue;
        }
        if !matches!(tokens.get(i + 1).map(|t| &t.kind), Some(TokenKind::LParen)) {
            continue;
        }
        let mut depth = 0usize;
        let mut j = i + 1;
        let closed = loop {
            match tokens.get(j).map(|t| &t.kind) {
                Some(TokenKind::LParen | TokenKind::LBracket) => depth += 1,
                Some(TokenKind::RParen | TokenKind::RBracket) => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        break true;
                    }
                }
                Some(TokenKind::Newline | TokenKind::Indent | TokenKind::Dedent)
                | Some(TokenKind::Eof)
                | None => break false,
                _ => {}
            }
            j += 1;
        };
        let declares = closed
            && matches!(
                tokens.get(j + 1).map(|t| &t.kind),
                Some(
                    TokenKind::Eq
                        | TokenKind::Colon
                        | TokenKind::Arrow
                        | TokenKind::Kw(Keyword::Uses)
                )
            );
        if declares && !found.contains(word) {
            found.push(word.clone());
        }
    }
    found
}

/// The condition of a contract line as the program wrote it: the source lines `from..=to`
/// without the leading word and without a comment at the end.
fn contract_text(from: usize, to: usize, words: &[&str]) -> Option<String> {
    let source = crate::lexer::last_source();
    let mut text = String::new();
    for line in source
        .lines()
        .skip(from.checked_sub(1)?)
        .take(to.saturating_sub(from) + 1)
    {
        let mut quote = None;
        let mut end = line.len();
        let mut prev = ' ';
        for (i, c) in line.char_indices() {
            match quote {
                Some(q) if c == q && prev != '\\' => quote = None,
                Some(_) => {}
                None if c == '"' || c == '\'' => quote = Some(c),
                None if c == '#' || (c == '/' && line[i..].starts_with("//")) => {
                    end = i;
                    break;
                }
                None => {}
            }
            prev = c;
        }
        if !text.is_empty() {
            text.push(' ');
        }
        text.push_str(line[..end].trim());
    }
    let rest = words.iter().find_map(|w| text.strip_prefix(w))?;
    rest.starts_with([' ', '(', '\t'])
        .then(|| rest.trim().to_string())
}

/// Right-hand side of a multiple binding `a, b = ...`.
enum MultiRhs {
    /// `= x, y`: one expression per name.
    Values(Vec<Expr>),
    /// `= pair`: one list value, unpacked element by element.
    Unpack(Expr),
}

/// The fields of a format string whose braces are text: `{}`, `{0}`, `{name:>4}`; a doubled
/// brace is a brace.
fn format_fields(parts: Vec<StrPart>, line: usize) -> Vec<StrPart> {
    let mut out = Vec::new();
    let mut lit = String::new();
    for part in parts {
        let StrPart::Lit(text) = part else {
            if !lit.is_empty() {
                out.push(StrPart::Lit(std::mem::take(&mut lit)));
            }
            out.push(part);
            continue;
        };
        let chars: Vec<char> = text.chars().collect();
        let mut i = 0;
        while i < chars.len() {
            let c = chars[i];
            if (c == '{' || c == '}') && chars.get(i + 1) == Some(&c) {
                lit.push(c);
                i += 2;
                continue;
            }
            if c == '{' {
                if let Some(end) = chars[i + 1..].iter().position(|&d| d == '}') {
                    if !lit.is_empty() {
                        out.push(StrPart::Lit(std::mem::take(&mut lit)));
                    }
                    out.push(StrPart::Expr {
                        src: chars[i + 1..i + 1 + end].iter().collect(),
                        line,
                    });
                    i += end + 2;
                    continue;
                }
            }
            lit.push(c);
            i += 1;
        }
    }
    if !lit.is_empty() {
        out.push(StrPart::Lit(lit));
    }
    out
}

impl<'a> Parser<'a> {
    fn peek(&self) -> &Token {
        self.tokens
            .get(self.pos)
            .unwrap_or_else(|| self.tokens.last().expect("lexer always emits Eof"))
    }

    fn peek_kind(&self) -> &TokenKind {
        &self.peek().kind
    }

    fn peek_n(&self, offset: usize) -> &TokenKind {
        self.tokens
            .get(self.pos + offset)
            .map(|t| &t.kind)
            .unwrap_or(&TokenKind::Eof)
    }

    fn line(&self) -> usize {
        self.peek().line
    }

    /// Charges one level of nesting depth; fails once [`MAX_NESTING_DEPTH`] is exceeded.
    fn bump_depth(&mut self) -> Result<(), LangError> {
        self.bump_depth_by(1)
    }

    /// Charges `cost` levels of nesting depth at once.
    fn bump_depth_by(&mut self, cost: usize) -> Result<(), LangError> {
        if self.depth + cost > MAX_NESTING_DEPTH {
            return Err(LangError::ParseError {
                line: self.line(),
                msg: format!("Nesting too deep (limit is {MAX_NESTING_DEPTH} levels)"),
            });
        }
        if StackFloor::reached() {
            return Err(LangError::ParseError {
                line: self.line(),
                msg: "Nesting too deep for this thread's stack".into(),
            });
        }
        self.depth += cost;
        Ok(())
    }

    fn advance(&mut self) -> Token {
        let tok = self.peek().clone();
        if self.pos < self.tokens.len().saturating_sub(1) {
            self.pos += 1;
        }
        tok
    }

    fn is_eof(&self) -> bool {
        matches!(self.peek_kind(), TokenKind::Eof)
    }

    fn skip_newlines(&mut self) {
        while matches!(self.peek_kind(), TokenKind::Newline) {
            self.advance();
        }
    }

    fn consume_newline_or_eof(&mut self) -> Result<(), LangError> {
        match self.peek_kind() {
            TokenKind::Newline => {
                self.advance();
                Ok(())
            }
            TokenKind::Eof | TokenKind::Dedent => Ok(()),
            other => Err(LangError::ParseError {
                line: self.line(),
                msg: format!("Expected end of line, found {other:?}"),
            }),
        }
    }

    fn expect_ident(&mut self, ctx: &str) -> Result<String, LangError> {
        let line = self.line();
        match self.advance().kind {
            TokenKind::Ident(name) => Ok(name),
            other => Err(LangError::ParseError {
                line,
                msg: format!("Expected {ctx} identifier, found {other:?}"),
            }),
        }
    }

    fn expect_kind(&mut self, expected: &TokenKind, label: &str) -> Result<(), LangError> {
        let line = self.line();
        if self.peek_kind() == expected {
            self.advance();
            Ok(())
        } else {
            Err(LangError::ParseError {
                line,
                msg: format!("Expected `{label}`, found {:?}", self.peek_kind()),
            })
        }
    }

    fn match_kw(&mut self, kw: Keyword) -> bool {
        if matches!(self.peek_kind(), TokenKind::Kw(k) if *k == kw) {
            self.advance();
            true
        } else {
            false
        }
    }

    fn parse_program(&mut self) -> Result<Program, LangError> {
        let mut models = Vec::new();
        let mut globals = Vec::new();
        let mut functions = Vec::new();
        let mut views = Vec::new();
        let mut routes = Vec::new();
        let mut top_stmts = Vec::new();

        self.skip_newlines();
        while !self.is_eof() {
            let line = self.line();
            match self.peek_kind() {
                TokenKind::Kw(Keyword::Model) => {
                    models.push(self.parse_model_decl()?);
                }
                TokenKind::Kw(Keyword::Sync) => {
                    self.advance();
                    let _ = self.match_kw(Keyword::Var) || self.match_kw(Keyword::Let);
                    if matches!(self.peek_kind(), TokenKind::Ident(s) if s == "mut") {
                        self.advance();
                    }
                    globals.extend(self.parse_global_var(true, line)?);
                }
                // Once the script has started executing statements, a top-level `let` / `var`
                // is an ordinary statement: it must run in source order, after the statements
                // above it, instead of being hoisted to program start as a global.
                TokenKind::Kw(Keyword::Var) | TokenKind::Kw(Keyword::Let)
                    if !top_stmts.is_empty() =>
                {
                    top_stmts.extend(self.parse_stmt_line()?);
                }
                TokenKind::Kw(Keyword::Var) | TokenKind::Kw(Keyword::Let) => {
                    self.advance();
                    if matches!(self.peek_kind(), TokenKind::Ident(s) if s == "mut") {
                        self.advance();
                    }
                    globals.extend(self.parse_global_var(false, line)?);
                }
                // `class Name:` and `@dataclass` above one (docs/DESIGN_V24.md).
                TokenKind::Ident(s)
                    if s == "class"
                        && matches!(self.peek_n(1), TokenKind::Ident(_))
                        && matches!(self.peek_n(2), TokenKind::Colon | TokenKind::LParen) =>
                {
                    self.parse_class(false)?;
                }
                TokenKind::At if self.at_decorator() => {
                    if let Some((made, stmts)) = self.parse_decorated()? {
                        functions.extend(made);
                        top_stmts.extend(stmts);
                    }
                }
                TokenKind::Ident(s)
                    if (s == "import" || s == "al")
                        && matches!(self.peek_n(1), TokenKind::Str(_)) =>
                {
                    return Err(LangError::ParseError {
                        line,
                        msg: "`import` / `al` is resolved when a program is loaded from a file \
                              (`ahsare run file.ahs`); it must start at column 0 and cannot be \
                              used in this context"
                            .into(),
                    });
                }
                TokenKind::Ident(s)
                    if s == "mut"
                        && matches!(self.peek_n(1), TokenKind::Ident(_))
                        && matches!(self.peek_n(2), TokenKind::Eq | TokenKind::Colon) =>
                {
                    self.advance();
                    globals.extend(self.parse_global_var(false, line)?);
                }
                TokenKind::Kw(Keyword::Fn) => {
                    functions.push(self.parse_fn_decl()?);
                }
                TokenKind::Ident(_) if self.looks_like_fn_head() => {
                    functions.push(self.parse_fn_decl()?);
                }
                // `example f(2) == 4` at the top level: checked by `ahsare test`, never run
                // by the program, so it is not one of the script's statements.
                TokenKind::Ident(_) if self.contract_word() == Some(ContractKind::Example) => {
                    self.parse_contract_line(ContractKind::Example)?;
                }
                TokenKind::Kw(Keyword::View) => {
                    views.push(self.parse_view_decl()?);
                }
                // `page "Title":` and `page:` declare a view; `page = 1` is a name like any other.
                TokenKind::Ident(s)
                    if (s == "sayfa" || s == "page")
                        && matches!(
                            self.peek_n(1),
                            TokenKind::Ident(_) | TokenKind::Str(_) | TokenKind::Colon
                        ) =>
                {
                    views.push(self.parse_view_decl()?);
                }
                TokenKind::Kw(Keyword::Route) => {
                    routes.push(self.parse_route_decl()?);
                }
                TokenKind::Kw(
                    Keyword::If
                    | Keyword::While
                    | Keyword::For
                    | Keyword::Print
                    | Keyword::True
                    | Keyword::False
                    | Keyword::Not
                    | Keyword::Secret,
                )
                | TokenKind::Ident(_)
                | TokenKind::Str(_)
                | TokenKind::Star
                | TokenKind::Int(_)
                | TokenKind::Float(_)
                | TokenKind::LBracket
                | TokenKind::LBrace
                | TokenKind::LParen
                | TokenKind::Minus
                | TokenKind::Bang => {
                    top_stmts.extend(self.parse_stmt_line()?);
                }
                other => {
                    return Err(LangError::ParseError {
                        line,
                        msg: format!("Unexpected top-level token {other:?}"),
                    });
                }
            }
            top_stmts.append(&mut self.kept);
            self.skip_newlines();
        }

        // After the program's own functions: the first function stays the first.
        functions.append(&mut self.example_fns);
        let mut program = Program {
            models,
            globals,
            functions,
            views,
            routes,
            top_stmts,
            contracts: Vec::new(),
            examples: std::mem::take(&mut self.examples),
        };
        if self.raw {
            return Ok(program);
        }
        let nested = std::mem::take(&mut self.nested);
        let classes = std::mem::take(&mut self.classes);
        // The methods of models that may change their record.
        let blocks = self.methods.iter().filter(|m| !m.is_value);
        let blocks = blocks.map(|m| m.decl.name.clone()).collect();
        crate::habit_calls::finish(
            &mut program,
            &mut self.sigs,
            nested,
            classes,
            self.python,
            self.kinds,
            &self.global_names,
            blocks,
        )?;
        crate::desugar::run(&mut program, std::mem::take(&mut self.methods))?;
        Ok(program)
    }

    /// One model field: `name [: Type] [= default]`.
    fn parse_model_field(&mut self) -> Result<ModelFieldDecl, LangError> {
        let line = self.line();
        let name = self.expect_ident("model field")?;
        let ty = if matches!(self.peek_kind(), TokenKind::Colon) {
            self.advance();
            Some(self.parse_type_ann()?)
        } else {
            None
        };
        let default = if matches!(self.peek_kind(), TokenKind::Eq) {
            self.advance();
            Some(self.parse_expr()?)
        } else {
            None
        };
        Ok(ModelFieldDecl {
            name,
            ty,
            default,
            line,
        })
    }

    /// `model Name:` with one field per line, or `model Name(a, b, c)` on one line; either
    /// form may be followed by a block of `fn` methods.
    fn parse_model_decl(&mut self) -> Result<ModelDecl, LangError> {
        let line = self.line();
        self.advance(); // model / yapı
        let name = self.expect_ident("model")?;
        let mut fields = Vec::new();
        if matches!(self.peek_kind(), TokenKind::LParen) {
            self.advance();
            while !matches!(self.peek_kind(), TokenKind::RParen | TokenKind::Eof) {
                fields.push(self.parse_model_field()?);
                if matches!(self.peek_kind(), TokenKind::Comma) {
                    self.advance();
                } else {
                    break;
                }
            }
            self.expect_kind(&TokenKind::RParen, ")")?;
            if !matches!(self.peek_kind(), TokenKind::Colon) {
                self.consume_newline_or_eof()?;
                return Ok(ModelDecl { name, fields, line });
            }
        }
        self.expect_kind(&TokenKind::Colon, ":")?;
        self.skip_newlines();
        self.expect_kind(&TokenKind::Indent, "indented model block")?;

        self.skip_newlines();
        while !matches!(self.peek_kind(), TokenKind::Dedent | TokenKind::Eof) {
            if matches!(self.peek_kind(), TokenKind::Kw(Keyword::Fn)) || self.looks_like_fn_head() {
                let decl = self.parse_fn_decl()?;
                if self.last_fn_value {
                    keeps_its_record(&decl, &fields, &name)?;
                }
                self.methods.push(MethodDecl {
                    model: name.clone(),
                    decl,
                    is_value: self.last_fn_value,
                });
            } else {
                fields.push(self.parse_model_field()?);
                self.consume_newline_or_eof()?;
            }
            self.skip_newlines();
        }
        if matches!(self.peek_kind(), TokenKind::Dedent) {
            self.advance();
        }

        Ok(ModelDecl { name, fields, line })
    }

    fn parse_global_var(
        &mut self,
        is_sync: bool,
        line: usize,
    ) -> Result<Vec<GlobalVarDecl>, LangError> {
        let name = self.expect_ident("variable")?;
        if matches!(self.peek_kind(), TokenKind::Comma) {
            let names = self.parse_more_names(name)?;
            self.expect_kind(&TokenKind::Eq, "=")?;
            let rhs = self.parse_multi_rhs(names.len(), line)?;
            self.consume_newline_or_eof()?;
            let global = |name: String, init: Expr| GlobalVarDecl {
                name,
                is_sync,
                ty: None,
                init,
                line,
            };
            return Ok(self
                .desugar_multi(names, rhs, line)
                .into_iter()
                .map(|(name, init)| global(name, init))
                .collect());
        }
        let ty = if matches!(self.peek_kind(), TokenKind::Colon) {
            self.advance();
            Some(self.parse_type_ann()?)
        } else {
            None
        };
        self.expect_kind(&TokenKind::Eq, "=")?;
        let init = self.parse_expr()?;
        self.consume_newline_or_eof()?;
        Ok(vec![GlobalVarDecl {
            name,
            is_sync,
            ty,
            init,
            line,
        }])
    }

    /// Continues `first, b, c` (the caller consumed `first`) and rejects repeated names.
    fn parse_more_names(&mut self, first: String) -> Result<Vec<String>, LangError> {
        let mut names = vec![first];
        while matches!(self.peek_kind(), TokenKind::Comma) {
            self.advance();
            names.push(self.expect_ident("variable")?);
        }
        let mut seen = std::collections::HashSet::new();
        for name in &names {
            if !seen.insert(name.as_str()) {
                return Err(LangError::ParseError {
                    line: self.line(),
                    msg: format!("Name `{name}` appears twice in one binding"),
                });
            }
        }
        Ok(names)
    }

    /// Parses the right-hand side of `a, b = ...` for `count` names.
    fn parse_multi_rhs(&mut self, count: usize, line: usize) -> Result<MultiRhs, LangError> {
        let first = self.parse_expr()?;
        if !matches!(self.peek_kind(), TokenKind::Comma) {
            return Ok(MultiRhs::Unpack(first));
        }
        let mut values = vec![first];
        while matches!(self.peek_kind(), TokenKind::Comma) {
            self.advance();
            values.push(self.parse_expr()?);
        }
        if values.len() != count {
            return Err(LangError::ParseError {
                line,
                msg: format!("{count} names but {} values", values.len()),
            });
        }
        Ok(MultiRhs::Values(values))
    }

    fn fresh_hidden(&mut self, kind: &str) -> String {
        self.hidden += 1;
        format!("__{kind}_{}", self.hidden)
    }

    /// Lowers `a, b = rhs` to `(hidden, value)` bindings followed by `(name, hidden)` reads, so
    /// every right-hand value is computed before any name changes (`a, b = b, a` swaps).
    /// Each value keeps its own static type, secret taint included.
    fn desugar_multi(
        &mut self,
        names: Vec<String>,
        rhs: MultiRhs,
        line: usize,
    ) -> Vec<(String, Expr)> {
        let mut out = Vec::new();
        match rhs {
            MultiRhs::Values(values) => {
                let mut temps = Vec::with_capacity(values.len());
                for value in values {
                    let temp = self.fresh_hidden("multi");
                    out.push((temp.clone(), value));
                    temps.push(temp);
                }
                for (name, temp) in names.into_iter().zip(temps) {
                    out.push((name, Expr::Var(temp, line)));
                }
            }
            MultiRhs::Unpack(value) => {
                let temp = self.fresh_hidden("multi");
                let width = names.len() as i64;
                out.push((
                    temp.clone(),
                    Expr::Call {
                        name: stdlib::UNPACK_FN.to_string(),
                        args: vec![value, Expr::IntLit(width, line)],
                        line,
                    },
                ));
                for (i, name) in names.into_iter().enumerate() {
                    out.push((
                        name,
                        Expr::Index {
                            target: Box::new(Expr::Var(temp.clone(), line)),
                            index: Box::new(Expr::IntLit(i as i64, line)),
                            line,
                        },
                    ));
                }
            }
        }
        out
    }

    fn parse_type_ann(&mut self) -> Result<TypeAnn, LangError> {
        if self.match_kw(Keyword::Secret) {
            self.expect_kind(&TokenKind::LParen, "(")?;
            let inner = self.parse_type_ann()?;
            self.expect_kind(&TokenKind::RParen, ")")?;
            return Ok(TypeAnn::Secret(Box::new(inner)));
        }
        if matches!(self.peek_kind(), TokenKind::LParen) {
            self.advance();
            self.expect_kind(&TokenKind::RParen, ")")?;
            return Ok(TypeAnn::Unit);
        }
        let name = self.expect_ident("type")?;
        match name.as_str() {
            "Int" | "Int64" | "i64" | "Tam" => Ok(TypeAnn::Int64),
            "Float" | "Float64" | "f64" | "Ondalık" => Ok(TypeAnn::Float64),
            "Bool" | "bool" | "Mantık" => Ok(TypeAnn::Bool),
            "Str" | "String" | "Metin" => Ok(TypeAnn::Str),
            "Unit" | "Birim" => Ok(TypeAnn::Unit),
            "List" | "Liste" => {
                // `List[Int]`: what the list holds, for `ahsare prove` and `ahsare test`.
                if matches!(self.peek_kind(), TokenKind::LBracket) {
                    self.advance();
                    let inner = self.parse_type_ann()?;
                    self.expect_kind(&TokenKind::RBracket, "]")?;
                    return Ok(TypeAnn::ListOf(Box::new(inner)));
                }
                Ok(TypeAnn::List)
            }
            "Map" | "Harita" | "Sözlük" => Ok(TypeAnn::Map),
            other => {
                if let Some((dim, _)) = resolve_unit_name(other) {
                    Ok(TypeAnn::Qty(dim))
                } else {
                    Ok(TypeAnn::Model(other.to_string()))
                }
            }
        }
    }

    /// `true` at `name(...)` followed by `=`, `:`, `->` or `uses`: a function declared
    /// without `fn` (`square(n) = n * n`). A call is never followed by those tokens.
    fn looks_like_fn_head(&self) -> bool {
        if !matches!(self.peek_kind(), TokenKind::Ident(_))
            || !matches!(self.peek_n(1), TokenKind::LParen)
        {
            return false;
        }
        let mut depth = 0usize;
        let mut i = 1;
        loop {
            match self.peek_n(i) {
                TokenKind::LParen | TokenKind::LBracket => depth += 1,
                TokenKind::RParen | TokenKind::RBracket => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        break;
                    }
                }
                TokenKind::Newline | TokenKind::Indent | TokenKind::Dedent | TokenKind::Eof => {
                    return false
                }
                _ => {}
            }
            i += 1;
        }
        matches!(
            self.peek_n(i + 1),
            TokenKind::Eq | TokenKind::Colon | TokenKind::Arrow | TokenKind::Kw(Keyword::Uses)
        )
    }

    fn parse_fn_decl(&mut self) -> Result<FnDecl, LangError> {
        let line = self.line();
        if matches!(self.peek_kind(), TokenKind::Kw(Keyword::Fn)) {
            self.advance(); // fn / işlev
        }
        let name = self.expect_ident("function")?;
        self.expect_kind(&TokenKind::LParen, "(")?;

        let mut params = Vec::new();
        let mut defaults: Vec<Option<Expr>> = Vec::new();
        // `def f(a, *rest, **named)` (docs/DESIGN_V33.md): the arguments past the others as
        // a list, the named ones no parameter takes as a map.
        let mut rest: Option<String> = None;
        let mut kw: Option<String> = None;
        while !matches!(self.peek_kind(), TokenKind::RParen) {
            let p_line = self.line();
            let star = match self.peek_kind() {
                TokenKind::Star => 1,
                TokenKind::StarStar => 2,
                _ => 0,
            };
            if star > 0 {
                self.advance();
                // A bare `*`: the parameters after it are given by name in Python; here
                // they may be given either way.
                if star == 1 && matches!(self.peek_kind(), TokenKind::Comma) {
                    self.advance();
                    continue;
                }
                let s_name = self.expect_ident("parameter")?;
                if matches!(self.peek_kind(), TokenKind::Colon) {
                    self.advance();
                    self.parse_type_ann()?;
                }
                let twice = if star == 1 {
                    rest.is_some() || kw.is_some()
                } else {
                    kw.is_some()
                };
                if twice {
                    return Err(LangError::ParseError {
                        line: p_line,
                        msg: format!(
                            "`{}{s_name}` follows another such parameter: a function takes one `*name` and then one `**name`, last",
                            if star == 1 { "*" } else { "**" }
                        ),
                    });
                }
                *(if star == 1 { &mut rest } else { &mut kw }) = Some(s_name.clone());
                defaults.push(None);
                params.push(ParamDecl {
                    name: s_name,
                    ty: None,
                });
                if matches!(self.peek_kind(), TokenKind::Comma) {
                    self.advance();
                    continue;
                }
                break;
            }
            let p_name = self.expect_ident("parameter")?;
            let p_ty = if matches!(self.peek_kind(), TokenKind::Colon) {
                self.advance();
                Some(self.parse_type_ann()?)
            } else {
                None
            };
            // `fn f(a, b = 2)`: a call that leaves `b` out passes the default.
            if matches!(self.peek_kind(), TokenKind::Eq) {
                self.advance();
                let mut value = self.parse_expr()?;
                if self.python && !crate::habit_calls::is_plain_default(&value) {
                    self.hidden += 1;
                    let name = format!("__py_kept_d{}", self.hidden);
                    let given = self.walrus_stmts(p_line);
                    self.kept.extend(given);
                    self.kept.push(Stmt::Assign {
                        name: name.clone(),
                        value,
                        line: p_line,
                    });
                    value = Expr::Var(name, p_line);
                } else if !crate::habit_calls::is_plain_default(&value) {
                    return Err(LangError::ParseError {
                        line: p_line,
                        msg: format!(
                            "The default of `{p_name}` must be a plain value: a number, a text, `true`, `false`, `()`, `[]` or `{{}}`"
                        ),
                    });
                }
                defaults.push(Some(value));
            } else {
                if defaults.iter().any(Option::is_some) && rest.is_none() {
                    return Err(LangError::ParseError {
                        line: p_line,
                        msg: format!(
                            "Parameter `{p_name}` has no default but follows one that has: put the parameters with defaults last"
                        ),
                    });
                }
                defaults.push(None);
            }
            params.push(ParamDecl {
                name: p_name,
                ty: p_ty,
            });
            if matches!(self.peek_kind(), TokenKind::Comma) {
                self.advance();
            } else {
                break;
            }
        }
        self.expect_kind(&TokenKind::RParen, ")")?;
        self.sigs.push(crate::habit_calls::Signature {
            name: name.clone(),
            params: params.iter().map(|p| p.name.clone()).collect(),
            defaults,
            python: self.def_lines.contains(&line),
            rest: rest.clone(),
            kw,
        });
        let rest_name = rest;

        let return_type = if matches!(self.peek_kind(), TokenKind::Arrow) {
            self.advance();
            Some(self.parse_type_ann()?)
        } else {
            None
        };

        let mut capabilities = CapabilityMask::PURE;
        if self.match_kw(Keyword::Uses) {
            loop {
                let cap_line = self.line();
                let cap_name = self.expect_ident("capability")?;
                capabilities |= parse_capability(&cap_name, cap_line)?;
                if matches!(self.peek_kind(), TokenKind::Comma) {
                    self.advance();
                } else {
                    break;
                }
            }
        }

        self.last_fn_value = matches!(self.peek_kind(), TokenKind::Eq);
        let body = if self.last_fn_value {
            self.advance();
            let value_line = self.line();
            let (mut body, value) = self.parse_fn_value()?;
            if !body.is_empty() && matches!(value, Expr::UnitLit(_)) {
                // Without a value a method may change its record, as one written with `:`.
                self.last_fn_value = false;
            } else {
                body.push(Stmt::Return {
                    value: Some(value),
                    line: value_line,
                });
            }
            body
        } else {
            self.expect_kind(&TokenKind::Colon, ":")?;
            self.fn_head = true;
            self.fn_name = Some(name.clone());
            self.fn_line = line;
            let body = self.parse_stmt_block();
            self.fn_head = false;
            self.fn_name = None;
            let body = body?;
            self.check_contract_lines(&name, &params, &body)?;
            body
        };
        // Python's `*rest` is a tuple.
        let body = match rest_name.filter(|_| self.python) {
            Some(rest) => Self::rest_as_tuple(rest, body, line),
            None => body,
        };

        Ok(FnDecl {
            name,
            params,
            return_type,
            capabilities,
            body,
            line,
        })
    }

    /// The contract word the line starts with, if it is a contract line: the word, then the
    /// start of a condition. Followed by anything else (`requires = 3`, `example[0]`,
    /// `ensures + 1`) the word is the ordinary name it always was, and so it is everywhere
    /// in a program that declares a function of that name.
    fn contract_word(&self) -> Option<ContractKind> {
        let TokenKind::Ident(word) = self.peek_kind() else {
            return None;
        };
        let kind = if REQUIRES_WORDS.contains(&word.as_str()) {
            ContractKind::Requires
        } else if ENSURES_WORDS.contains(&word.as_str()) {
            ContractKind::Ensures
        } else if EXAMPLE_WORDS.contains(&word.as_str()) {
            ContractKind::Example
        } else if INVARIANT_WORDS.contains(&word.as_str()) {
            ContractKind::Invariant
        } else if DECREASES_WORDS.contains(&word.as_str()) {
            ContractKind::Decreases
        } else {
            return None;
        };
        if self.plain_words.contains(word) {
            return None;
        }
        // A word operator after the name, with something to work on after it
        // (`requires in xs`, `example not in xs`, `ensures by key`), is the expression it
        // always was. With nothing to work on (`requires by > 0`) it is a name in a condition.
        let word_operator = |kind: &TokenKind| {
            matches!(kind, TokenKind::Ident(s) if matches!(
                s.as_str(),
                "in" | "içinde" | "to" | "ila" | "where" | "olan" | "by" | "göre"
            ))
        };
        let operand = |kind: &TokenKind| {
            matches!(
                kind,
                TokenKind::Ident(_)
                    | TokenKind::Int(_)
                    | TokenKind::Float(_)
                    | TokenKind::Str(_)
                    | TokenKind::LParen
                    | TokenKind::LBracket
                    | TokenKind::LBrace
                    | TokenKind::Minus
                    | TokenKind::Bang
                    | TokenKind::Kw(Keyword::Not | Keyword::True | Keyword::False)
            )
        };
        let negated = usize::from(matches!(self.peek_n(1), TokenKind::Kw(Keyword::Not)));
        if word_operator(self.peek_n(1 + negated)) && operand(self.peek_n(2 + negated)) {
            return None;
        }
        matches!(
            self.peek_n(1),
            TokenKind::Ident(_)
                | TokenKind::Int(_)
                | TokenKind::Float(_)
                | TokenKind::Str(_)
                | TokenKind::LParen
                | TokenKind::Bang
                | TokenKind::Kw(Keyword::Not | Keyword::True | Keyword::False)
        )
        .then_some(kind)
    }

    /// `requires cond`, `ensures cond` or `example cond` on a line of its own. A requirement
    /// or guarantee stays in the body as a marker call the last pass of `desugar` weaves in;
    /// an example becomes a function of its own and leaves nothing behind.
    fn parse_contract_line(&mut self, kind: ContractKind) -> Result<Vec<Stmt>, LangError> {
        let line = self.line();
        self.advance();
        let cond = self.parse_expr()?;
        let last = self.tokens[self.pos.saturating_sub(1)].line;
        self.consume_newline_or_eof()?;
        let words: &[&str] = match kind {
            ContractKind::Requires => &REQUIRES_WORDS,
            ContractKind::Ensures => &ENSURES_WORDS,
            ContractKind::Example => &EXAMPLE_WORDS,
            ContractKind::Invariant => &INVARIANT_WORDS,
            ContractKind::Decreases => &DECREASES_WORDS,
        };
        let text = contract_text(line, last, words)
            .unwrap_or_else(|| format!("the condition on line {line}"));
        let mark = match kind {
            ContractKind::Requires => REQUIRES_MARK,
            ContractKind::Ensures => ENSURES_MARK,
            ContractKind::Invariant => crate::prove::INVARIANT_MARK,
            ContractKind::Decreases => crate::prove::DECREASES_MARK,
            ContractKind::Example => {
                self.add_example(cond, text, line);
                return Ok(Vec::new());
            }
        };
        Ok(vec![Stmt::Expr {
            expr: Expr::Call {
                name: mark.to_string(),
                args: vec![cond, Expr::StrLit(text, line)],
                line,
            },
            line,
        }])
    }

    /// The function that evaluates an `example` line: `[holds]`, or `[holds, left, right]`
    /// when the line compares two values, so a failure can show both.
    fn add_example(&mut self, cond: Expr, text: String, line: usize) {
        let fn_name = format!(
            "{}{}",
            crate::desugar::EXAMPLE_FN_PREFIX,
            self.examples.len() + 1
        );
        let (op, body) = match cond {
            Expr::Binary {
                op: op @ (BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge),
                left,
                right,
                ..
            } => {
                let (l, r) = ("__example_left".to_string(), "__example_right".to_string());
                let side = |name: &String, value: Expr| Stmt::Let {
                    name: name.clone(),
                    ty: None,
                    value,
                    line,
                };
                let holds = Expr::Binary {
                    op,
                    left: Box::new(Expr::Var(l.clone(), line)),
                    right: Box::new(Expr::Var(r.clone(), line)),
                    line,
                };
                let all = Expr::ListLit(
                    vec![
                        holds,
                        Expr::Var(l.clone(), line),
                        Expr::Var(r.clone(), line),
                    ],
                    line,
                );
                (
                    Some(op),
                    vec![
                        side(&l, *left),
                        side(&r, *right),
                        Stmt::Return {
                            value: Some(all),
                            line,
                        },
                    ],
                )
            }
            other => (
                None,
                vec![Stmt::Return {
                    value: Some(Expr::ListLit(vec![other], line)),
                    line,
                }],
            ),
        };
        self.example_fns.push(FnDecl {
            name: fn_name.clone(),
            params: Vec::new(),
            return_type: None,
            // An example may call whatever the program's functions may.
            capabilities: CapabilityMask(!0),
            body,
            line,
        });
        self.examples.push(ExampleDecl {
            fn_name,
            text,
            line,
            op,
            of: self.fn_name.clone(),
        });
    }

    /// What the parser can tell about the contract lines of one function.
    fn check_contract_lines(
        &self,
        name: &str,
        params: &[ParamDecl],
        body: &[Stmt],
    ) -> Result<(), LangError> {
        let mark_of = |s: &Stmt| match s {
            Stmt::Expr {
                expr: Expr::Call { name, .. },
                line,
            } if name == REQUIRES_MARK || name == ENSURES_MARK => {
                Some((name == ENSURES_MARK, *line))
            }
            _ => None,
        };
        let Some((_, first)) = body.iter().find_map(mark_of) else {
            return Ok(());
        };
        if body.iter().all(|s| mark_of(s).is_some()) {
            return Err(LangError::ParseError {
                line: first,
                msg: format!(
                    "`{name}` has contract lines and no body: write the statements of the \
                     function under them"
                ),
            });
        }
        let ensures = body.iter().filter_map(mark_of).find(|(e, _)| *e);
        if let Some((_, line)) = ensures {
            if let Some(p) = params
                .iter()
                .find(|p| p.name == "result" || p.name == "sonuç")
            {
                return Err(LangError::ParseError {
                    line,
                    msg: format!(
                        "In an `ensures` / `sağlar` line `{0}` is the value `{name}` returns; \
                         give the parameter `{0}` another name",
                        p.name
                    ),
                });
            }
        }
        Ok(())
    }

    /// Body of `fn f(x) = ...`: one expression on the same line, or an indented block that
    /// ends with its value: one line, or a case list. Statements may stand before it
    /// (docs/SHORT_FORMS.md).
    fn parse_fn_value(&mut self) -> Result<(Vec<Stmt>, Expr), LangError> {
        if !matches!(self.peek_kind(), TokenKind::Newline) {
            return Ok((Vec::new(), self.parse_expr()?));
        }
        self.skip_newlines();
        self.expect_kind(&TokenKind::Indent, "indented case list after `=`")?;
        self.skip_newlines();
        let mut stmts = Vec::new();
        loop {
            let at = self.pos;
            let failed = match self.parse_case_list() {
                Ok(value) => return Ok((stmts, value)),
                Err(e) => e,
            };
            // The rest of the block is no value yet: one statement, then look again.
            let about_cases = matches!(&failed, LangError::ParseError { msg, .. }
                if msg.starts_with(CASES_END) || msg.starts_with(CASES_IF));
            self.pos = at;
            if about_cases || !self.starts_statement() {
                return Err(failed);
            }
            stmts.extend(self.parse_stmt_line()?);
            self.skip_newlines();
            if matches!(self.peek_kind(), TokenKind::Dedent | TokenKind::Eof) {
                // No value at the end: the function is there for what it does.
                let line = self.line();
                if matches!(self.peek_kind(), TokenKind::Dedent) {
                    self.advance();
                }
                return Ok((stmts, Expr::UnitLit(line)));
            }
        }
    }

    /// Whether the line at hand is a statement and no value: it starts with a statement's
    /// word, or holds an assignment outside brackets.
    fn starts_statement(&self) -> bool {
        if let TokenKind::Kw(Keyword::If | Keyword::While | Keyword::For | Keyword::Return) =
            self.peek_kind()
        {
            return true;
        }
        if matches!(self.peek_kind(), TokenKind::Ident(_))
            && matches!(self.peek_n(1), TokenKind::Colon | TokenKind::Ident(_))
        {
            return true;
        }
        let mut depth = 0i32;
        for k in 0.. {
            match self.peek_n(k) {
                TokenKind::LParen | TokenKind::LBracket | TokenKind::LBrace => depth += 1,
                TokenKind::RParen | TokenKind::RBracket | TokenKind::RBrace => depth -= 1,
                TokenKind::Newline | TokenKind::Dedent | TokenKind::Eof => break,
                TokenKind::Eq
                | TokenKind::PlusEq
                | TokenKind::MinusEq
                | TokenKind::StarEq
                | TokenKind::SlashEq
                    if depth == 0 =>
                {
                    return true;
                }
                _ => {}
            }
        }
        // A call for what it does: `xs.push(v)`.
        let mut k = 0;
        while matches!(self.peek_n(k), TokenKind::Ident(_) | TokenKind::Dot) {
            k += 1;
        }
        k > 0 && matches!(self.peek_n(k), TokenKind::LParen)
    }

    /// Lines that are `value if condition`, the last one the default `value`, to the end of
    /// the block.
    fn parse_case_list(&mut self) -> Result<Expr, LangError> {
        let mut cases: Vec<(Expr, Option<Expr>, usize)> = Vec::new();
        self.skip_newlines();
        while !matches!(self.peek_kind(), TokenKind::Dedent | TokenKind::Eof) {
            let line = self.line();
            let value = self.parse_expr_no_cond()?;
            let cond = if self.match_kw(Keyword::If) {
                Some(self.parse_expr()?)
            } else {
                None
            };
            self.consume_newline_or_eof()?;
            cases.push((value, cond, line));
            self.skip_newlines();
        }
        if matches!(self.peek_kind(), TokenKind::Dedent) {
            self.advance();
        }
        let line = self.line();
        let Some((default, None, _)) = cases.pop() else {
            return Err(LangError::ParseError {
                line,
                msg: format!("{CASES_END} a default line that has no `if`"),
            });
        };
        let mut expr = default;
        for (value, cond, line) in cases.into_iter().rev() {
            let Some(cond) = cond else {
                return Err(LangError::ParseError {
                    line,
                    msg: format!("{CASES_IF} may omit `if`"),
                });
            };
            expr = Expr::Cond {
                cond: Box::new(cond),
                then_expr: Box::new(value),
                else_expr: Box::new(expr),
                line,
            };
        }
        Ok(expr)
    }

    fn parse_view_decl(&mut self) -> Result<ViewDecl, LangError> {
        let line = self.line();
        let kw_tok = self.advance(); // view / ekran / sayfa / page
        let name = match self.peek_kind().clone() {
            TokenKind::Str(parts) => {
                self.advance();
                extract_literal_string(&parts, line, "View title")?
            }
            TokenKind::Ident(ident) => {
                self.advance();
                if matches!(self.peek_kind(), TokenKind::LParen) {
                    self.advance();
                    self.expect_kind(&TokenKind::RParen, ")")?;
                }
                ident
            }
            TokenKind::Colon => match kw_tok.kind {
                TokenKind::Ident(s) => s,
                _ => "View".to_string(),
            },
            other => {
                return Err(LangError::ParseError {
                    line,
                    msg: format!("Expected view/page title or name, found {other:?}"),
                });
            }
        };
        self.expect_kind(&TokenKind::Colon, ":")?;
        self.no_show += 1;
        let body = self.parse_ui_block();
        self.no_show -= 1;
        Ok(ViewDecl {
            name,
            body: body?,
            line,
        })
    }

    fn parse_route_decl(&mut self) -> Result<RouteDecl, LangError> {
        let line = self.line();
        self.advance(); // route / rota
        let method = self.expect_ident("HTTP method")?.to_ascii_uppercase();
        let path_line = self.line();
        let path = match self.advance().kind {
            TokenKind::Str(parts) => extract_literal_string(&parts, path_line, "Route path")?,
            other => {
                return Err(LangError::ParseError {
                    line: path_line,
                    msg: format!("Expected route path string, found {other:?}"),
                });
            }
        };
        self.expect_kind(&TokenKind::Colon, ":")?;
        self.no_show += 1;
        let body = self.parse_stmt_block();
        self.no_show -= 1;
        let body = body?;
        Ok(RouteDecl {
            method,
            path,
            body,
            line,
        })
    }

    /// A loop body: the only place `break` and `continue` are statements.
    fn parse_loop_body(&mut self) -> Result<Vec<Stmt>, LangError> {
        self.loops += 1;
        // Only a body on lines of its own has a head for `invariant` / `decreases` lines.
        let outer = self.loop_head;
        self.loop_head = matches!(self.peek_kind(), TokenKind::Newline);
        let body = self.parse_stmt_block();
        self.loop_head = outer;
        self.loops -= 1;
        if let Ok(stmts) = &body {
            let mark = |s: &Stmt| {
                matches!(s, Stmt::Expr { expr: Expr::Call { name, .. }, .. }
                    if name == crate::prove::INVARIANT_MARK || name == crate::prove::DECREASES_MARK)
            };
            if !stmts.is_empty() && stmts.iter().all(mark) {
                return Err(LangError::ParseError {
                    line: stmts[0].line(),
                    msg: "The loop has `invariant` / `decreases` lines and no body: write the \
                          statements of the loop under them"
                        .to_string(),
                });
            }
        }
        body
    }

    /// `break` / `kır` and `continue` / `devam` on a line of their own. Inside a loop they are
    /// statements; outside, the English words are an error and the Turkish ones stay names.
    fn parse_loop_jump(&mut self, line: usize) -> Result<Option<Stmt>, LangError> {
        let TokenKind::Ident(word) = self.peek_kind() else {
            return Ok(None);
        };
        let is_break = match word.as_str() {
            "break" | "kır" => true,
            "continue" | "devam" => false,
            _ => return Ok(None),
        };
        if !matches!(
            self.peek_n(1),
            TokenKind::Newline | TokenKind::Dedent | TokenKind::Eof | TokenKind::Semicolon
        ) {
            return Ok(None);
        }
        if self.loops == 0 {
            if word == "break" || word == "continue" {
                return Err(LangError::ParseError {
                    line,
                    msg: format!(
                        "`{word}` is only allowed inside a `while`, `for` or `repeat` loop"
                    ),
                });
            }
            return Ok(None);
        }
        self.advance();
        Ok(Some(if is_break {
            Stmt::Break { line }
        } else {
            Stmt::Continue { line }
        }))
    }

    fn parse_stmt_block(&mut self) -> Result<Vec<Stmt>, LangError> {
        let base_depth = self.depth;
        self.bump_depth()?;
        let res = self.parse_stmt_block_inner();
        self.depth = base_depth;
        res
    }

    fn parse_stmt_block_inner(&mut self) -> Result<Vec<Stmt>, LangError> {
        if !matches!(self.peek_kind(), TokenKind::Newline) {
            return self.parse_stmt_line();
        }
        self.skip_newlines();
        self.expect_kind(&TokenKind::Indent, "indented block")?;
        let mut stmts = Vec::new();
        self.skip_newlines();
        while !matches!(self.peek_kind(), TokenKind::Dedent | TokenKind::Eof) {
            stmts.extend(self.parse_stmt_line()?);
            self.skip_newlines();
        }
        if matches!(self.peek_kind(), TokenKind::Dedent) {
            self.advance();
        }
        Ok(stmts)
    }

    fn parse_stmt_line(&mut self) -> Result<Vec<Stmt>, LangError> {
        if self.fn_head {
            if let Some(
                kind @ (ContractKind::Requires | ContractKind::Ensures | ContractKind::Example),
            ) = self.contract_word()
            {
                return self.parse_contract_line(kind);
            }
            self.fn_head = false;
        }
        if self.loop_head {
            if let Some(kind @ (ContractKind::Invariant | ContractKind::Decreases)) =
                self.contract_word()
            {
                return self.parse_contract_line(kind);
            }
            self.loop_head = false;
        }
        if let Some(ContractKind::Invariant | ContractKind::Decreases) = self.contract_word() {
            let word = match self.peek_kind() {
                TokenKind::Ident(w) => w.clone(),
                _ => String::new(),
            };
            return Err(LangError::ParseError {
                line: self.line(),
                msg: format!(
                    "`{word}` lines stand at the head of a loop body, each on a line of its \
                     own before the loop's first statement"
                ),
            });
        }
        if matches!(self.peek_kind(), TokenKind::Ident(s) if s == "try" || s == "dene")
            && matches!(self.peek_n(1), TokenKind::Colon)
        {
            return self.parse_try_stmt();
        }
        if matches!(
            self.peek_kind(),
            TokenKind::Kw(Keyword::If)
                | TokenKind::Kw(Keyword::While)
                | TokenKind::Kw(Keyword::For)
        ) {
            return Ok(vec![self.parse_block_stmt()?]);
        }
        if self.at_match() {
            return self.parse_match();
        }
        if self.at_with() {
            return self.parse_with();
        }
        // A function declared inside a function (docs/DESIGN_V24.md).
        if self.fn_name.is_some()
            && matches!(self.peek_kind(), TokenKind::Kw(Keyword::Fn))
            && matches!(self.peek_n(1), TokenKind::Ident(_))
            && matches!(self.peek_n(2), TokenKind::LParen)
        {
            return self.parse_nested_fn();
        }
        if self.at_repeat() {
            return Ok(vec![self.parse_repeat()?]);
        }
        let mut stmts = Vec::new();
        loop {
            let read = self.parse_single_stmt()?;
            let first = self.line();
            stmts.extend(self.walrus_stmts(first));
            stmts.extend(read);
            if matches!(self.peek_kind(), TokenKind::Semicolon) {
                self.advance();
                if matches!(
                    self.peek_kind(),
                    TokenKind::Newline | TokenKind::Dedent | TokenKind::Eof
                ) {
                    break;
                }
            } else {
                break;
            }
        }
        self.consume_newline_or_eof()?;
        Ok(stmts)
    }

    fn parse_block_stmt(&mut self) -> Result<Stmt, LangError> {
        let line = self.line();
        match self.peek_kind() {
            TokenKind::Kw(Keyword::If) => self.parse_if_stmt(),
            TokenKind::Kw(Keyword::While) => {
                self.advance();
                let cond = self.parse_condition()?;
                let given = self.walrus_stmts(line);
                self.expect_kind(&TokenKind::Colon, ":")?;
                let body = self.parse_loop_body()?;
                if given.is_empty() {
                    return Ok(Stmt::While { cond, body, line });
                }
                Ok(Self::while_given(given, cond, body, line))
            }
            TokenKind::Kw(Keyword::For) => {
                self.advance();
                // `for i, (a, b) in ..`, `for first, *rest in ..`.
                if self.at_loop_pattern() {
                    return self.parse_for_pattern(line);
                }
                // `for xs:` without `name in` binds each element to `it`.
                let names = if self.at_loop_names() {
                    self.parse_loop_names()?
                } else {
                    vec![IT.to_string()]
                };
                let mut iter = self.parse_expr()?;
                if let [name] = names.as_slice() {
                    say_it_by_name(&mut iter, name);
                }
                self.expect_kind(&TokenKind::Colon, ":")?;
                let mut body = self.parse_loop_body()?;
                if names.len() == 1 {
                    let var = names.into_iter().next().unwrap_or_default();
                    return Ok(Stmt::For {
                        var,
                        iter,
                        body,
                        line,
                    });
                }
                // `for a, b in pairs:` binds each element to a hidden name and unpacks it with
                // a shape-checked `__unpack`, so every later stage sees ordinary statements.
                // `__pairs` turns a map into its `[key, value]` items (`for k, v in counts:`).
                let iter = Expr::Call {
                    name: stdlib::PAIRS_FN.to_string(),
                    args: vec![iter],
                    line,
                };
                let item = self.fresh_hidden("for_item");
                let checked = Expr::Call {
                    name: stdlib::UNPACK_FN.to_string(),
                    args: vec![
                        Expr::Var(item.clone(), line),
                        Expr::IntLit(names.len() as i64, line),
                    ],
                    line,
                };
                let mut prologue: Vec<Stmt> = names
                    .into_iter()
                    .enumerate()
                    .map(|(i, name)| Stmt::Let {
                        name,
                        ty: None,
                        value: Expr::Index {
                            target: Box::new(checked.clone()),
                            index: Box::new(Expr::IntLit(i as i64, line)),
                            line,
                        },
                        line,
                    })
                    .collect();
                prologue.append(&mut body);
                Ok(Stmt::For {
                    var: item,
                    iter,
                    body: prologue,
                    line,
                })
            }
            _ => unreachable!(),
        }
    }

    /// The rest of a `lambda` after the word: parameters, `:`, the body.
    #[inline(never)]
    fn parse_lambda(&mut self, line: usize) -> Result<Expr, LangError> {
        let mut params = Vec::new();
        while !matches!(self.peek_kind(), TokenKind::Colon) {
            let p = self.expect_ident("parameter")?;
            // `lambda x, i=i: ..`: a default, worked out where the lambda is written.
            if matches!(self.peek_kind(), TokenKind::Eq) {
                self.advance();
                let value = self.parse_expr()?;
                params.push(crate::habit_calls::named(p, value, line));
                if matches!(self.peek_kind(), TokenKind::Comma) {
                    self.advance();
                }
                continue;
            }
            params.push(Expr::Var(p, line));
            if matches!(self.peek_kind(), TokenKind::Comma) {
                self.advance();
            }
        }
        self.advance();
        let body = self.parse_expr()?;
        Ok(crate::habit_calls::lambda(params, body, line))
    }

    /// `{1, 2, 3}` and `{x for x in xs}` after the first element: a set, kept as a list
    /// without repeats.
    #[inline(never)]
    fn parse_set_rest(&mut self, first: Expr, line: usize) -> Result<Expr, LangError> {
        let items = if matches!(self.peek_kind(), TokenKind::Kw(Keyword::For)) {
            self.parse_comp_tail(first, line)?
        } else {
            let mut items = vec![first];
            while matches!(self.peek_kind(), TokenKind::Comma) {
                self.advance();
                if matches!(self.peek_kind(), TokenKind::RBrace) {
                    break;
                }
                items.push(self.parse_expr()?);
            }
            Expr::ListLit(items, line)
        };
        self.expect_kind(&TokenKind::RBrace, "}")?;
        Ok(Expr::Call {
            name: crate::habit_calls::UNIQUE_FN.to_string(),
            args: vec![items],
            line,
        })
    }

    /// `{k: v for k, v in pairs}` after `k: v`: a map built from a comprehension.
    #[inline(never)]
    fn parse_map_comp(&mut self, key: Expr, val: Expr, line: usize) -> Result<Expr, LangError> {
        let pair = Expr::ListLit(vec![key, val], line);
        let pairs = self.parse_comp_tail(pair, line)?;
        self.expect_kind(&TokenKind::RBrace, "}")?;
        Ok(Expr::Call {
            name: crate::habit_calls::DICT_FN.to_string(),
            args: vec![pairs],
            line,
        })
    }

    /// `(a, b)` after its first element: a tuple, which is a list here.
    #[inline(never)]
    fn parse_tuple_rest(&mut self, first: Expr, line: usize) -> Result<Expr, LangError> {
        let mut items = vec![first];
        while matches!(self.peek_kind(), TokenKind::Comma) {
            self.advance();
            if matches!(self.peek_kind(), TokenKind::RParen) {
                break;
            }
            items.push(self.parse_expr()?);
        }
        self.expect_kind(&TokenKind::RParen, ")")?;
        Ok(Expr::ListLit(items, self.tuple_at(line)))
    }

    /// `print(a, b)` after the word, with `sep=` of another language.
    #[inline(never)]
    fn parse_print(&mut self, line: usize) -> Result<Expr, LangError> {
        self.expect_kind(&TokenKind::LParen, "(")?;
        let mut args = Vec::new();
        let mut sep = None;
        // `end=".."` and `file=..` (docs/DESIGN_V22.md): what the line ends with and where
        // it goes. `end="\n"` and `file=sys.stdout` are what `print` does anyway.
        let mut end = None;
        let mut file = None;
        while !matches!(self.peek_kind(), TokenKind::RParen) {
            // `print(a, b, sep="-")`.
            if matches!(self.peek_kind(), TokenKind::Ident(w) if matches!(w.as_str(), "sep" | "end" | "file" | "flush"))
                && matches!(self.peek_n(1), TokenKind::Eq)
            {
                let word = self.expect_ident("argument")?;
                self.advance();
                let value = self.parse_expr()?;
                match word.as_str() {
                    "sep" => sep = Some(value),
                    "end" if matches!(&value, Expr::StrLit(s, _) if s == "\n") => {}
                    "end" => end = Some(value),
                    "file" => file = Some(value),
                    _ => {}
                }
            } else if matches!(self.peek_kind(), TokenKind::Star) {
                // `print(*xs)`: every element, each as `print` writes it.
                self.advance();
                let value = self.parse_expr()?;
                args.push(crate::habit_calls::spread(value, false, line));
            } else {
                args.push(self.parse_expr()?);
            }
            if matches!(self.peek_kind(), TokenKind::Comma) {
                self.advance();
            } else {
                break;
            }
        }
        self.expect_kind(&TokenKind::RParen, ")")?;
        if crate::habit_calls::has_spread(&args) {
            let (all, _) = crate::habit_calls::gather(args, line);
            let item = "__py_v";
            let texts = Expr::ListComp {
                item: Box::new(Expr::Call {
                    name: "str".to_string(),
                    args: vec![Expr::Var(item.to_string(), line)],
                    line,
                }),
                vars: vec![item.to_string()],
                iter: Box::new(all),
                cond: None,
                line,
            };
            let joined = Expr::MethodCall {
                target: Box::new(sep.clone().unwrap_or(Expr::StrLit(" ".into(), line))),
                method: "join".to_string(),
                args: vec![texts],
                line,
            };
            if end.is_some() || file.is_some() {
                return Ok(Self::print_elsewhere(
                    vec![joined],
                    Some(Expr::StrLit("".into(), line)),
                    end,
                    file,
                    line,
                ));
            }
            return Ok(Expr::Print {
                args: vec![joined],
                line,
            });
        }
        if end.is_some() || file.is_some() {
            return Ok(Self::print_elsewhere(args, sep, end, file, line));
        }
        if let Some(sep) = sep {
            let texts = args
                .into_iter()
                .map(|a| Expr::Call {
                    name: "str".to_string(),
                    args: vec![a],
                    line,
                })
                .collect();
            args = vec![Expr::MethodCall {
                target: Box::new(sep),
                method: "join".to_string(),
                args: vec![Expr::ListLit(texts, line)],
                line,
            }];
        }
        Ok(Expr::Print { args, line })
    }

    /// `print(.., end="")`, `print(.., file=sys.stderr)`, `print(.., file=f)`: the text
    /// `print` would write, with its end, given to what writes it there.
    #[inline(never)]
    fn print_elsewhere(
        args: Vec<Expr>,
        sep: Option<Expr>,
        end: Option<Expr>,
        file: Option<Expr>,
        line: usize,
    ) -> Expr {
        let call = |name: &str, args: Vec<Expr>| Expr::Call {
            name: name.to_string(),
            args,
            line,
        };
        let texts: Vec<Expr> = args.into_iter().map(|a| call("str", vec![a])).collect();
        let text = Expr::MethodCall {
            target: Box::new(sep.unwrap_or(Expr::StrLit(" ".into(), line))),
            method: "join".to_string(),
            args: vec![Expr::ListLit(texts, line)],
            line,
        };
        let whole = Expr::Binary {
            op: BinOp::Add,
            left: Box::new(text),
            right: Box::new(end.unwrap_or(Expr::StrLit("\n".into(), line))),
            line,
        };
        let std_stream = |e: &Expr| match e {
            Expr::FieldAccess { target, field, .. } => match &**target {
                Expr::Var(m, _) if m == "sys" => Some(field == "stderr"),
                _ => None,
            },
            _ => None,
        };
        match file.as_ref().map(|f| (std_stream(f), f)) {
            None | Some((Some(false), _)) => call(crate::pyrt::OUT_FN, vec![whole]),
            Some((Some(true), _)) => call(crate::pyrt::ERR_FN, vec![whole]),
            Some((None, f)) => call(crate::habit_calls::FWRITE_FN, vec![f.clone(), whole]),
        }
    }

    #[inline(never)]
    fn parse_value_call(&mut self, callee: Expr, line: usize) -> Result<Expr, LangError> {
        self.advance();
        let mut args = vec![callee];
        args.extend(self.parse_arg_list()?);
        self.expect_kind(&TokenKind::RParen, ")")?;
        Ok(Expr::Call {
            name: crate::habit_lift::APPLY.to_string(),
            args,
            line,
        })
    }

    /// `def helper(x):` inside a function: kept aside with the function it stands in, and
    /// no statement of that function's body.
    #[inline(never)]
    fn parse_nested_fn(&mut self) -> Result<Vec<Stmt>, LangError> {
        let outer = (
            self.fn_name.take(),
            self.fn_line,
            self.loops,
            self.loop_head,
        );
        self.loops = 0;
        self.loop_head = false;
        let decl = self.parse_fn_decl();
        (self.fn_name, self.fn_line, self.loops, self.loop_head) = outer;
        self.fn_head = false;
        let decl = decl?;
        self.nested.push(crate::habit_lift::Nested {
            outer_line: self.fn_line,
            decl,
        });
        Ok(std::mem::take(&mut self.kept))
    }

    fn at_decorator(&self) -> bool {
        matches!(self.peek_kind(), TokenKind::At) && matches!(self.peek_n(1), TokenKind::Ident(_))
    }

    /// `@dataclass` and the class under it, or decorators above a function of the script
    /// (docs/DESIGN_V34.md): `@cache` / `@lru_cache(..)` keep each result by its arguments,
    /// any other `@deco` makes the function's name the value `deco(function)`.
    #[inline(never)]
    #[allow(clippy::type_complexity)]
    fn parse_decorated(&mut self) -> Result<Option<(Vec<FnDecl>, Vec<Stmt>)>, LangError> {
        let first_line = self.line();
        // Each as its dotted name, its arguments when it has parentheses, and its line.
        let mut decorators: Vec<(Vec<String>, Option<Vec<Expr>>, usize)> = Vec::new();
        while self.at_decorator() {
            let line = self.line();
            self.advance();
            let mut path = vec![self.expect_ident("the decorator's name")?];
            while matches!(self.peek_kind(), TokenKind::Dot) {
                self.advance();
                path.push(self.expect_ident("the decorator's name")?);
            }
            let args = if matches!(self.peek_kind(), TokenKind::LParen) {
                self.advance();
                let args = self.parse_arg_list()?;
                self.expect_kind(&TokenKind::RParen, ")")?;
                Some(args)
            } else {
                None
            };
            self.consume_newline_or_eof()?;
            self.skip_newlines();
            decorators.push((path, args, line));
        }
        let last = |path: &[String]| path.last().cloned().unwrap_or_default();
        let at_class = matches!(self.peek_kind(), TokenKind::Ident(s) if s == "class");
        if at_class {
            if let Some((path, _, line)) =
                decorators.iter().find(|(p, _, _)| last(p) != "dataclass")
            {
                return Err(LangError::ParseError {
                    line: *line,
                    msg: format!(
                        "The decorator `@{}` is not there above a class: `@dataclass` is the only one",
                        path.join(".")
                    ),
                });
            }
            self.parse_class(true)?;
            return Ok(None);
        }
        if !matches!(self.peek_kind(), TokenKind::Kw(Keyword::Fn)) {
            return Err(LangError::ParseError {
                line: first_line,
                msg: "A decorator stands above a `def` or a `class`".into(),
            });
        }
        let mut decl = self.parse_fn_decl()?;
        let name = decl.name.clone();
        let line = decl.line;
        let mut made = Vec::new();
        let mut stmts = Vec::new();
        // The value the name ends with: the decorators applied from the lowest up.
        let mut value: Option<Expr> = None;
        for (path, args, d_line) in decorators.into_iter().rev() {
            let word = last(&path);
            let caching = matches!(word.as_str(), "cache" | "lru_cache")
                && (path.len() == 1 || path[0] == "functools");
            if caching {
                if value.is_some() {
                    return Err(LangError::ParseError {
                        line: d_line,
                        msg: format!(
                            "`@{word}` stands right above the `def` it keeps the results of"
                        ),
                    });
                }
                stmts.push(Self::cached(&mut decl, line));
                continue;
            }
            if path.len() > 1
                || matches!(word.as_str(), "staticmethod" | "classmethod" | "property")
            {
                return Err(LangError::ParseError {
                    line: d_line,
                    msg: format!(
                        "The decorator `@{}` is not there: `@cache`, `@lru_cache`, a decorator written in the program, and `@dataclass` above a `class` are",
                        path.join(".")
                    ),
                });
            }
            let inner = value.take().unwrap_or_else(|| {
                // The function itself under another name; its own name becomes a value.
                let hidden = format!("__py_d_{name}");
                Expr::Var(hidden, line)
            });
            let deco = match args {
                None => Expr::Var(word.clone(), d_line),
                Some(args) => Expr::Call {
                    name: word.clone(),
                    args,
                    line: d_line,
                },
            };
            value = Some(match deco {
                Expr::Var(w, l) => Expr::Call {
                    name: w,
                    args: vec![inner],
                    line: l,
                },
                made_call => Expr::Call {
                    name: crate::habit_lift::APPLY.to_string(),
                    args: vec![made_call, inner],
                    line: d_line,
                },
            });
        }
        if let Some(value) = value {
            let hidden = format!("__py_d_{name}");
            for sig in &mut self.sigs {
                if sig.name == name {
                    sig.name = hidden.clone();
                }
            }
            decl.name = hidden;
            stmts.push(Stmt::Assign {
                name: name.clone(),
                value,
                line,
            });
        }
        made.push(decl);
        Ok(Some((made, stmts)))
    }

    /// `@cache` above `def f(a, b)`: `f` first looks for its arguments `[a, b]` in a map of
    /// the script and keeps what each `return` gives there. One frame per call, as before.
    fn cached(decl: &mut FnDecl, line: usize) -> Stmt {
        let memo = format!("__py_memo_{}", decl.name);
        let var = |n: &str| Expr::Var(n.to_string(), line);
        let params: Vec<Expr> = decl.params.iter().map(|p| var(&p.name)).collect();
        let key = match params.as_slice() {
            [one] => one.clone(),
            _ => Expr::ListLit(params.clone(), line),
        };
        fn keep(body: Vec<Stmt>, memo: &str) -> Vec<Stmt> {
            let mut out = Vec::with_capacity(body.len());
            for s in body {
                match s {
                    Stmt::Return { value, line } => {
                        let var = |n: &str| Expr::Var(n.to_string(), line);
                        out.push(Stmt::Assign {
                            name: "__py_value".into(),
                            value: value.unwrap_or(Expr::UnitLit(line)),
                            line,
                        });
                        out.push(Stmt::IndexAssign {
                            target: var(memo),
                            index: var("__py_key"),
                            op: None,
                            value: var("__py_value"),
                            line,
                        });
                        out.push(Stmt::Return {
                            value: Some(var("__py_value")),
                            line,
                        });
                    }
                    Stmt::If {
                        cond,
                        then_body,
                        else_body,
                        line,
                    } => out.push(Stmt::If {
                        cond,
                        then_body: keep(then_body, memo),
                        else_body: keep(else_body, memo),
                        line,
                    }),
                    Stmt::While { cond, body, line } => out.push(Stmt::While {
                        cond,
                        body: keep(body, memo),
                        line,
                    }),
                    Stmt::For {
                        var,
                        iter,
                        body,
                        line,
                    } => out.push(Stmt::For {
                        var,
                        iter,
                        body: keep(body, memo),
                        line,
                    }),
                    Stmt::Try {
                        body,
                        err_name,
                        handler,
                        recover_only,
                        line,
                    } => out.push(Stmt::Try {
                        body: keep(body, memo),
                        err_name,
                        handler: keep(handler, memo),
                        recover_only,
                        line,
                    }),
                    other => out.push(other),
                }
            }
            out
        }
        let body = std::mem::take(&mut decl.body);
        let mut all = vec![
            Stmt::Assign {
                name: "__py_key".into(),
                value: key,
                line,
            },
            Stmt::If {
                cond: Expr::MethodCall {
                    target: Box::new(var(&memo)),
                    method: "contains".into(),
                    args: vec![var("__py_key")],
                    line,
                },
                then_body: vec![Stmt::Return {
                    value: Some(Expr::Index {
                        target: Box::new(var(&memo)),
                        index: Box::new(var("__py_key")),
                        line,
                    }),
                    line,
                }],
                else_body: Vec::new(),
                line,
            },
        ];
        all.extend(keep(body, &memo));
        decl.body = all;
        Stmt::Assign {
            name: memo,
            value: Expr::MapLit(Vec::new(), line),
            line,
        }
    }

    /// `class Name:` / `class Name(Base):` with its methods and the names set at its head.
    #[inline(never)]
    fn parse_class(&mut self, dataclass: bool) -> Result<(), LangError> {
        let line = self.line();
        self.advance();
        let name = self.expect_ident("class")?;
        let mut bases = Vec::new();
        if matches!(self.peek_kind(), TokenKind::LParen) {
            self.advance();
            while !matches!(self.peek_kind(), TokenKind::RParen | TokenKind::Eof) {
                let mut base = self.expect_ident("the base class")?;
                while matches!(self.peek_kind(), TokenKind::Dot) {
                    self.advance();
                    base = self.expect_ident("the base class")?;
                }
                bases.push(base);
                if matches!(self.peek_kind(), TokenKind::Comma) {
                    self.advance();
                } else {
                    break;
                }
            }
            self.expect_kind(&TokenKind::RParen, ")")?;
        }
        self.expect_kind(&TokenKind::Colon, ":")?;
        let mut class = crate::habit_lift::ClassDecl {
            name,
            bases,
            methods: Vec::new(),
            fields: Vec::new(),
            dataclass,
            properties: Vec::new(),
            statics: Vec::new(),
            line,
        };
        if !matches!(self.peek_kind(), TokenKind::Newline) {
            // `class Missing(Exception): pass`
            self.parse_stmt_line()?;
            self.classes.push(class);
            return Ok(());
        }
        self.skip_newlines();
        self.expect_kind(&TokenKind::Indent, "indented class block")?;
        self.skip_newlines();
        while !matches!(self.peek_kind(), TokenKind::Dedent | TokenKind::Eof) {
            let at = self.line();
            match self.peek_kind().clone() {
                TokenKind::Kw(Keyword::Fn) => {
                    let decl = self.parse_fn_decl()?;
                    // A method is called on a value, never by its bare name.
                    let sig = self.sigs.pop();
                    class.methods.push((decl, sig));
                }
                TokenKind::At => {
                    self.advance();
                    let mut word = self.expect_ident("the decorator")?;
                    while matches!(self.peek_kind(), TokenKind::Dot) {
                        self.advance();
                        word = self.expect_ident("the decorator")?;
                    }
                    self.consume_newline_or_eof()?;
                    self.skip_newlines();
                    if !matches!(self.peek_kind(), TokenKind::Kw(Keyword::Fn)) {
                        return Err(LangError::ParseError {
                            line: at,
                            msg: format!("`@{word}` in a class stands right above a method"),
                        });
                    }
                    let decl = self.parse_fn_decl()?;
                    let sig = self.sigs.pop();
                    match word.as_str() {
                        // `@cached_property` works its value out again: the same value.
                        "property" | "cached_property" => {
                            class.properties.push(decl.name.clone());
                            class.methods.push((decl, sig));
                        }
                        "abstractmethod" => class.methods.push((decl, sig)),
                        // `@x.setter`: what `b.x = v` calls.
                        "setter" => {
                            let mut decl = decl;
                            decl.name = format!("__set_{}", decl.name);
                            class.methods.push((decl, sig));
                        }
                        "staticmethod" => class.statics.push((decl, sig, false)),
                        "classmethod" => class.statics.push((decl, sig, true)),
                        _ => {
                            return Err(LangError::ParseError {
                                line: at,
                                msg: format!("The decorator `@{word}` inside a class is not there: `@property`, `@staticmethod` and `@classmethod` are"),
                            })
                        }
                    }
                }
                TokenKind::Ident(word) if word == "pass" => {
                    self.advance();
                    self.consume_newline_or_eof()?;
                }
                TokenKind::Str(_) => {
                    self.advance();
                    self.consume_newline_or_eof()?;
                }
                TokenKind::Ident(field) => {
                    self.advance();
                    // `x: int`, `y: int = 0`, `LIMIT = 5`.
                    if matches!(self.peek_kind(), TokenKind::Colon) {
                        self.advance();
                        let mut depth = 0usize;
                        loop {
                            match self.peek_kind() {
                                TokenKind::LBracket | TokenKind::LParen => depth += 1,
                                TokenKind::RBracket | TokenKind::RParen => {
                                    depth = depth.saturating_sub(1)
                                }
                                TokenKind::Eq | TokenKind::Newline | TokenKind::Eof
                                    if depth == 0 =>
                                {
                                    break
                                }
                                TokenKind::Eof => break,
                                _ => {}
                            }
                            self.advance();
                        }
                    }
                    let default = if matches!(self.peek_kind(), TokenKind::Eq) {
                        self.advance();
                        Some(self.parse_expr()?)
                    } else {
                        None
                    };
                    self.consume_newline_or_eof()?;
                    if !field.starts_with("__") {
                        class.fields.push((field, default, at));
                    }
                }
                other => {
                    return Err(LangError::ParseError {
                        line: at,
                        msg: format!("Unexpected {other:?} in a class: a class holds methods (`def name(self, ..):`) and names with their first values"),
                    });
                }
            }
            self.skip_newlines();
        }
        if matches!(self.peek_kind(), TokenKind::Dedent) {
            self.advance();
        }
        self.classes.push(class);
        Ok(())
    }

    /// Whether the line is `with value as name:` (or `with value:`): the word `with`, not
    /// assigned or called, on a line that ends with the `:` of a block.
    fn at_with(&self) -> bool {
        if !matches!(self.peek_kind(), TokenKind::Ident(s) if s == "with")
            || !matches!(self.peek_n(1), TokenKind::Ident(_))
        {
            return false;
        }
        let mut depth = 0usize;
        let mut k = self.pos;
        let mut last_colon = false;
        while let Some(t) = self.tokens.get(k) {
            match t.kind {
                TokenKind::LParen | TokenKind::LBracket | TokenKind::LBrace => depth += 1,
                TokenKind::RParen | TokenKind::RBracket | TokenKind::RBrace => {
                    depth = depth.saturating_sub(1)
                }
                TokenKind::Newline | TokenKind::Eof if depth == 0 => break,
                _ => {}
            }
            // `with open(p) as f: f.write(x)`: the block on the line itself.
            last_colon |= depth == 0 && matches!(t.kind, TokenKind::Colon);
            k += 1;
        }
        last_colon
    }

    /// `with open(path) as f:` and its block (docs/DESIGN_V22.md): the name is given the
    /// value and the block's lines follow as lines of the place the `with` stands in, so
    /// what they set lives on after it, as in Python. A file needs no closing here: what
    /// is written to it is in the file when `write` returns.
    #[inline(never)]
    fn parse_with(&mut self) -> Result<Vec<Stmt>, LangError> {
        let line = self.line();
        self.advance();
        let mut out = Vec::new();
        loop {
            let value = self.parse_expr()?;
            if matches!(self.peek_kind(), TokenKind::Ident(s) if s == "as") {
                self.advance();
                let name = self.expect_ident("the name after `as`")?;
                out.push(Stmt::Assign { name, value, line });
            } else {
                out.push(Stmt::Expr { expr: value, line });
            }
            if matches!(self.peek_kind(), TokenKind::Comma) {
                self.advance();
            } else {
                break;
            }
        }
        self.expect_kind(&TokenKind::Colon, ":")?;
        out.extend(self.parse_stmt_block()?);
        Ok(out)
    }

    /// `"{} of {}".format(a, b)`, `"{0}-{1}"`, `"{name:>4}".format(name=..)`: the text with
    /// each `{..}` filled by the argument it names.
    #[inline(never)]
    fn parse_format_call(&mut self, parts: Vec<StrPart>, line: usize) -> Result<Expr, LangError> {
        self.advance(); // .
        self.advance(); // format
        self.expect_kind(&TokenKind::LParen, "(")?;
        let args = self.parse_arg_list()?;
        self.expect_kind(&TokenKind::RParen, ")")?;
        let bad = |msg: String| LangError::ParseError { line, msg };
        let mut next = 0usize;
        // In a program read by Python's rules a string keeps its braces as text: the
        // fields of `.format` are found here (docs/DESIGN_V25.md).
        let parts = if self.python {
            format_fields(parts, line)
        } else {
            parts
        };
        let mut out = Vec::with_capacity(parts.len());
        for part in parts {
            let src = match part {
                StrPart::Lit(s) => {
                    out.push(InterpPart::Lit(s));
                    continue;
                }
                StrPart::Expr { src, .. } => src,
            };
            let (which, format) = split_format(&src);
            let which = which.trim();
            let found = if which.is_empty() || which.chars().all(|c| c.is_ascii_digit()) {
                let at = if which.is_empty() {
                    next += 1;
                    next - 1
                } else {
                    which.parse().unwrap_or(usize::MAX)
                };
                args.iter()
                    .filter(|a| crate::habit_calls::named_parts(a).is_none())
                    .nth(at)
                    .cloned()
            } else {
                args.iter()
                    .filter_map(crate::habit_calls::named_parts)
                    .find(|(name, _)| *name == which)
                    .map(|(_, value)| value.clone())
            };
            let Some(value) = found else {
                return Err(bad(format!(
                    "`.format(..)` is given no value for `{{{which}}}`: a `{{}}` takes the next argument, `{{0}}` the one at that place, `{{name}}` the one given as `name=..`"
                )));
            };
            out.push(InterpPart::Expr(match format {
                Some(format) => {
                    let wide = self.wider_format(format);
                    let format = if wide {
                        format
                    } else {
                        format.strip_suffix('d').unwrap_or(format)
                    };
                    if !format.contains('{') && !format.is_empty() && !wide {
                        crate::stdlib::parse_format(format).map_err(bad)?;
                    }
                    if format.is_empty() {
                        value
                    } else if wide {
                        let spec = self.format_expr(format, line)?;
                        crate::habit_calls::call(crate::pyrt::FMT_FN, vec![value, spec], line)
                    } else {
                        Expr::Call {
                            name: crate::stdlib::FMT_FN.to_string(),
                            args: vec![value, self.format_expr(format, line)?],
                            line,
                        }
                    }
                }
                None => value,
            }));
        }
        Ok(Expr::StrInterp(out, line))
    }

    /// `xs[a:b:step]` at its second `:`.
    #[inline(never)]
    fn parse_step_slice(
        &mut self,
        list: Expr,
        start: Expr,
        end: Expr,
        line: usize,
    ) -> Result<Expr, LangError> {
        self.advance();
        let step = if matches!(self.peek_kind(), TokenKind::RBracket) {
            Expr::IntLit(1, line)
        } else {
            self.parse_expr()?
        };
        self.expect_kind(&TokenKind::RBracket, "]")?;
        Ok(Expr::Call {
            name: crate::habit_calls::STEP_FN.to_string(),
            args: vec![list, start, end, step],
            line,
        })
    }

    #[inline(never)]
    fn parse_named_arg(&mut self, line: usize) -> Result<Expr, LangError> {
        let name = self.expect_ident("argument")?;
        self.advance();
        let value = self.parse_expr()?;
        Ok(crate::habit_calls::named(name, value, line))
    }

    /// `return a, b`: the values after the first, with it, as one list.
    #[inline(never)]
    fn parse_return_list(&mut self, first: Expr, line: usize) -> Result<Expr, LangError> {
        let mut items = vec![first];
        while matches!(self.peek_kind(), TokenKind::Comma) {
            self.advance();
            items.push(self.parse_expr()?);
        }
        Ok(Expr::ListLit(items, self.tuple_at(line)))
    }

    /// The line of a literal that is a tuple where Python's rules hold.
    fn tuple_at(&self, line: usize) -> usize {
        if self.python {
            tuple_line(line)
        } else {
            line
        }
    }

    /// Whether the statement `lhs` is `xs.sort(key=.., reverse=..)` or `xs.extend(ys)`,
    /// which change `xs`.
    #[inline(never)]
    fn is_habit_assignment(&self, lhs: &Expr) -> bool {
        crate::habit_calls::as_assignment(lhs).is_some()
            && !(matches!(lhs, Expr::MethodCall { method, .. } if method == "extend")
                && self.declares_fn("extend"))
    }

    /// The assignment such a statement is: `xs = sorted(xs, ..)`, `xs = xs + ys`.
    #[inline(never)]
    fn habit_assignment(&mut self, lhs: &Expr, line: usize) -> Result<Vec<Stmt>, LangError> {
        let (target, value) =
            crate::habit_calls::as_assignment(lhs).unwrap_or((lhs.clone(), Expr::UnitLit(line)));
        if self.python {
            // The list itself changes, under every name it has (docs/DESIGN_V69.md).
            let place = matches!(
                target,
                Expr::Var(..) | Expr::Index { .. } | Expr::FieldAccess { .. }
            );
            return Ok(vec![match value {
                // `m.setdefault(k, []).extend(xs)`: the list a call gives.
                Expr::Binary {
                    op: BinOp::Add,
                    right,
                    ..
                } if !place => Stmt::Expr {
                    expr: Expr::Call {
                        name: "__py_extend".to_string(),
                        args: vec![target, *right],
                        line,
                    },
                    line,
                },
                Expr::Binary {
                    op: BinOp::Add,
                    right,
                    ..
                } => Self::make_assign(target, Some(CompoundOp::AddAssign), *right, line)?,
                sorted => Self::fill(target, sorted, line),
            }]);
        }
        Ok(vec![Self::make_assign(target, None, value, line)?])
    }

    /// `xs` holds what `value` gives, as the list it is.
    fn fill(target: Expr, value: Expr, line: usize) -> Stmt {
        Stmt::Expr {
            expr: Expr::Call {
                name: crate::pyrt::FILL_FN.to_string(),
                args: vec![target, value],
                line,
            },
            line,
        }
    }

    /// `a = b = 0`, after `a = b` was read: every name gets the value, worked out once.
    #[inline(never)]
    fn parse_chained_assign(
        &mut self,
        lhs: Expr,
        value: Expr,
        line: usize,
    ) -> Result<Vec<Stmt>, LangError> {
        let mut targets = vec![lhs, value];
        let mut last = None;
        while matches!(self.peek_kind(), TokenKind::Eq) {
            self.advance();
            let next = self.parse_expr()?;
            if matches!(self.peek_kind(), TokenKind::Eq) {
                targets.push(next);
            } else {
                last = Some(next);
            }
        }
        let hidden = self.fresh_hidden("same");
        let mut out = vec![Stmt::Let {
            name: hidden.clone(),
            ty: None,
            value: last.unwrap_or(Expr::UnitLit(line)),
            line,
        }];
        for target in targets.into_iter().rev() {
            out.push(Self::make_assign(
                target,
                None,
                Expr::Var(hidden.clone(), line),
                line,
            )?);
        }
        Ok(out)
    }

    /// `left // right`: the division rounded down, as in Python.
    #[inline(never)]
    fn parse_floor_div(&mut self, left: Expr) -> Result<Expr, LangError> {
        let line = self.line();
        self.bump_depth()?;
        self.advance();
        let right = self.parse_unary()?;
        Ok(Expr::Call {
            name: crate::habit_calls::FLOOR_DIV_FN.to_string(),
            args: vec![left, right],
            line,
        })
    }

    /// `assert` and `del` lines, if the line is one.
    #[inline(never)]
    fn parse_habit_stmt(&mut self, line: usize) -> Result<Option<Vec<Stmt>>, LangError> {
        // `assert cond`, `assert cond, "message"`: stops with the message when `cond` fails.
        if matches!(self.peek_kind(), TokenKind::Ident(s) if s == "assert")
            && !matches!(
                self.peek_n(1),
                TokenKind::Eq
                    | TokenKind::PlusEq
                    | TokenKind::MinusEq
                    | TokenKind::Dot
                    | TokenKind::LBracket
                    | TokenKind::LParen
                    | TokenKind::Comma
                    | TokenKind::Colon
                    | TokenKind::Newline
                    | TokenKind::Eof
            )
        {
            self.advance();
            let cond = self.parse_expr()?;
            let message = if matches!(self.peek_kind(), TokenKind::Comma) {
                self.advance();
                self.parse_expr()?
            } else {
                Expr::StrLit(format!("Assertion failed (line {line})"), line)
            };
            return Ok(Some(vec![Stmt::If {
                cond: Expr::Unary {
                    op: UnaryOp::Not,
                    expr: Box::new(cond),
                    line,
                },
                then_body: vec![Stmt::Raise {
                    value: message,
                    line,
                }],
                else_body: Vec::new(),
                line,
            }]));
        }
        // `del m[key]`, `del xs[i]`.
        if matches!(self.peek_kind(), TokenKind::Ident(s) if s == "del")
            && matches!(self.peek_n(1), TokenKind::Ident(_))
            && matches!(self.peek_n(2), TokenKind::LBracket | TokenKind::Dot)
        {
            self.advance();
            let target = self.parse_expr()?;
            if let Expr::Index { target, index, .. } = target {
                return Ok(Some(vec![Stmt::Expr {
                    expr: Expr::Call {
                        name: crate::habit_calls::DEL_FN.to_string(),
                        args: vec![*target, *index],
                        line,
                    },
                    line,
                }]));
            }
            // `del xs[a:b]`: the part replaced by nothing.
            if let Expr::MethodCall {
                ref method,
                ref args,
                ..
            } = target
            {
                if self.python && method == "slice" && args.len() == 2 {
                    let (from, to) = (args[0].clone(), args[1].clone());
                    let Expr::MethodCall { target, .. } = target else {
                        return Ok(None);
                    };
                    return Ok(Some(vec![Stmt::Expr {
                        expr: Expr::Call {
                            name: "__py_del_step".into(),
                            args: vec![*target, from, to, Expr::IntLit(1, line)],
                            line,
                        },
                        line,
                    }]));
                }
                if method == "slice" && args.len() == 2 {
                    let cut =
                        Self::make_assign(target, None, Expr::ListLit(Vec::new(), line), line)?;
                    return Ok(Some(vec![cut]));
                }
            }
            // `del xs[::3]`.
            if let Expr::Call { name, args, .. } = &target {
                if name == crate::habit_calls::STEP_FN {
                    return Ok(Some(vec![Stmt::Expr {
                        expr: Expr::Call {
                            name: "__py_del_step".into(),
                            args: args.clone(),
                            line,
                        },
                        line,
                    }]));
                }
            }
            return Err(LangError::ParseError {
                line,
                msg: "`del` removes one element or one part: `del m[key]`, `del xs[i]` or `del xs[a:b]`".into(),
            });
        }
        Ok(None)
    }

    /// Whether the program declares a function or a method named `name` anywhere.
    fn declares_fn(&self, name: &str) -> bool {
        // `fn name(`, or a head without `fn`: `name(..) = ..` at the start of a line.
        self.tokens.windows(3).any(|w| {
            matches!(&w[1].kind, TokenKind::Ident(n) if n == name)
                && matches!(w[2].kind, TokenKind::LParen)
                && matches!(
                    w[0].kind,
                    TokenKind::Kw(Keyword::Fn)
                        | TokenKind::Newline
                        | TokenKind::Indent
                        | TokenKind::Dedent
                )
        })
    }

    /// `true` at `match value:` whose block starts with `case`: the word is a name anywhere
    /// else (`match = 3`, `match(x)`).
    fn at_match(&self) -> bool {
        if !matches!(self.peek_kind(), TokenKind::Ident(s) if s == "match")
            || matches!(
                self.peek_n(1),
                TokenKind::Eq | TokenKind::Colon | TokenKind::Newline | TokenKind::Dot
            )
        {
            return false;
        }
        let mut i = 1;
        loop {
            match self.peek_n(i) {
                TokenKind::Newline => break,
                TokenKind::Eof | TokenKind::Indent | TokenKind::Dedent => return false,
                _ => i += 1,
            }
        }
        matches!(self.peek_n(i - 1), TokenKind::Colon)
            && matches!(self.peek_n(i + 1), TokenKind::Indent)
            && matches!(self.peek_n(i + 2), TokenKind::Ident(s) if s == "case")
    }

    /// `match value:` with `case pattern:` blocks, as an `if` chain over a hidden name. A
    /// pattern is a value (`1`, `"a"`, `-1`, `true`, `None`), several with `|`, a name that
    /// takes the value, or `_`; `case pattern if cond:` adds a condition. A value no case
    /// takes stops the program, unlike in Python: a forgotten case is an error, not silence.
    fn parse_match(&mut self) -> Result<Vec<Stmt>, LangError> {
        let line = self.line();
        self.advance(); // match
        let subject = self.parse_expr()?;
        self.expect_kind(&TokenKind::Colon, ":")?;
        self.skip_newlines();
        self.expect_kind(&TokenKind::Indent, "indented block")?;
        let hidden = self.fresh_hidden("match");
        let value = || Expr::Var(hidden.clone(), line);
        // (condition, statements run first, body); `None` takes everything.
        let mut cases: Vec<(Option<Expr>, Vec<Stmt>)> = Vec::new();
        let mut complete = false;
        self.skip_newlines();
        while matches!(self.peek_kind(), TokenKind::Ident(s) if s == "case") {
            let case_line = self.line();
            self.advance();
            let mut cond: Option<Expr> = None;
            let mut binds: Vec<Stmt> = Vec::new();
            let mut catch_all = false;
            if self.python {
                let case = self.parse_python_case(value(), case_line)?;
                complete |= case.0.is_none();
                cases.push(case);
                continue;
            }
            loop {
                let alt = match self.peek_kind().clone() {
                    TokenKind::Ident(name)
                        if matches!(
                            self.peek_n(1),
                            TokenKind::Colon | TokenKind::Kw(Keyword::If)
                        ) || matches!(self.peek_n(1), TokenKind::Ident(w) if w == crate::habits::CASE_OR) =>
                    {
                        self.advance();
                        if name != "_" {
                            binds.push(Stmt::Let {
                                name,
                                ty: None,
                                value: value(),
                                line: case_line,
                            });
                        }
                        None
                    }
                    _ => Some(self.parse_unary()?),
                };
                match alt {
                    None => catch_all = true,
                    Some(pattern) => {
                        let test = Expr::Binary {
                            op: BinOp::Eq,
                            left: Box::new(value()),
                            right: Box::new(pattern),
                            line: case_line,
                        };
                        cond = Some(match cond {
                            None => test,
                            Some(earlier) => Expr::Binary {
                                op: BinOp::Or,
                                left: Box::new(earlier),
                                right: Box::new(test),
                                line: case_line,
                            },
                        });
                    }
                }
                if matches!(self.peek_kind(), TokenKind::Ident(w) if w == crate::habits::CASE_OR) {
                    self.advance();
                } else {
                    break;
                }
            }
            if catch_all {
                cond = None;
            }
            let guard = if self.match_kw(Keyword::If) {
                Some(self.parse_expr()?)
            } else {
                None
            };
            self.expect_kind(&TokenKind::Colon, ":")?;
            let mut body = self.parse_stmt_block()?;
            self.skip_newlines();
            if complete {
                return Err(LangError::ParseError {
                    line: case_line,
                    msg: "This `case` can never run: a case above it takes every value".into(),
                });
            }
            // A guard reads the names its pattern binds, so it is tested inside.
            let cond = match (cond, guard) {
                (cond, None) => cond,
                (None, Some(guard)) if binds.is_empty() => Some(guard),
                (Some(cond), Some(guard)) if binds.is_empty() => Some(Expr::Binary {
                    op: BinOp::And,
                    left: Box::new(cond),
                    right: Box::new(guard),
                    line: case_line,
                }),
                (_, Some(_)) => {
                    return Err(LangError::ParseError {
                        line: case_line,
                        msg: "A `case` that takes the value under a name cannot also have an `if`: write `case _ if cond:` and use the matched value's own name".into(),
                    });
                }
            };
            complete = cond.is_none();
            binds.append(&mut body);
            cases.push((cond, binds));
        }
        if !matches!(self.peek_kind(), TokenKind::Dedent | TokenKind::Eof) {
            return Err(LangError::ParseError {
                line: self.line(),
                msg: "A `match` block holds `case pattern:` blocks only".into(),
            });
        }
        if matches!(self.peek_kind(), TokenKind::Dedent) {
            self.advance();
        }
        // The last `else`: no case took the value.
        // Python goes on when no case takes the value.
        let mut chain: Vec<Stmt> = if complete || self.python {
            Vec::new()
        } else {
            vec![Stmt::Raise {
                value: Expr::StrInterp(
                    vec![
                        InterpPart::Lit(format!("No `case` of the `match` on line {line} takes ")),
                        InterpPart::Expr(Expr::Call {
                            name: "json_encode".to_string(),
                            args: vec![value()],
                            line,
                        }),
                        InterpPart::Lit(
                            "; add the case, or `case _:` for every other value".into(),
                        ),
                    ],
                    line,
                ),
                line,
            }]
        };
        for (cond, body) in cases.into_iter().rev() {
            chain = match cond {
                None => body,
                Some(cond) => vec![Stmt::If {
                    cond,
                    then_body: body,
                    else_body: chain,
                    line,
                }],
            };
        }
        let mut out = vec![Stmt::Let {
            name: hidden,
            ty: None,
            value: subject,
            line,
        }];
        out.append(&mut chain);
        Ok(out)
    }

    /// `true` when the tokens ahead are `name [, name]* in` (a named loop).
    /// A pattern of Python's `case`, asked of `value`: what must hold, and the names it gives.
    #[allow(clippy::type_complexity)]
    fn parse_case(
        &mut self,
        value: Expr,
        line: usize,
    ) -> Result<(Vec<Expr>, Vec<(String, Expr)>), LangError> {
        let first = self.parse_case_or(value.clone(), line)?;
        if !matches!(self.peek_kind(), TokenKind::Comma) {
            return Ok(first);
        }
        // `case a, b:` without brackets: read again as a row of patterns.
        let mut tests = vec![self.case_row(&value, line)];
        let mut names = Vec::new();
        let mut n = 0i64;
        let mut part = Some(first);
        loop {
            let at = Expr::Index {
                target: Box::new(value.clone()),
                index: Box::new(Expr::IntLit(n, line)),
                line,
            };
            let (t, b) = match part.take() {
                // The first was asked of the whole value: ask it of the first part.
                Some((t, b)) => {
                    let swap = |mut e: Expr| {
                        crate::desugar::walk_expr(&mut e, &mut |x| {
                            if *x == value {
                                *x = at.clone();
                            }
                        });
                        e
                    };
                    (
                        t.into_iter().map(swap).collect(),
                        b.into_iter().map(|(k, e)| (k, swap(e))).collect(),
                    )
                }
                None => self.parse_case_or(at, line)?,
            };
            tests.extend(t);
            names.extend(b);
            n += 1;
            if !matches!(self.peek_kind(), TokenKind::Comma) {
                break;
            }
            self.advance();
            if matches!(self.peek_kind(), TokenKind::Colon) {
                break;
            }
        }
        tests.insert(1, self.case_length(&value, BinOp::Eq, n, line));
        Ok((tests, names))
    }

    fn case_row(&self, value: &Expr, line: usize) -> Expr {
        Expr::Binary {
            op: BinOp::Eq,
            left: Box::new(Expr::Call {
                name: "type".into(),
                args: vec![value.clone()],
                line,
            }),
            right: Box::new(Expr::StrLit("List".into(), line)),
            line,
        }
    }

    fn case_length(&self, value: &Expr, op: BinOp, n: i64, line: usize) -> Expr {
        Expr::Binary {
            op,
            left: Box::new(Expr::Call {
                name: "len".into(),
                args: vec![value.clone()],
                line,
            }),
            right: Box::new(Expr::IntLit(n, line)),
            line,
        }
    }

    #[allow(clippy::type_complexity)]
    fn parse_case_or(
        &mut self,
        value: Expr,
        line: usize,
    ) -> Result<(Vec<Expr>, Vec<(String, Expr)>), LangError> {
        let base_depth = self.depth;
        self.bump_depth()?;
        let mut found = self.parse_case_one(value.clone(), line)?;
        while matches!(self.peek_kind(), TokenKind::Ident(w) if w == crate::habits::CASE_OR) {
            self.advance();
            let next = self.parse_case_one(value.clone(), line)?;
            let all = |tests: Vec<Expr>| {
                tests
                    .into_iter()
                    .reduce(|a, b| Expr::Binary {
                        op: BinOp::And,
                        left: Box::new(a),
                        right: Box::new(b),
                        line,
                    })
                    .unwrap_or(Expr::BoolLit(true, line))
            };
            if !next.1.is_empty() || !found.1.is_empty() {
                return Err(LangError::ParseError {
                    line,
                    msg: "The patterns on the two sides of `|` give no names here: write two `case` blocks".into(),
                });
            }
            found = (
                vec![Expr::Binary {
                    op: BinOp::Or,
                    left: Box::new(all(found.0)),
                    right: Box::new(all(next.0)),
                    line,
                }],
                Vec::new(),
            );
        }
        // `case [x, y] as point`.
        if matches!(self.peek_kind(), TokenKind::Ident(s) if s == "as") {
            self.advance();
            let name = self.expect_ident("the name after `as`")?;
            found.1.push((name, value));
        }
        self.depth = base_depth;
        Ok(found)
    }

    #[allow(clippy::type_complexity)]
    fn parse_case_one(
        &mut self,
        value: Expr,
        line: usize,
    ) -> Result<(Vec<Expr>, Vec<(String, Expr)>), LangError> {
        let mut tests = Vec::new();
        let mut names = Vec::new();
        match self.peek_kind().clone() {
            TokenKind::Ident(name)
                if !matches!(self.peek_n(1), TokenKind::LParen | TokenKind::Dot)
                    && name != crate::habits::EMPTY_TUPLE =>
            {
                self.advance();
                if name != "_" {
                    names.push((name, value));
                }
            }
            TokenKind::LBracket | TokenKind::LParen
                if !matches!(self.peek_n(1), TokenKind::RParen) =>
            {
                let round = matches!(self.peek_kind(), TokenKind::LParen);
                self.advance();
                let shut = |k: &TokenKind| matches!(k, TokenKind::RBracket | TokenKind::RParen);
                // Each part, and whether it is a `*rest`; the places are known at the end.
                let mut parts: Vec<(bool, usize)> = Vec::new();
                let start = self.pos;
                let mut comma = false;
                while !shut(self.peek_kind()) {
                    let star = matches!(self.peek_kind(), TokenKind::Star);
                    parts.push((star, self.pos));
                    let mut depth = 0usize;
                    loop {
                        match self.peek_kind() {
                            TokenKind::LBracket | TokenKind::LParen | TokenKind::LBrace => {
                                depth += 1
                            }
                            k if shut(k) && depth == 0 => break,
                            TokenKind::RBracket | TokenKind::RParen | TokenKind::RBrace => {
                                depth -= 1
                            }
                            TokenKind::Comma if depth == 0 => break,
                            TokenKind::Eof => break,
                            _ => {}
                        }
                        self.advance();
                    }
                    if !matches!(self.peek_kind(), TokenKind::Comma) {
                        break;
                    }
                    comma = true;
                    self.advance();
                }
                let end = self.pos;
                self.pos = start;
                if round && parts.len() == 1 && !comma && !parts[0].0 {
                    // `(pattern)`.
                    let inner = self.parse_case_or(value, line)?;
                    self.expect_kind(&TokenKind::RParen, ")")?;
                    return Ok(inner);
                }
                let n = parts.len() as i64;
                let rest = parts.iter().position(|(star, _)| *star).map(|r| r as i64);
                tests.push(self.case_row(&value, line));
                tests.push(match rest {
                    Some(_) => self.case_length(&value, BinOp::Ge, n - 1, line),
                    None => self.case_length(&value, BinOp::Eq, n, line),
                });
                for (k, (star, pos)) in parts.into_iter().enumerate() {
                    self.pos = pos;
                    let k = k as i64;
                    if star {
                        self.advance();
                        let name = self.expect_ident("the name after `*`")?;
                        if name != "_" {
                            let to = match n - 1 - k {
                                0 => Expr::UnitLit(line),
                                after => Expr::IntLit(-after, line),
                            };
                            names.push((
                                name,
                                Expr::MethodCall {
                                    target: Box::new(value.clone()),
                                    method: "slice".into(),
                                    args: vec![Expr::IntLit(k, line), to],
                                    line,
                                },
                            ));
                        }
                        continue;
                    }
                    let at = if rest.is_some_and(|r| k > r) {
                        k - n
                    } else {
                        k
                    };
                    let part = Expr::Index {
                        target: Box::new(value.clone()),
                        index: Box::new(Expr::IntLit(at, line)),
                        line,
                    };
                    let (t, b) = self.parse_case_or(part, line)?;
                    tests.extend(t);
                    names.extend(b);
                }
                self.pos = end;
                self.advance();
            }
            TokenKind::LBrace => {
                self.advance();
                tests.push(Expr::Binary {
                    op: BinOp::Eq,
                    left: Box::new(Expr::Call {
                        name: "type".into(),
                        args: vec![value.clone()],
                        line,
                    }),
                    right: Box::new(Expr::StrLit("Map".into(), line)),
                    line,
                });
                while !matches!(self.peek_kind(), TokenKind::RBrace | TokenKind::Eof) {
                    let key = self.parse_unary()?;
                    self.expect_kind(&TokenKind::Colon, ":")?;
                    tests.push(Expr::MethodCall {
                        target: Box::new(value.clone()),
                        method: "contains".into(),
                        args: vec![key.clone()],
                        line,
                    });
                    let part = Expr::Index {
                        target: Box::new(value.clone()),
                        index: Box::new(key),
                        line,
                    };
                    let (t, b) = self.parse_case_or(part, line)?;
                    tests.extend(t);
                    names.extend(b);
                    if !matches!(self.peek_kind(), TokenKind::Comma) {
                        break;
                    }
                    self.advance();
                }
                self.expect_kind(&TokenKind::RBrace, "}")?;
            }
            // `int(n)`, `Point(x=0, y=y)`, `Point(0, y)`.
            TokenKind::Ident(name) if matches!(self.peek_n(1), TokenKind::LParen) => {
                self.advance();
                self.advance();
                tests.push(Expr::Call {
                    name: "isinstance".into(),
                    args: vec![value.clone(), Expr::Var(name.clone(), line)],
                    line,
                });
                let fields: Vec<String> = self
                    .classes
                    .iter()
                    .find(|c| c.name == name)
                    .map(|c| c.fields.iter().map(|(f, _, _)| f.clone()).collect())
                    .unwrap_or_default();
                let mut k = 0;
                while !matches!(self.peek_kind(), TokenKind::RParen | TokenKind::Eof) {
                    let field = if matches!(self.peek_kind(), TokenKind::Ident(_))
                        && matches!(self.peek_n(1), TokenKind::Eq)
                    {
                        let f = self.expect_ident("the field")?;
                        self.advance();
                        Some(f)
                    } else {
                        k += 1;
                        fields.get(k - 1).cloned()
                    };
                    let part = match field {
                        Some(field) => Expr::FieldAccess {
                            target: Box::new(value.clone()),
                            field,
                            line,
                        },
                        // `str(name)`: the value itself.
                        None => value.clone(),
                    };
                    let (t, b) = self.parse_case_or(part, line)?;
                    tests.extend(t);
                    names.extend(b);
                    if !matches!(self.peek_kind(), TokenKind::Comma) {
                        break;
                    }
                    self.advance();
                }
                self.expect_kind(&TokenKind::RParen, ")")?;
            }
            _ => {
                let same = self.parse_unary()?;
                tests.push(Expr::Binary {
                    op: BinOp::Eq,
                    left: Box::new(value),
                    right: Box::new(same),
                    line,
                });
            }
        }
        Ok((tests, names))
    }

    /// Whether a loop's names have brackets or a `*` among them.
    fn at_loop_pattern(&self) -> bool {
        let mut nested = false;
        for i in 0..64 {
            // `for (xs where it in ys):` starts with a value.
            if !self.python
                && matches!(self.peek_n(i), TokenKind::Ident(s) if s != "in")
                && matches!(self.peek_n(i + 1), TokenKind::Ident(s) if s != "in")
            {
                return false;
            }
            match self.peek_n(i) {
                TokenKind::Star if !self.python => return false,
                TokenKind::LParen | TokenKind::LBracket | TokenKind::Star => nested = true,
                TokenKind::Ident(s) if s == "in" => return nested,
                TokenKind::Ident(_)
                | TokenKind::Comma
                | TokenKind::RParen
                | TokenKind::RBracket => {}
                _ => return false,
            }
        }
        false
    }

    /// Whether the line gives several names at once with brackets or a `*` among them:
    /// `a, *b = xs`, `(a, b), c = pair`.
    fn at_pattern_assign(&self) -> bool {
        let (mut nested, mut comma, mut depth) = (false, false, 0usize);
        for i in 0..200 {
            match self.peek_n(i) {
                TokenKind::LParen if i == 0 || matches!(self.peek_n(i - 1), TokenKind::Comma) => {
                    nested = true;
                    depth += 1;
                }
                TokenKind::LParen | TokenKind::LBracket => depth += 1,
                TokenKind::RParen | TokenKind::RBracket => depth = depth.saturating_sub(1),
                TokenKind::Star if i == 0 || matches!(self.peek_n(i - 1), TokenKind::Comma) => {
                    nested = true
                }
                TokenKind::Comma => comma = true,
                TokenKind::Eq if depth == 0 => return nested && comma,
                TokenKind::Ident(_) | TokenKind::Dot | TokenKind::Int(_) | TokenKind::Str(_) => {}
                _ => return false,
            }
        }
        false
    }

    /// The names of a pattern: a place, `*place`, or several of them.
    fn parse_pattern(&mut self) -> Result<Pattern, LangError> {
        let mut all = Vec::new();
        let mut several = false;
        loop {
            match self.peek_kind() {
                TokenKind::Star => {
                    self.advance();
                    all.push(Pattern::Rest(self.parse_postfix()?));
                }
                open @ (TokenKind::LParen | TokenKind::LBracket) => {
                    let close = if matches!(open, TokenKind::LParen) {
                        TokenKind::RParen
                    } else {
                        TokenKind::RBracket
                    };
                    self.advance();
                    let inner = self.parse_pattern()?;
                    self.expect_kind(&close, "the closing bracket")?;
                    all.push(match inner {
                        Pattern::Place(p) => Pattern::Place(p),
                        other => other,
                    });
                }
                _ => all.push(Pattern::Place(self.parse_postfix()?)),
            }
            if !matches!(self.peek_kind(), TokenKind::Comma) {
                break;
            }
            several = true;
            self.advance();
            if matches!(
                self.peek_kind(),
                TokenKind::RParen | TokenKind::RBracket | TokenKind::Eq
            ) {
                break;
            }
        }
        if !several && !matches!(all.first(), Some(Pattern::Rest(_))) {
            return Ok(all.remove(0));
        }
        Ok(Pattern::Many(all))
    }

    /// The lines that give the names of `target` the parts of `value`.
    fn bind_pattern(
        &mut self,
        target: Pattern,
        value: Expr,
        line: usize,
        out: &mut Vec<Stmt>,
    ) -> Result<(), LangError> {
        let all = match target {
            Pattern::Place(place) => {
                out.push(Self::make_assign(place, None, value, line)?);
                return Ok(());
            }
            Pattern::Rest(place) => vec![Pattern::Rest(place)],
            Pattern::Many(all) => all,
        };
        let held = self.fresh_hidden("parts");
        let rest = all.iter().position(|p| matches!(p, Pattern::Rest(_)));
        let n = all.len() as i64;
        out.push(Stmt::Let {
            name: held.clone(),
            ty: None,
            value: if self.python {
                Expr::Call {
                    name: "__py_parts".into(),
                    args: vec![
                        value,
                        Expr::IntLit(n - i64::from(rest.is_some()), line),
                        Expr::BoolLit(rest.is_some(), line),
                    ],
                    line,
                }
            } else {
                Expr::Call {
                    name: stdlib::UNPACK_FN.into(),
                    args: vec![value, Expr::IntLit(n, line)],
                    line,
                }
            },
            line,
        });
        for (at, p) in all.into_iter().enumerate() {
            let at = at as i64;
            let held = Expr::Var(held.clone(), line);
            let part = match (&p, rest) {
                (Pattern::Rest(_), _) => Expr::MethodCall {
                    target: Box::new(held),
                    method: "slice".into(),
                    args: vec![
                        Expr::IntLit(at, line),
                        match n - 1 - at {
                            0 => Expr::UnitLit(line),
                            after => Expr::IntLit(-after, line),
                        },
                    ],
                    line,
                },
                (_, rest) => Expr::Index {
                    target: Box::new(held),
                    index: Box::new(Expr::IntLit(
                        if rest.is_some_and(|r| at > r as i64) {
                            at - n
                        } else {
                            at
                        },
                        line,
                    )),
                    line,
                },
            };
            let p = match p {
                Pattern::Rest(place) => Pattern::Place(place),
                other => other,
            };
            self.bind_pattern(p, part, line, out)?;
        }
        Ok(())
    }

    fn at_loop_names(&self) -> bool {
        let mut i = 0;
        loop {
            if !matches!(self.peek_n(i), TokenKind::Ident(_)) {
                return false;
            }
            match self.peek_n(i + 1) {
                TokenKind::Comma => i += 2,
                TokenKind::Ident(s) => return s == "in" || s == "içinde",
                _ => return false,
            }
        }
    }

    /// `true` at `repeat n:` / `tekrarla n:` (the word stays usable as a name otherwise).
    fn at_repeat(&self) -> bool {
        matches!(self.peek_kind(), TokenKind::Ident(s) if s == "repeat" || s == "tekrarla")
            && !matches!(
                self.peek_n(1),
                TokenKind::Eq
                    | TokenKind::PlusEq
                    | TokenKind::MinusEq
                    | TokenKind::StarEq
                    | TokenKind::SlashEq
                    | TokenKind::PercentEq
                    | TokenKind::Dot
                    | TokenKind::LBracket
                    | TokenKind::LParen
                    | TokenKind::Comma
                    | TokenKind::Colon
                    | TokenKind::Newline
                    | TokenKind::Eof
                    | TokenKind::Kw(_)
            )
    }

    /// `repeat n:` runs its body `n` times.
    fn parse_repeat(&mut self) -> Result<Stmt, LangError> {
        let line = self.line();
        self.advance();
        let count = self.parse_expr()?;
        self.expect_kind(&TokenKind::Colon, ":")?;
        let body = self.parse_loop_body()?;
        Ok(Stmt::For {
            var: self.fresh_hidden("repeat"),
            iter: Expr::Range {
                start: Box::new(Expr::IntLit(0, line)),
                end: Box::new(count),
                line,
            },
            body,
            line,
        })
    }

    fn parse_single_stmt(&mut self) -> Result<Vec<Stmt>, LangError> {
        let line = self.line();
        if let Some(jump) = self.parse_loop_jump(line)? {
            return Ok(vec![jump]);
        }
        // `nonlocal count`: an inner function cannot set a name of the outer one.
        if self.fn_name.is_some()
            && matches!(self.peek_kind(), TokenKind::Ident(s) if s == "nonlocal")
            && matches!(self.peek_n(1), TokenKind::Ident(_))
            && matches!(
                self.peek_n(2),
                TokenKind::Newline
                    | TokenKind::Comma
                    | TokenKind::Semicolon
                    | TokenKind::Dedent
                    | TokenKind::Eof
            )
        {
            // A mark the lifting of inner functions reads (docs/DESIGN_V33.md): the outer
            // function keeps the name in a box both functions share.
            self.advance();
            let mut names = Vec::new();
            loop {
                names.push(Expr::StrLit(self.expect_ident("name")?, line));
                if matches!(self.peek_kind(), TokenKind::Comma) {
                    self.advance();
                } else {
                    break;
                }
            }
            return Ok(vec![Stmt::Expr {
                expr: Expr::Call {
                    name: crate::habit_lift::NONLOCAL.to_string(),
                    args: names,
                    line,
                },
                line,
            }]);
        }
        // `@functools.wraps(func)` above an inner `def`: it copies the name and the
        // description of `func`, which nothing here reads (docs/DESIGN_V34.md).
        if matches!(self.peek_kind(), TokenKind::At) {
            let wraps = match (self.peek_n(1), self.peek_n(2), self.peek_n(3)) {
                (TokenKind::Ident(w), TokenKind::LParen, _) if w == "wraps" => true,
                (TokenKind::Ident(m), TokenKind::Dot, TokenKind::Ident(w))
                    if m == "functools" && w == "wraps" =>
                {
                    true
                }
                _ => false,
            };
            if wraps {
                while !matches!(
                    self.peek_kind(),
                    TokenKind::Newline | TokenKind::Eof | TokenKind::Dedent
                ) {
                    self.advance();
                }
                return Ok(Vec::new());
            }
        }
        // `pass` / `geç` alone on a line does nothing: the body of a block left empty on
        // purpose. Anywhere else the words are ordinary names.
        if matches!(self.peek_kind(), TokenKind::Ident(s) if s == "pass" || s == "geç")
            && matches!(
                self.peek_n(1),
                TokenKind::Newline | TokenKind::Dedent | TokenKind::Eof | TokenKind::Semicolon
            )
        {
            self.advance();
            // An `if` that is never taken: a statement with no value in every engine.
            return Ok(vec![Stmt::If {
                cond: Expr::BoolLit(false, line),
                then_body: Vec::new(),
                else_body: Vec::new(),
                line,
            }]);
        }
        if let Some(stmts) = self.parse_habit_stmt(line)? {
            return Ok(stmts);
        }
        // A bare `raise` in a handler that names kinds raises what it took again.
        if let Some((_, held)) = self.handlers.last() {
            if matches!(self.peek_kind(), TokenKind::Ident(s) if s == "raise" || s == "fırlat")
                && matches!(self.peek_n(1), TokenKind::Newline | TokenKind::Eof)
            {
                let value = Expr::Var(held.clone(), line);
                self.advance();
                return Ok(vec![Stmt::Raise { value, line }]);
            }
        }
        // `raise expr` / `fırlat expr`; the word stays usable as a variable (`raise = 1`).
        if matches!(self.peek_kind(), TokenKind::Ident(s) if s == "raise" || s == "fırlat")
            && !matches!(
                self.peek_n(1),
                TokenKind::Eq
                    | TokenKind::PlusEq
                    | TokenKind::MinusEq
                    | TokenKind::StarEq
                    | TokenKind::SlashEq
                    | TokenKind::PercentEq
                    | TokenKind::Dot
                    | TokenKind::LBracket
                    | TokenKind::Comma
                    | TokenKind::Colon
                    | TokenKind::Newline
                    | TokenKind::Eof
            )
        {
            self.advance();
            let mut value = self.parse_expr()?;
            // `raise Refused(..) from e`: where it came from is not kept.
            if self.python && matches!(self.peek_kind(), TokenKind::Ident(s) if s == "from") {
                self.skip_cause()?;
            }
            // `raise e` in `except ValueError as e:` raises the error with its kind.
            if let Expr::Var(name, _) = &value {
                let held = self
                    .handlers
                    .iter()
                    .rev()
                    .find(|(bound, _)| bound.as_deref() == Some(name.as_str()));
                if let Some((_, held)) = held {
                    value = Expr::Var(held.clone(), line);
                }
            }
            return Ok(vec![Stmt::Raise { value, line }]);
        }
        match self.peek_kind() {
            TokenKind::Kw(Keyword::Let) | TokenKind::Kw(Keyword::Var) => {
                self.advance();
                if matches!(self.peek_kind(), TokenKind::Ident(s) if s == "mut") {
                    self.advance();
                }
                let name = self.expect_ident("variable")?;
                if matches!(self.peek_kind(), TokenKind::Comma) {
                    let names = self.parse_more_names(name)?;
                    self.expect_kind(&TokenKind::Eq, "=")?;
                    let rhs = self.parse_multi_rhs(names.len(), line)?;
                    return Ok(self
                        .desugar_multi(names, rhs, line)
                        .into_iter()
                        .map(|(name, value)| Stmt::Let {
                            name,
                            ty: None,
                            value,
                            line,
                        })
                        .collect());
                }
                let ty = if matches!(self.peek_kind(), TokenKind::Colon) {
                    self.advance();
                    Some(self.parse_type_ann()?)
                } else {
                    None
                };
                self.expect_kind(&TokenKind::Eq, "=")?;
                let value = self.parse_expr()?;
                Ok(vec![Stmt::Let {
                    name,
                    ty,
                    value,
                    line,
                }])
            }
            TokenKind::Ident(s)
                if s == "mut"
                    && matches!(self.peek_n(1), TokenKind::Ident(_))
                    && matches!(self.peek_n(2), TokenKind::Eq | TokenKind::Colon) =>
            {
                self.advance();
                let name = self.expect_ident("variable")?;
                let ty = if matches!(self.peek_kind(), TokenKind::Colon) {
                    self.advance();
                    Some(self.parse_type_ann()?)
                } else {
                    None
                };
                self.expect_kind(&TokenKind::Eq, "=")?;
                let value = self.parse_expr()?;
                Ok(vec![Stmt::Let {
                    name,
                    ty,
                    value,
                    line,
                }])
            }
            TokenKind::Kw(Keyword::Return) => {
                self.advance();
                let value = if matches!(
                    self.peek_kind(),
                    TokenKind::Newline
                        | TokenKind::Dedent
                        | TokenKind::Eof
                        | TokenKind::Semicolon
                        | TokenKind::RParen
                ) {
                    None
                } else {
                    let first = self.parse_expr()?;
                    // `return a, b`: the values as one list.
                    if matches!(self.peek_kind(), TokenKind::Comma) {
                        Some(self.parse_return_list(first, line)?)
                    } else {
                        Some(first)
                    }
                };
                Ok(vec![Stmt::Return { value, line }])
            }
            _ => self.parse_assign_or_expr_stmt(line),
        }
    }

    fn parse_assign_or_expr_stmt(&mut self, line: usize) -> Result<Vec<Stmt>, LangError> {
        if self.python && self.at_pattern_assign() {
            return self.parse_pattern_assign(line);
        }
        let lhs = self.parse_expr()?;
        if matches!(self.peek_kind(), TokenKind::Comma) {
            // `a, b = b, a + b` / `xs[0], xs[1] = xs[1], xs[0]`
            let mut targets = vec![lhs];
            while matches!(self.peek_kind(), TokenKind::Comma) {
                self.advance();
                targets.push(self.parse_expr()?);
            }
            self.expect_kind(&TokenKind::Eq, "=")?;
            let rhs = self.parse_multi_rhs(targets.len(), line)?;
            let placeholders: Vec<String> = (0..targets.len()).map(|i| i.to_string()).collect();
            let bindings = self.desugar_multi(placeholders, rhs, line);
            let (temps, reads) = bindings.split_at(bindings.len() - targets.len());
            let mut out: Vec<Stmt> = temps
                .iter()
                .map(|(name, value)| Stmt::Let {
                    name: name.clone(),
                    ty: None,
                    value: value.clone(),
                    line,
                })
                .collect();
            for (target, (_, read)) in targets.into_iter().zip(reads.iter()) {
                out.push(Self::make_assign(target, None, read.clone(), line)?);
            }
            return Ok(out);
        }
        let op = match self.peek_kind() {
            TokenKind::Eq => {
                self.advance();
                None
            }
            TokenKind::PlusEq => {
                self.advance();
                Some(CompoundOp::AddAssign)
            }
            TokenKind::MinusEq => {
                self.advance();
                Some(CompoundOp::SubAssign)
            }
            TokenKind::StarEq => {
                self.advance();
                Some(CompoundOp::MulAssign)
            }
            TokenKind::SlashEq => {
                self.advance();
                Some(CompoundOp::DivAssign)
            }
            TokenKind::PercentEq => {
                self.advance();
                Some(CompoundOp::RemAssign)
            }
            // `xs.sort(key=.., reverse=..)` and `xs.extend(ys)` change `xs`: they are the
            // assignments `xs = sorted(xs, ..)` and `xs = xs + ys`.
            _ if self.is_habit_assignment(&lhs) => {
                return self.habit_assignment(&lhs, line);
            }
            _ => {
                // A line that is a value shows it; a call runs for its effect. By Python's
                // rules a line that is only a value shows nothing.
                // Whether a call line is shown is decided once the whole program is known
                // (`resolve_shows`): the marker records that this line may show its value.
                let expr = if self.no_show > 0 || self.python || matches!(lhs, Expr::Print { .. }) {
                    lhs
                } else {
                    Expr::Call {
                        name: SHOW_MARK.to_string(),
                        args: vec![lhs],
                        line,
                    }
                };
                return Ok(vec![Stmt::Expr { expr, line }]);
            }
        };
        let mut value = self.parse_expr()?;
        // Python's `t = a, b` and `t = a,`: the values as one tuple.
        if self.python && op.is_none() && matches!(self.peek_kind(), TokenKind::Comma) {
            let mut items = vec![value];
            while matches!(self.peek_kind(), TokenKind::Comma) {
                self.advance();
                if matches!(
                    self.peek_kind(),
                    TokenKind::Newline | TokenKind::Dedent | TokenKind::Eof | TokenKind::Semicolon
                ) {
                    break;
                }
                items.push(self.parse_expr()?);
            }
            value = Expr::ListLit(items, self.tuple_at(line));
        }
        // `a = b = 0`: every name gets the value, which is worked out once.
        if op.is_none() && matches!(self.peek_kind(), TokenKind::Eq) {
            return self.parse_chained_assign(lhs, value, line);
        }
        Ok(vec![Self::make_assign(lhs, op, value, line)?])
    }

    fn make_assign(
        lhs: Expr,
        op: Option<CompoundOp>,
        value: Expr,
        line: usize,
    ) -> Result<Stmt, LangError> {
        match (lhs, op) {
            (Expr::Var(name, _), None) => Ok(Stmt::Assign { name, value, line }),
            (Expr::Var(name, _), Some(op)) => Ok(Stmt::CompoundAssign {
                name,
                op,
                value,
                line,
            }),
            (Expr::Index { target, index, .. }, op) => Ok(Stmt::IndexAssign {
                target: *target,
                index: *index,
                op,
                value,
                line,
            }),
            // `xs[a:b] = ys` (docs/DESIGN_V33.md): `xs` gets the list with that part replaced.
            (
                Expr::MethodCall {
                    target,
                    method,
                    args,
                    ..
                },
                None,
            ) if method == "slice" && args.len() == 2 => {
                let mut args = args.into_iter();
                let (a, b) = (
                    args.next().unwrap_or(Expr::UnitLit(line)),
                    args.next().unwrap_or(Expr::UnitLit(line)),
                );
                let changed = Expr::Call {
                    name: crate::pyrt::SETSLICE_FN.to_string(),
                    args: vec![(*target).clone(), a, b, value],
                    line,
                };
                Self::make_assign(*target, None, changed, line)
            }
            // `xs[a:b:step] = ys`.
            (Expr::Call { name, args, .. }, None)
                if name == crate::habit_calls::STEP_FN && args.len() == 4 =>
            {
                let mut args = args.into_iter();
                let target = args.next().unwrap_or(Expr::UnitLit(line));
                let mut all = vec![target.clone()];
                all.extend(args);
                all.push(value);
                let changed = Expr::Call {
                    name: crate::pyrt::SETSTEP_FN.to_string(),
                    args: all,
                    line,
                };
                Self::make_assign(target, None, changed, line)
            }
            (Expr::FieldAccess { target, field, .. }, op) => Ok(Stmt::FieldAssign {
                target: *target,
                field,
                op,
                value,
                line,
            }),
            _ => Err(LangError::ParseError {
                line,
                msg: "Invalid assignment target".into(),
            }),
        }
    }

    /// `try:` body, then `except [name]:` handler (`dene:` / `yakala [ad]:`).
    fn parse_try_stmt(&mut self) -> Result<Vec<Stmt>, LangError> {
        let line = self.line();
        self.advance(); // try / dene
        self.expect_kind(&TokenKind::Colon, ":")?;
        let body = self.parse_stmt_block()?;
        self.skip_newlines();
        // `try:` .. `finally:` without a handler (docs/DESIGN_V22.md).
        if self.at_finally() {
            let last = self.parse_finally()?;
            return Ok(self.with_finally(body, last, line));
        }
        if !matches!(self.peek_kind(), TokenKind::Ident(s) if s == "except" || s == "yakala") {
            return Err(LangError::ParseError {
                line: self.line(),
                msg: "`try` / `dene` block needs an `except` / `yakala` handler".into(),
            });
        }
        let mut clauses: Vec<Clause> = Vec::new();
        loop {
            let at_line = self.line();
            self.advance();
            let err_name = match self.peek_kind().clone() {
                TokenKind::Ident(name) => {
                    self.advance();
                    Some(name)
                }
                _ => None,
            };
            let kinds = match self.peek_kind().clone() {
                TokenKind::Str(parts) if matches!(self.peek_n(1), TokenKind::Colon) => {
                    self.advance();
                    Some(
                        parts
                            .iter()
                            .map(|p| match p {
                                StrPart::Lit(s) => s.clone(),
                                _ => String::new(),
                            })
                            .collect::<String>(),
                    )
                }
                _ => None,
            };
            self.expect_kind(&TokenKind::Colon, ":")?;
            let hidden = kinds.as_ref().map(|_| format!("__py_err{line}"));
            if let Some(h) = &hidden {
                self.kinds = true;
                self.handlers.push((err_name.clone(), h.clone()));
            }
            let block = self.parse_stmt_block();
            if hidden.is_some() {
                self.handlers.pop();
            }
            clauses.push(Clause {
                err_name,
                kinds,
                body: block?,
                line: at_line,
            });
            let at = self.pos;
            self.skip_newlines();
            if matches!(self.peek_kind(), TokenKind::Ident(s) if s == "except" || s == "yakala") {
                continue;
            }
            self.pos = at;
            break;
        }
        let tried = if clauses.len() == 1 && clauses[0].kinds.is_none() {
            let c = clauses.pop().unwrap_or_else(|| unreachable!());
            Stmt::Try {
                body,
                err_name: c.err_name,
                handler: c.body,
                recover_only: false,
                line,
            }
        } else {
            kinds_handler(body, clauses, line)
        };
        let mut tried = vec![tried];
        // `try: .. except: .. else: ..`: the last part runs when nothing was raised.
        let at = self.pos;
        self.skip_newlines();
        if matches!(self.peek_kind(), TokenKind::Kw(Keyword::Else))
            && matches!(self.peek_n(1), TokenKind::Colon)
        {
            self.advance();
            self.advance();
            let rest = self.parse_stmt_block()?;
            let ok = format!("__py_ok{line}");
            let set = |v: bool| Stmt::Assign {
                name: ok.clone(),
                value: Expr::BoolLit(v, line),
                line,
            };
            if let Some(Stmt::Try { body, .. }) = tried.first_mut() {
                body.push(set(true));
            }
            tried.insert(0, set(false));
            tried.push(Stmt::If {
                cond: Expr::Var(ok.clone(), line),
                then_body: rest,
                else_body: Vec::new(),
                line,
            });
        } else {
            self.pos = at;
        }
        let at = self.pos;
        self.skip_newlines();
        if self.at_finally() {
            let last = self.parse_finally()?;
            return Ok(self.with_finally(tried, last, line));
        }
        self.pos = at;
        Ok(tried)
    }

    fn at_finally(&self) -> bool {
        matches!(self.peek_kind(), TokenKind::Ident(s) if s == "finally")
            && matches!(self.peek_n(1), TokenKind::Colon)
    }

    fn parse_finally(&mut self) -> Result<Vec<Stmt>, LangError> {
        self.advance();
        self.expect_kind(&TokenKind::Colon, ":")?;
        self.parse_stmt_block()
    }

    /// `body`, then `last` whatever way `body` is left: at its end, by an error (which goes
    /// on after `last` has run), by `return`, and by a `break` or `continue` of a loop the
    /// `try` stands in.
    #[inline(never)]
    fn with_finally(&mut self, body: Vec<Stmt>, last: Vec<Stmt>, line: usize) -> Vec<Stmt> {
        fn leave(stmts: Vec<Stmt>, last: &[Stmt], kept: &str, in_loop: bool) -> Vec<Stmt> {
            let mut out = Vec::with_capacity(stmts.len());
            for s in stmts {
                match s {
                    Stmt::Return { value, line } => {
                        let value = value.map(|value| {
                            out.push(Stmt::Assign {
                                name: kept.to_string(),
                                value,
                                line,
                            });
                            Expr::Var(kept.to_string(), line)
                        });
                        out.extend(last.iter().cloned());
                        out.push(Stmt::Return { value, line });
                    }
                    Stmt::Break { .. } | Stmt::Continue { .. } if !in_loop => {
                        out.extend(last.iter().cloned());
                        out.push(s);
                    }
                    Stmt::If {
                        cond,
                        then_body,
                        else_body,
                        line,
                    } => out.push(Stmt::If {
                        cond,
                        then_body: leave(then_body, last, kept, in_loop),
                        else_body: leave(else_body, last, kept, in_loop),
                        line,
                    }),
                    Stmt::While { cond, body, line } => out.push(Stmt::While {
                        cond,
                        body: leave(body, last, kept, true),
                        line,
                    }),
                    Stmt::For {
                        var,
                        iter,
                        body,
                        line,
                    } => out.push(Stmt::For {
                        var,
                        iter,
                        body: leave(body, last, kept, true),
                        line,
                    }),
                    Stmt::Try {
                        body,
                        err_name,
                        handler,
                        recover_only,
                        line,
                    } => out.push(Stmt::Try {
                        body: leave(body, last, kept, in_loop),
                        err_name,
                        handler: leave(handler, last, kept, in_loop),
                        recover_only,
                        line,
                    }),
                    other => out.push(other),
                }
            }
            out
        }
        let kept = self.fresh_hidden("finally_value");
        let error = self.fresh_hidden("finally_error");
        let mut handler = last.clone();
        handler.push(Stmt::Raise {
            value: Expr::Var(error.clone(), line),
            line,
        });
        let mut out = vec![Stmt::Try {
            body: leave(body, &last, &kept, false),
            err_name: Some(error),
            handler,
            recover_only: false,
            line,
        }];
        out.extend(last);
        out
    }

    fn parse_if_stmt(&mut self) -> Result<Stmt, LangError> {
        let line = self.line();
        self.advance(); // if / eğer / elif
        let cond = self.parse_condition()?;
        let given = self.walrus_stmts(line);
        self.expect_kind(&TokenKind::Colon, ":")?;
        let then_body = self.parse_stmt_block()?;
        self.skip_newlines();

        let else_body = if self.match_kw(Keyword::Else) {
            if matches!(self.peek_kind(), TokenKind::Kw(Keyword::If)) {
                vec![self.parse_if_stmt()?]
            } else {
                self.expect_kind(&TokenKind::Colon, ":")?;
                self.parse_stmt_block()?
            }
        } else if matches!(self.peek_kind(), TokenKind::Ident(s) if s == "elif") {
            vec![self.parse_if_stmt()?]
        } else {
            Vec::new()
        };

        let asked = Stmt::If {
            cond,
            then_body,
            else_body,
            line,
        };
        if given.is_empty() {
            return Ok(asked);
        }
        Ok(Self::given_first(given, asked, line))
    }

    // Python's forms, each in a function of its own: they stand in functions that call
    // themselves for every level of nesting, whose frames must stay small.

    /// `"a" "b"`: one text.
    #[inline(never)]
    fn join_texts(&mut self, parts: &mut Vec<StrPart>) {
        while let TokenKind::Str(more) = self.peek_kind() {
            let more = more.clone();
            self.advance();
            for part in more {
                match (parts.last_mut(), part) {
                    (Some(StrPart::Lit(a)), StrPart::Lit(b)) => a.push_str(&b),
                    (_, part) => parts.push(part),
                }
            }
        }
    }

    /// After `(`: `n := len(xs))` or `*xs, 1)`.
    #[inline(never)]
    fn parse_python_brackets(&mut self, line: usize) -> Result<Expr, LangError> {
        if self.at_walrus() {
            let name = self.parse_walrus()?;
            self.expect_kind(&TokenKind::RParen, ")")?;
            return Ok(name);
        }
        let mut items = Vec::new();
        while !matches!(self.peek_kind(), TokenKind::RParen | TokenKind::Eof) {
            let star = matches!(self.peek_kind(), TokenKind::Star);
            if star {
                self.advance();
            }
            let one = self.parse_expr()?;
            items.push(if star {
                crate::habit_calls::spread(one, false, line)
            } else {
                one
            });
            if !matches!(self.peek_kind(), TokenKind::Comma) {
                break;
            }
            self.advance();
        }
        self.expect_kind(&TokenKind::RParen, ")")?;
        Ok(Expr::Call {
            name: crate::pyrt::TUPLE_FN.to_string(),
            args: vec![crate::habit_calls::gather(items, line).0],
            line,
        })
    }

    /// `+x`: a number as it is. Python refuses it on a text, and so does `0 + x`.
    #[inline(never)]
    fn parse_plus(&mut self, line: usize) -> Result<Expr, LangError> {
        self.advance();
        let base_depth = self.depth;
        self.bump_depth()?;
        let expr = self.parse_unary()?;
        self.depth = base_depth;
        if matches!(expr, Expr::IntLit(..) | Expr::FloatLit(..)) {
            return Ok(expr);
        }
        Ok(Expr::Binary {
            op: BinOp::Add,
            left: Box::new(Expr::IntLit(0, line)),
            right: Box::new(expr),
            line,
        })
    }

    #[inline(never)]
    fn parse_tilde(&mut self, line: usize) -> Result<Expr, LangError> {
        self.advance();
        let base_depth = self.depth;
        self.bump_depth()?;
        let expr = self.parse_unary()?;
        self.depth = base_depth;
        Ok(Expr::Binary {
            op: BinOp::Sub,
            left: Box::new(Expr::Unary {
                op: UnaryOp::Neg,
                expr: Box::new(expr),
                line,
            }),
            right: Box::new(Expr::IntLit(1, line)),
            line,
        })
    }

    /// `i, (a, b) in` of a comprehension: the hidden name that holds the element.
    #[inline(never)]
    fn comp_pattern(&mut self, out: &mut Option<(Pattern, String)>) -> Result<String, LangError> {
        let p = self.parse_pattern()?;
        self.advance(); // in
        let held = self.fresh_hidden("comp_item");
        *out = Some((p, held.clone()));
        Ok(held)
    }

    /// Reads the names of a comprehension's pattern, and those given by `:=` in it, as what
    /// they stand for.
    #[inline(never)]
    fn comp_parts(
        &mut self,
        pattern: Option<(Pattern, String)>,
        parts: &mut Vec<(String, Expr)>,
        cond: Option<&mut Expr>,
        iter: &mut Expr,
        line: usize,
    ) {
        // `if (y := f(x)) > 4`: the name stands for its value in the element.
        std::mem::take(&mut self.walrus)
            .into_iter()
            .for_each(|g| g.parts(parts));
        if let Some((p, held)) = pattern {
            named_parts(&p, Expr::Var(held, line), line, parts);
        }
        if parts.is_empty() {
            return;
        }
        if let Some(c) = cond {
            put_parts(c, parts);
        }
        put_parts(iter, parts);
    }

    /// The question of an `if` or a `while`, which may give its value a name.
    #[inline(never)]
    fn parse_condition(&mut self) -> Result<Expr, LangError> {
        if self.at_walrus() {
            self.parse_walrus()
        } else {
            self.parse_expr()
        }
    }

    /// `if n := f():`: the names, then the `if`, as one statement.
    #[inline(never)]
    fn given_first(mut given: Vec<Stmt>, asked: Stmt, line: usize) -> Stmt {
        given.push(asked);
        Stmt::If {
            cond: Expr::BoolLit(true, line),
            then_body: given,
            else_body: Vec::new(),
            line,
        }
    }

    /// `while chunk := read():` gives the name anew before every pass.
    #[inline(never)]
    fn while_given(mut given: Vec<Stmt>, cond: Expr, body: Vec<Stmt>, line: usize) -> Stmt {
        given.push(Stmt::If {
            cond: Expr::Unary {
                op: UnaryOp::Not,
                expr: Box::new(cond),
                line,
            },
            then_body: vec![Stmt::Break { line }],
            else_body: Vec::new(),
            line,
        });
        given.extend(body);
        Stmt::While {
            cond: Expr::BoolLit(true, line),
            body: given,
            line,
        }
    }

    /// `for i, (a, b) in ..`, after `for`.
    #[inline(never)]
    fn parse_for_pattern(&mut self, line: usize) -> Result<Stmt, LangError> {
        let target = self.parse_pattern()?;
        self.advance(); // in
        let iter = self.parse_expr()?;
        self.expect_kind(&TokenKind::Colon, ":")?;
        let body = self.parse_loop_body()?;
        let item = self.fresh_hidden("for_item");
        let mut all = Vec::new();
        self.bind_pattern(target, Expr::Var(item.clone(), line), line, &mut all)?;
        all.extend(body);
        Ok(Stmt::For {
            var: item,
            iter,
            body: all,
            line,
        })
    }

    /// After `case`: what must hold, and the names it gives with the block.
    #[inline(never)]
    fn parse_python_case(
        &mut self,
        value: Expr,
        line: usize,
    ) -> Result<(Option<Expr>, Vec<Stmt>), LangError> {
        let (tests, names) = self.parse_case(value, line)?;
        let guard = if self.match_kw(Keyword::If) {
            let mut g = self.parse_expr()?;
            put_parts(&mut g, &names);
            Some(g)
        } else {
            None
        };
        self.expect_kind(&TokenKind::Colon, ":")?;
        let mut body: Vec<Stmt> = names
            .into_iter()
            .map(|(name, value)| Stmt::Assign { name, value, line })
            .collect();
        body.extend(self.parse_stmt_block()?);
        self.skip_newlines();
        let cond = tests.into_iter().chain(guard).reduce(|a, b| Expr::Binary {
            op: BinOp::And,
            left: Box::new(a),
            right: Box::new(b),
            line,
        });
        Ok((cond, body))
    }

    #[inline(never)]
    fn skip_cause(&mut self) -> Result<(), LangError> {
        self.advance();
        self.parse_expr().map(drop)
    }

    /// `a, *b = xs`, `(a, b), c = pair`.
    #[inline(never)]
    fn parse_pattern_assign(&mut self, line: usize) -> Result<Vec<Stmt>, LangError> {
        let target = self.parse_pattern()?;
        self.expect_kind(&TokenKind::Eq, "=")?;
        let first = self.parse_expr()?;
        let value = if matches!(self.peek_kind(), TokenKind::Comma) {
            self.parse_return_list(first, line)?
        } else {
            first
        };
        let mut out = Vec::new();
        self.bind_pattern(target, value, line, &mut out)?;
        Ok(out)
    }

    #[inline(never)]
    fn rest_as_tuple(rest: String, body: Vec<Stmt>, line: usize) -> Vec<Stmt> {
        let mut all = vec![Stmt::Assign {
            name: rest.clone(),
            value: Expr::Call {
                name: crate::pyrt::TUPLE_FN.to_string(),
                args: vec![Expr::Var(rest, line)],
                line,
            },
            line,
        }];
        all.extend(body);
        all
    }

    /// Whether `name := value` stands here.
    fn at_walrus(&self) -> bool {
        self.python
            && matches!(self.peek_kind(), TokenKind::Ident(_))
            && matches!(self.peek_n(1), TokenKind::Colon)
            && matches!(self.peek_n(2), TokenKind::Eq)
    }

    /// `name := value`: the name; the value waits for the statement around it.
    fn parse_walrus(&mut self) -> Result<Expr, LangError> {
        let line = self.line();
        let name = self.expect_ident("the name")?;
        self.advance(); // :
        self.advance(); // =
        let value = self.parse_expr()?;
        self.walrus.push(Given::Name(name.clone(), value));
        Ok(Expr::Var(name, line))
    }

    /// The names given inside the expression just read, as lines before it.
    fn walrus_stmts(&mut self, line: usize) -> Vec<Stmt> {
        let mut out = Vec::new();
        std::mem::take(&mut self.walrus)
            .into_iter()
            .for_each(|g| g.lines(line, &mut out));
        out
    }

    /// `whole` was read with names given in a part that may not be asked for (`if m and
    /// (n := f(m)):`): those since `first` in its right side or first value, those since
    /// `second` in its last one. The hidden name that stands for it.
    #[inline(never)]
    fn given_when(&mut self, whole: Expr, first: Vec<Given>, second: Vec<Given>) -> Expr {
        let line = self.line();
        let held = self.fresh_hidden("when");
        self.walrus
            .push(Given::When(held.clone(), whole, first, second));
        Expr::Var(held, line)
    }

    fn parse_ui_block(&mut self) -> Result<Vec<UiStmt>, LangError> {
        let base_depth = self.depth;
        self.bump_depth()?;
        let res = self.parse_ui_block_inner();
        self.depth = base_depth;
        res
    }

    fn parse_ui_block_inner(&mut self) -> Result<Vec<UiStmt>, LangError> {
        let mut stmts = Vec::new();
        if !matches!(self.peek_kind(), TokenKind::Newline) {
            self.parse_ui_stmt_into(&mut stmts)?;
            return Ok(stmts);
        }
        self.skip_newlines();
        self.expect_kind(&TokenKind::Indent, "indented view block")?;
        self.skip_newlines();
        while !matches!(self.peek_kind(), TokenKind::Dedent | TokenKind::Eof) {
            self.parse_ui_stmt_into(&mut stmts)?;
            self.skip_newlines();
        }
        if matches!(self.peek_kind(), TokenKind::Dedent) {
            self.advance();
        }
        Ok(stmts)
    }

    fn parse_one_arg_ui_expr(&mut self) -> Result<Expr, LangError> {
        let has_parens = matches!(self.peek_kind(), TokenKind::LParen);
        if has_parens {
            self.advance();
        }
        let expr = self.parse_expr()?;
        if has_parens {
            self.expect_kind(&TokenKind::RParen, ")")?;
        }
        self.consume_newline_or_eof()?;
        Ok(expr)
    }

    fn parse_ui_stmt_into(&mut self, out: &mut Vec<UiStmt>) -> Result<(), LangError> {
        let line = self.line();
        if matches!(self.peek_kind(), TokenKind::Kw(Keyword::If)) {
            out.push(self.parse_ui_if()?);
            return Ok(());
        }
        if matches!(self.peek_kind(), TokenKind::Kw(Keyword::Sync)) {
            self.advance();
            let _ = self.match_kw(Keyword::Var) || self.match_kw(Keyword::Let);
            let name = self.expect_ident("state variable")?;
            if matches!(self.peek_kind(), TokenKind::Colon) {
                self.advance();
                let _ = self.parse_type_ann()?;
            }
            self.expect_kind(&TokenKind::Eq, "=")?;
            let value = self.parse_expr()?;
            self.consume_newline_or_eof()?;
            out.push(UiStmt::Stmt(Stmt::Assign { name, value, line }));
            return Ok(());
        }

        if !matches!(
            self.peek_n(1),
            TokenKind::Eq
                | TokenKind::PlusEq
                | TokenKind::MinusEq
                | TokenKind::StarEq
                | TokenKind::SlashEq
                | TokenKind::PercentEq
        ) {
            if let TokenKind::Ident(name) = self.peek_kind().clone() {
                match name.as_str() {
                    "Card" | "card" | "kart" | "VStack" | "vstack" | "HStack" | "hstack" => {
                        let canonical = match name.as_str() {
                            "Card" | "card" | "kart" => "Card".to_string(),
                            "VStack" | "vstack" => "VStack".to_string(),
                            "HStack" | "hstack" => "HStack".to_string(),
                            _ => unreachable!(),
                        };
                        self.advance();
                        if matches!(self.peek_kind(), TokenKind::LParen) {
                            self.advance();
                            while !matches!(self.peek_kind(), TokenKind::RParen | TokenKind::Eof) {
                                let _ = self.parse_expr()?;
                                if matches!(self.peek_kind(), TokenKind::Comma) {
                                    self.advance();
                                } else {
                                    break;
                                }
                            }
                            self.expect_kind(&TokenKind::RParen, ")")?;
                        }
                        self.expect_kind(&TokenKind::Colon, ":")?;
                        let children = self.parse_ui_block()?;
                        out.push(UiStmt::Container {
                            kind: canonical,
                            children,
                            line,
                        });
                        return Ok(());
                    }
                    "Title" | "başlık" | "heading" => {
                        self.advance();
                        let expr = self.parse_one_arg_ui_expr()?;
                        out.push(UiStmt::Title { expr, line });
                        return Ok(());
                    }
                    "Text" | "yazı" | "label" => {
                        self.advance();
                        let expr = self.parse_one_arg_ui_expr()?;
                        out.push(UiStmt::Text { expr, line });
                        return Ok(());
                    }
                    "Badge" | "rozet" | "badge" => {
                        self.advance();
                        let expr = self.parse_one_arg_ui_expr()?;
                        out.push(UiStmt::Badge { expr, line });
                        return Ok(());
                    }
                    "Button" | "düğme" | "button" => {
                        self.advance();
                        let has_parens = matches!(self.peek_kind(), TokenKind::LParen);
                        if has_parens {
                            self.advance();
                        }
                        let label = self.parse_expr()?;
                        let action = if matches!(self.peek_kind(), TokenKind::Comma) {
                            self.advance();
                            let act = self.parse_button_action(has_parens)?;
                            if has_parens {
                                self.expect_kind(&TokenKind::RParen, ")")?;
                            }
                            self.consume_newline_or_eof()?;
                            act
                        } else {
                            if has_parens {
                                self.expect_kind(&TokenKind::RParen, ")")?;
                            }
                            self.expect_kind(&TokenKind::Colon, ":")?;
                            let stmts = self.parse_stmt_block()?;
                            ButtonAction::Stmts(stmts)
                        };
                        out.push(UiStmt::Button {
                            label,
                            action,
                            line,
                        });
                        return Ok(());
                    }
                    "Slider" | "kaydırıcı" | "slider" => {
                        self.advance();
                        let has_parens = matches!(self.peek_kind(), TokenKind::LParen);
                        if has_parens {
                            self.advance();
                        }
                        let label = self.parse_expr()?;
                        self.expect_kind(&TokenKind::Comma, ",")?;
                        let var_name = self.expect_ident("slider variable")?;
                        self.expect_kind(&TokenKind::Comma, ",")?;
                        let min_or_range = self.parse_expr()?;
                        let (min, max) = match min_or_range {
                            Expr::Range { start, end, .. } => (*start, *end),
                            min => {
                                if matches!(self.peek_kind(), TokenKind::DotDot) {
                                    self.advance();
                                } else {
                                    self.expect_kind(&TokenKind::Comma, "..")?;
                                }
                                let max = self.parse_expr()?;
                                (min, max)
                            }
                        };
                        if has_parens {
                            self.expect_kind(&TokenKind::RParen, ")")?;
                        }
                        self.consume_newline_or_eof()?;
                        out.push(UiStmt::Slider {
                            label,
                            var_name,
                            min,
                            max,
                            line,
                        });
                        return Ok(());
                    }
                    "Progress" | "çubuk" | "meter" => {
                        self.advance();
                        let has_parens = matches!(self.peek_kind(), TokenKind::LParen);
                        if has_parens {
                            self.advance();
                        }
                        let label = self.parse_expr()?;
                        self.expect_kind(&TokenKind::Comma, ",")?;
                        let value = self.parse_expr()?;
                        self.expect_kind(&TokenKind::Comma, ",")?;
                        let max = self.parse_expr()?;
                        if has_parens {
                            self.expect_kind(&TokenKind::RParen, ")")?;
                        }
                        self.consume_newline_or_eof()?;
                        out.push(UiStmt::Progress {
                            label,
                            value,
                            max,
                            line,
                        });
                        return Ok(());
                    }
                    _ => {}
                }
            }
        }

        for stmt in self.parse_stmt_line()? {
            out.push(UiStmt::Stmt(stmt));
        }
        Ok(())
    }

    fn parse_ui_if(&mut self) -> Result<UiStmt, LangError> {
        let line = self.line();
        self.advance(); // if / eğer
        let cond = self.parse_expr()?;
        self.expect_kind(&TokenKind::Colon, ":")?;
        let then_body = self.parse_ui_block()?;
        self.skip_newlines();

        let else_body = if self.match_kw(Keyword::Else) {
            if matches!(self.peek_kind(), TokenKind::Kw(Keyword::If)) {
                vec![self.parse_ui_if()?]
            } else {
                self.expect_kind(&TokenKind::Colon, ":")?;
                self.parse_ui_block()?
            }
        } else {
            Vec::new()
        };

        Ok(UiStmt::If {
            cond,
            then_body,
            else_body,
            line,
        })
    }

    fn parse_button_action(&mut self, in_parens: bool) -> Result<ButtonAction, LangError> {
        if matches!(self.peek_kind(), TokenKind::PipePipe) {
            self.advance();
        } else if matches!(self.peek_kind(), TokenKind::Ident(s) if s == "do")
            && matches!(self.peek_n(1), TokenKind::Colon)
        {
            self.advance();
            self.advance();
        }
        let mut stmts = Vec::new();
        loop {
            stmts.extend(self.parse_single_stmt()?);
            if matches!(self.peek_kind(), TokenKind::Semicolon) {
                self.advance();
                if (in_parens && matches!(self.peek_kind(), TokenKind::RParen))
                    || (!in_parens
                        && matches!(
                            self.peek_kind(),
                            TokenKind::Newline | TokenKind::Dedent | TokenKind::Eof
                        ))
                {
                    break;
                }
            } else {
                break;
            }
        }
        Ok(ButtonAction::Stmts(stmts))
    }

    fn parse_expr(&mut self) -> Result<Expr, LangError> {
        let base_depth = self.depth;
        // Parenthesised / bracketed / argument sub-expressions walk the whole precedence ladder
        // (about ten parser frames per level), so each one is charged double.
        self.bump_depth_by(EXPR_DEPTH_COST)?;
        let res = self.parse_cond_expr(true);
        self.depth = base_depth;
        res
    }

    /// An expression that may not be a bare conditional expression: the iterable and filter of
    /// a comprehension, where `if` starts the filter (`[x for x in xs if x > 0]`).
    fn parse_expr_no_cond(&mut self) -> Result<Expr, LangError> {
        let base_depth = self.depth;
        self.bump_depth_by(EXPR_DEPTH_COST)?;
        let res = self.parse_cond_expr(false);
        self.depth = base_depth;
        res
    }

    /// `a if cond else b` (right-associative, lowest precedence, as in Python), and
    /// `a else b`: `a`, or `b` when evaluating `a` stops with a runtime error.
    fn parse_cond_expr(&mut self, allow_cond: bool) -> Result<Expr, LangError> {
        let before = self.walrus.len();
        let then_expr = self.parse_range()?;
        let after = self.walrus.len();
        if allow_cond
            && matches!(self.peek_kind(), TokenKind::Kw(Keyword::Else))
            && !matches!(self.peek_n(1), TokenKind::Colon)
        {
            let line = self.line();
            self.advance();
            self.bump_depth()?;
            let fallback = self.parse_cond_expr(true)?;
            return Ok(Expr::Call {
                name: crate::desugar::ELSE_MARK.to_string(),
                args: vec![then_expr, fallback],
                line,
            });
        }
        if !allow_cond || !matches!(self.peek_kind(), TokenKind::Kw(Keyword::If)) {
            return Ok(then_expr);
        }
        let line = self.line();
        self.advance();
        self.bump_depth()?;
        let cond = self.parse_range()?;
        if !self.match_kw(Keyword::Else) {
            return Err(LangError::ParseError {
                line,
                msg: "Expected `else` / `değilse` in conditional expression `a if c else b`".into(),
            });
        }
        let asked = self.walrus.len();
        let else_expr = self.parse_cond_expr(true)?;
        Ok(self.conditional([cond, then_expr, else_expr], [before, after, asked], line))
    }

    /// `then if cond else other`; `marks` count the names given before it, before `cond` and
    /// before `other`.
    #[inline(never)]
    fn conditional(&mut self, parts: [Expr; 3], marks: [usize; 3], line: usize) -> Expr {
        let [cond, then_expr, else_expr] = parts.map(Box::new);
        let [before, after, asked] = marks;
        let whole = Expr::Cond {
            cond,
            then_expr,
            else_expr,
            line,
        };
        if after == before && self.walrus.len() == asked {
            return whole;
        }
        // What the question gives stays in front of the whole.
        let second = self.walrus.split_off(asked);
        let first = self.walrus.drain(before..after).collect();
        self.given_when(whole, first, second)
    }

    /// Parses `for names in iter [if cond]` after `item` (the caller saw `for`), and any
    /// further `for .. in .. [if ..]` clauses: `[x * y for x in xs for y in ys if y > x]` is
    /// one list, read as `__flat([[x * y for y in ys if y > x] for x in xs])`.
    fn parse_comp_tail(&mut self, item: Expr, line: usize) -> Result<Expr, LangError> {
        let mut clauses: Vec<(Vec<String>, Expr, Option<Box<Expr>>)> = Vec::new();
        // `[a + b for i, (a, b) in ..]`: each name read as its part of the element.
        let mut parts: Vec<(String, Expr)> = Vec::new();
        loop {
            self.advance();
            let mut pattern = None;
            let vars = if self.at_loop_pattern() {
                vec![self.comp_pattern(&mut pattern)?]
            } else {
                self.parse_loop_names()?
            };
            let mut iter = self.parse_expr_no_cond()?;
            if let [name] = vars.as_slice() {
                say_it_by_name(&mut iter, name);
            }
            if vars.len() > 1 {
                // As in a `for` statement, two names over a map are its keys and values.
                iter = Expr::Call {
                    name: stdlib::PAIRS_FN.to_string(),
                    args: vec![iter],
                    line,
                };
            }
            let mut cond: Option<Box<Expr>> = None;
            // `if a if b` is `if a and b`.
            while self.match_kw(Keyword::If) {
                let next = self.parse_expr_no_cond()?;
                cond = Some(Box::new(match cond {
                    None => next,
                    Some(before) => Expr::Binary {
                        op: BinOp::And,
                        left: before,
                        right: Box::new(next),
                        line,
                    },
                }));
            }
            if self.python || pattern.is_some() {
                self.comp_parts(pattern, &mut parts, cond.as_deref_mut(), &mut iter, line);
            }
            clauses.push((vars, iter, cond));
            if !matches!(self.peek_kind(), TokenKind::Kw(Keyword::For)) {
                break;
            }
            self.bump_depth()?;
        }
        let mut expr = item;
        if !parts.is_empty() {
            put_parts(&mut expr, &parts);
        }
        let last = clauses.len() - 1;
        for (k, (vars, iter, cond)) in clauses.into_iter().enumerate().rev() {
            let comp = Expr::ListComp {
                item: Box::new(expr),
                vars,
                iter: Box::new(iter),
                cond,
                line,
            };
            expr = if k == last {
                comp
            } else {
                Expr::Call {
                    name: stdlib::FLAT_FN.to_string(),
                    args: vec![comp],
                    line,
                }
            };
        }
        Ok(expr)
    }

    fn parse_range(&mut self) -> Result<Expr, LangError> {
        let left = self.parse_or()?;
        let mut expr = if matches!(self.peek_kind(), TokenKind::DotDot) {
            let line = self.line();
            self.advance();
            // `a..=b` includes `b`, like `a to b`.
            let inclusive = matches!(self.peek_kind(), TokenKind::Eq);
            if inclusive {
                self.advance();
            }
            let right = self.parse_or()?;
            let end = if inclusive {
                Expr::Binary {
                    op: BinOp::Add,
                    left: Box::new(right),
                    right: Box::new(Expr::IntLit(1, line)),
                    line,
                }
            } else {
                right
            };
            Expr::Range {
                start: Box::new(left),
                end: Box::new(end),
                line,
            }
        } else if matches!(self.peek_kind(), TokenKind::Ident(s) if s == "to" || s == "ila") {
            // `a to b` / `a ila b`: inclusive range, `a..b + 1`.
            let line = self.line();
            self.advance();
            let right = self.parse_or()?;
            Expr::Range {
                start: Box::new(left),
                end: Box::new(Expr::Binary {
                    op: BinOp::Add,
                    left: Box::new(right),
                    right: Box::new(Expr::IntLit(1, line)),
                    line,
                }),
                line,
            }
        } else {
            left
        };
        // `xs where cond` / `xs olan cond`: the elements for which `cond` holds, as `it`.
        // `xs by key` / `xs göre key`: the elements in the order of `key`, each as `it`.
        while matches!(self.peek_kind(), TokenKind::Ident(s) if matches!(s.as_str(), "where" | "olan" | "by" | "göre"))
        {
            let line = self.line();
            let sorts = matches!(self.peek_kind(), TokenKind::Ident(s) if s == "by" || s == "göre");
            self.bump_depth()?;
            self.advance();
            let cond = self.parse_or()?;
            if sorts {
                expr = Self::sorted_by(expr, cond, line);
                continue;
            }
            expr = Expr::ListComp {
                item: Box::new(Expr::Var(IT.to_string(), line)),
                vars: vec![IT.to_string()],
                iter: Box::new(expr),
                cond: Some(Box::new(cond)),
                line,
            };
        }
        Ok(expr)
    }

    /// The elements of `list` in the order of `key`, where `key` names the element as `it`.
    fn sorted_by(list: Expr, key: Expr, line: usize) -> Expr {
        Expr::Call {
            name: stdlib::BY_FN.to_string(),
            args: vec![Expr::ListComp {
                item: Box::new(Expr::ListLit(
                    vec![key, Expr::Var(IT.to_string(), line)],
                    line,
                )),
                vars: vec![IT.to_string()],
                iter: Box::new(list),
                cond: None,
                line,
            }],
            line,
        }
    }

    /// `left and right`, `left or right`, where `right` was read with the names given since
    /// `before`. Built here to keep the functions that call themselves small on the stack.
    #[inline(never)]
    fn joined(&mut self, op: BinOp, left: Expr, right: Expr, before: usize, line: usize) -> Expr {
        let whole = Expr::Binary {
            op,
            left: Box::new(left),
            right: Box::new(right),
            line,
        };
        if self.walrus.len() == before {
            return whole;
        }
        let given = self.walrus.split_off(before);
        self.given_when(whole, given, Vec::new())
    }

    fn parse_or(&mut self) -> Result<Expr, LangError> {
        let base_depth = self.depth;
        let mut left = self.parse_and()?;
        while matches!(
            self.peek_kind(),
            TokenKind::Kw(Keyword::Or) | TokenKind::PipePipe
        ) {
            let line = self.line();
            self.bump_depth()?;
            self.advance();
            let before = self.walrus.len();
            let right = self.parse_and()?;
            left = self.joined(BinOp::Or, left, right, before, line);
        }
        self.depth = base_depth;
        Ok(left)
    }

    fn parse_and(&mut self) -> Result<Expr, LangError> {
        let base_depth = self.depth;
        let mut left = self.parse_not()?;
        while matches!(
            self.peek_kind(),
            TokenKind::Kw(Keyword::And) | TokenKind::AmpAmp
        ) {
            let line = self.line();
            self.bump_depth()?;
            self.advance();
            let before = self.walrus.len();
            let right = self.parse_not()?;
            left = self.joined(BinOp::And, left, right, before, line);
        }
        self.depth = base_depth;
        Ok(left)
    }

    /// The word `not` reads a whole comparison: `not a == b` is `not (a == b)` and
    /// `not x in xs` is `not (x in xs)`, as in Python. The symbol `!` binds only to the value
    /// after it (`!done == other`), and so does a `not` that is itself an operand (`a == not b`).
    fn parse_not(&mut self) -> Result<Expr, LangError> {
        if !matches!(self.peek_kind(), TokenKind::Kw(Keyword::Not)) {
            return self.parse_cmp();
        }
        let line = self.line();
        self.advance();
        let base_depth = self.depth;
        self.bump_depth()?;
        let expr = self.parse_not()?;
        self.depth = base_depth;
        Ok(Expr::Unary {
            op: UnaryOp::Not,
            expr: Box::new(expr),
            line,
        })
    }

    fn parse_cmp(&mut self) -> Result<Expr, LangError> {
        let base_depth = self.depth;
        let mut left = self.parse_bitor()?;
        // The right operand of the ordering comparison just parsed, for `a < b < c`.
        let mut chain: Option<Expr> = None;
        loop {
            let negated_in = matches!(self.peek_kind(), TokenKind::Kw(Keyword::Not))
                && matches!(self.peek_n(1), TokenKind::Ident(s) if s == "in" || s == "içinde");
            if negated_in
                || matches!(self.peek_kind(), TokenKind::Ident(s) if s == "in" || s == "içinde")
            {
                let line = self.line();
                self.bump_depth()?;
                if negated_in {
                    self.advance();
                }
                self.advance();
                let container = self.parse_bitor()?;
                let contains = Expr::MethodCall {
                    target: Box::new(container),
                    method: "contains".to_string(),
                    args: vec![left],
                    line,
                };
                left = if negated_in {
                    Expr::Unary {
                        op: UnaryOp::Not,
                        expr: Box::new(contains),
                        line,
                    }
                } else {
                    contains
                };
                chain = None;
                continue;
            }
            let object = match self.peek_kind() {
                TokenKind::Ident(s) if s == crate::habits::IS_MARK => Some(true),
                TokenKind::Ident(s) if s == crate::habits::IS_NOT_MARK => Some(false),
                _ => None,
            };
            if let Some(yes) = object {
                let line = self.line();
                self.bump_depth()?;
                self.advance();
                let right = self.parse_bitor()?;
                let same = Expr::Call {
                    name: crate::pyrt::IS_FN.to_string(),
                    args: vec![left, right],
                    line,
                };
                left = if yes {
                    same
                } else {
                    Expr::Unary {
                        op: UnaryOp::Not,
                        expr: Box::new(same),
                        line,
                    }
                };
                chain = None;
                continue;
            }
            let op = match self.peek_kind() {
                TokenKind::EqEq => BinOp::Eq,
                TokenKind::BangEq => BinOp::Ne,
                TokenKind::Lt => BinOp::Lt,
                TokenKind::Le => BinOp::Le,
                TokenKind::Gt => BinOp::Gt,
                TokenKind::Ge => BinOp::Ge,
                _ => break,
            };
            let line = self.line();
            self.bump_depth()?;
            self.advance();
            let right = self.parse_bitor()?;
            // In Python `a == b != c` is a chain as well.
            let ordering =
                self.python || matches!(op, BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge);
            if let (Some(middle), true) = (chain.take(), ordering) {
                (left, chain) = self.link(left, middle, op, right, line)?;
                continue;
            }
            chain = ordering.then(|| right.clone());
            left = Expr::Binary {
                op,
                left: Box::new(left),
                right: Box::new(right),
                line,
            };
        }
        self.depth = base_depth;
        Ok(left)
    }

    /// `a < b < c` is `a < b and b < c`, where `left` is `a < b`: the whole, and the value a
    /// further comparison goes on from. The middle value is written once but read twice, so
    /// it must be one that costs nothing to read again, or is worked out once ([`chain_once`]).
    #[inline(never)]
    fn link(
        &self,
        left: Expr,
        middle: Expr,
        op: BinOp,
        right: Expr,
        line: usize,
    ) -> Result<(Expr, Option<Expr>), LangError> {
        if !is_plain_value(&middle) {
            if self.python {
                if let Ok(whole) = chain_once(left, op, right, line) {
                    return Ok((whole, None));
                }
            }
            return Err(LangError::ParseError {
                line,
                msg: "The middle of a chained comparison (`a < b < c`) is read twice: \
                      store it in a variable first"
                    .into(),
            });
        }
        let whole = Expr::Binary {
            op: BinOp::And,
            left: Box::new(left),
            right: Box::new(Expr::Binary {
                op,
                left: Box::new(middle),
                right: Box::new(right.clone()),
                line,
            }),
            line,
        };
        Ok((whole, Some(right)))
    }

    /// `a | b`, `a ^ b`, `a & b` (docs/DESIGN_V33.md): below comparison, above `+`, as in
    /// Python. They read as helpers that take sets, maps and whole numbers.
    /// `a | b`, `a ^ b`, `a & b`, `a << n`, `a >> n` at Python's precedence (docs/DESIGN_V33.md).
    /// A plain expression costs one frame more than before: the operators, which are rare,
    /// are read in [`Self::parse_bits_rest`].
    fn parse_bitor(&mut self) -> Result<Expr, LangError> {
        let left = self.parse_add()?;
        if self.bit_op().is_none() {
            return Ok(left);
        }
        self.parse_bits_rest(left, 1)
    }

    /// The bit operator ahead: its precedence (`|` lowest), its helper and its tokens.
    fn bit_op(&self) -> Option<(u8, &'static str, usize)> {
        match (self.peek_kind(), self.peek_n(1)) {
            (TokenKind::Ident(s), _) if s == crate::lexer::BAR_MARK => Some((1, "__py_bor", 1)),
            (TokenKind::Ident(s), _) if s == crate::lexer::CARET_MARK => Some((2, "__py_bxor", 1)),
            (TokenKind::Ident(s), _) if s == crate::lexer::AMP_MARK => Some((3, "__py_band", 1)),
            (TokenKind::Lt, TokenKind::Lt) => Some((4, "__py_shl", 2)),
            (TokenKind::Gt, TokenKind::Gt) => Some((4, "__py_shr", 2)),
            _ => None,
        }
    }

    #[inline(never)]
    fn parse_bits_rest(&mut self, mut left: Expr, min: u8) -> Result<Expr, LangError> {
        let base_depth = self.depth;
        while let Some((prec, helper, tokens)) = self.bit_op() {
            if prec < min {
                break;
            }
            let line = self.line();
            self.bump_depth()?;
            for _ in 0..tokens {
                self.advance();
            }
            let mut right = self.parse_add()?;
            while let Some((next, _, _)) = self.bit_op() {
                if next <= prec {
                    break;
                }
                right = self.parse_bits_rest(right, next)?;
            }
            left = Expr::Call {
                name: helper.to_string(),
                args: vec![left, right],
                line,
            };
        }
        self.depth = base_depth;
        Ok(left)
    }

    fn parse_add(&mut self) -> Result<Expr, LangError> {
        let base_depth = self.depth;
        let mut left = self.parse_mul()?;
        loop {
            let op = match self.peek_kind() {
                TokenKind::Plus => BinOp::Add,
                TokenKind::Minus => BinOp::Sub,
                _ => break,
            };
            let line = self.line();
            self.bump_depth()?;
            self.advance();
            let right = self.parse_mul()?;
            left = Expr::Binary {
                op,
                left: Box::new(left),
                right: Box::new(right),
                line,
            };
        }
        self.depth = base_depth;
        Ok(left)
    }

    fn parse_mul(&mut self) -> Result<Expr, LangError> {
        let base_depth = self.depth;
        let mut left = self.parse_unary()?;
        loop {
            let op = match self.peek_kind() {
                TokenKind::Star => BinOp::Mul,
                TokenKind::Slash => BinOp::Div,
                TokenKind::Percent => BinOp::Rem,
                // `a // b`: the division rounded down, as in Python.
                TokenKind::Ident(w) if w == crate::habits::FLOOR_DIV => {
                    left = self.parse_floor_div(left)?;
                    continue;
                }
                TokenKind::At => {
                    // `a @ b`: matrix product, the `matmul` builtin.
                    let line = self.line();
                    self.bump_depth()?;
                    self.advance();
                    let right = self.parse_unary()?;
                    left = Expr::Call {
                        name: "matmul".to_string(),
                        args: vec![left, right],
                        line,
                    };
                    continue;
                }
                _ => break,
            };
            let line = self.line();
            self.bump_depth()?;
            self.advance();
            let right = self.parse_unary()?;
            left = Expr::Binary {
                op,
                left: Box::new(left),
                right: Box::new(right),
                line,
            };
        }
        self.depth = base_depth;
        Ok(left)
    }

    fn parse_unary(&mut self) -> Result<Expr, LangError> {
        let line = self.line();
        match self.peek_kind() {
            TokenKind::Minus => {
                self.advance();
                let base_depth = self.depth;
                self.bump_depth()?;
                let expr = self.parse_unary()?;
                self.depth = base_depth;
                Ok(Expr::Unary {
                    op: UnaryOp::Neg,
                    expr: Box::new(expr),
                    line,
                })
            }
            TokenKind::Plus if self.python => self.parse_plus(line),
            // `~x` is `-x - 1`.
            TokenKind::Ident(w) if w == crate::lexer::TILDE_MARK => self.parse_tilde(line),
            TokenKind::Kw(Keyword::Not) | TokenKind::Bang => {
                self.advance();
                let base_depth = self.depth;
                self.bump_depth()?;
                let expr = self.parse_unary()?;
                self.depth = base_depth;
                Ok(Expr::Unary {
                    op: UnaryOp::Not,
                    expr: Box::new(expr),
                    line,
                })
            }
            _ => self.parse_power(),
        }
    }

    /// `a ** b`: power. It binds tighter than a sign on its left (`-2 ** 2` is `-4`), takes a
    /// signed exponent (`2.0 ** -1`) and groups to the right (`2 ** 3 ** 2` is `2 ** 9`).
    fn parse_power(&mut self) -> Result<Expr, LangError> {
        let base = self.parse_postfix()?;
        if !matches!(self.peek_kind(), TokenKind::StarStar) {
            return Ok(base);
        }
        let line = self.line();
        let base_depth = self.depth;
        self.bump_depth()?;
        self.advance();
        let exponent = self.parse_unary()?;
        self.depth = base_depth;
        Ok(Expr::Call {
            name: crate::stdlib::POW_FN.to_string(),
            args: vec![base, exponent],
            line,
        })
    }

    fn parse_postfix(&mut self) -> Result<Expr, LangError> {
        let base_depth = self.depth;
        let mut expr = self.parse_primary()?;
        loop {
            let line = self.line();
            if matches!(self.peek_kind(), TokenKind::LBracket | TokenKind::Dot) {
                self.bump_depth()?;
            }
            match self.peek_kind() {
                TokenKind::LBracket => {
                    self.advance();
                    let start = if matches!(self.peek_kind(), TokenKind::Colon) {
                        None
                    } else {
                        let first = self.parse_expr()?;
                        // `grid[x, y]`: the key is a tuple.
                        if self.python && matches!(self.peek_kind(), TokenKind::Comma) {
                            let mut parts = vec![first];
                            while matches!(self.peek_kind(), TokenKind::Comma) {
                                self.advance();
                                if matches!(self.peek_kind(), TokenKind::RBracket) {
                                    break;
                                }
                                parts.push(self.parse_expr()?);
                            }
                            Some(Expr::ListLit(parts, self.tuple_at(line)))
                        } else {
                            Some(first)
                        }
                    };
                    if matches!(self.peek_kind(), TokenKind::Colon) {
                        // `xs[a:b]`, `xs[:b]`, `xs[a:]`: a slice, lowered to `.slice(a, b)`
                        // with `()` for an open bound.
                        self.advance();
                        let end =
                            if matches!(self.peek_kind(), TokenKind::RBracket | TokenKind::Colon) {
                                None
                            } else {
                                Some(self.parse_expr()?)
                            };
                        let bound = |b: Option<Expr>| b.unwrap_or(Expr::UnitLit(line));
                        if matches!(self.peek_kind(), TokenKind::Colon) {
                            expr = self.parse_step_slice(expr, bound(start), bound(end), line)?;
                            continue;
                        }
                        self.expect_kind(&TokenKind::RBracket, "]")?;
                        expr = Expr::MethodCall {
                            target: Box::new(expr),
                            method: "slice".to_string(),
                            args: vec![bound(start), bound(end)],
                            line,
                        };
                    } else {
                        self.expect_kind(&TokenKind::RBracket, "]")?;
                        let index = start.ok_or_else(|| LangError::ParseError {
                            line,
                            msg: "Expected an index inside `[]`".into(),
                        })?;
                        expr = match index {
                            // `xs[a..b]`, `xs[a..=b]`, `xs[a to b]`: a slice too.
                            Expr::Range { start, end, .. } => Expr::MethodCall {
                                target: Box::new(expr),
                                method: "slice".to_string(),
                                args: vec![*start, *end],
                                line,
                            },
                            index => Expr::Index {
                                target: Box::new(expr),
                                index: Box::new(index),
                                line,
                            },
                        };
                    }
                }
                TokenKind::Dot => {
                    self.advance();
                    let member = self.expect_ident("field or method")?;
                    if matches!(self.peek_kind(), TokenKind::LParen) {
                        self.advance();
                        let args = self.parse_arg_list()?;
                        self.expect_kind(&TokenKind::RParen, ")")?;
                        expr = Expr::MethodCall {
                            target: Box::new(expr),
                            method: member,
                            args,
                            line,
                        };
                    } else {
                        expr = Expr::FieldAccess {
                            target: Box::new(expr),
                            field: member,
                            line,
                        };
                    }
                }
                // `ops[key](a, b)`, `make()(x)`: what the value before the bracket holds is
                // called (docs/DESIGN_V24.md).
                TokenKind::LParen
                    if matches!(
                        expr,
                        Expr::Index { .. } | Expr::Call { .. } | Expr::MethodCall { .. }
                    ) =>
                {
                    expr = self.parse_value_call(expr, line)?;
                }
                _ => break,
            }
        }
        self.depth = base_depth;
        Ok(expr)
    }

    /// Parses `name` or `a, b, ...` followed by `in` / `içinde` (for loops and comprehensions).
    fn parse_loop_names(&mut self) -> Result<Vec<String>, LangError> {
        let mut names = vec![self.expect_ident("loop variable")?];
        while matches!(self.peek_kind(), TokenKind::Comma) {
            self.advance();
            names.push(self.expect_ident("loop variable")?);
        }
        // `for _, _, files in os.walk(d)`: the last of one name is the one that is kept, as in
        // Python; the others get names nothing can read.
        for i in 0..names.len() {
            if (self.python || names[i] == "_") && names[i + 1..].contains(&names[i]) {
                names[i] = format!("__pl_skip{i}");
            }
        }
        let mut seen = std::collections::HashSet::new();
        for name in &names {
            if !seen.insert(name.as_str()) {
                return Err(LangError::ParseError {
                    line: self.line(),
                    msg: format!("Loop variable `{name}` appears twice"),
                });
            }
        }
        let in_line = self.line();
        match self.advance().kind {
            TokenKind::Ident(ref s) if s == "in" || s == "içinde" => Ok(names),
            other => Err(LangError::ParseError {
                line: in_line,
                msg: format!("Expected `in` / `içinde`, found {other:?}"),
            }),
        }
    }

    fn parse_arg_list(&mut self) -> Result<Vec<Expr>, LangError> {
        let mut args = Vec::new();
        while !matches!(self.peek_kind(), TokenKind::RParen | TokenKind::Eof) {
            let line = self.line();
            // `f(*xs)`, `f(**opts)` (docs/DESIGN_V33.md): a list spread into the arguments,
            // a map into the named ones.
            if matches!(self.peek_kind(), TokenKind::Star | TokenKind::StarStar) {
                let named = matches!(self.peek_kind(), TokenKind::StarStar);
                self.advance();
                let value = self.parse_expr()?;
                args.push(crate::habit_calls::spread(value, named, line));
                if matches!(self.peek_kind(), TokenKind::Comma) {
                    self.advance();
                    continue;
                }
                break;
            }
            // `f(a, limit = 3)`: an argument given by the parameter's name.
            if matches!(self.peek_kind(), TokenKind::Ident(_))
                && matches!(self.peek_n(1), TokenKind::Eq)
            {
                args.push(self.parse_named_arg(line)?);
                if matches!(self.peek_kind(), TokenKind::Comma) {
                    self.advance();
                    continue;
                }
                break;
            }
            let arg = self.parse_expr()?;
            // `sum(x * x for x in xs)`: a sole comprehension argument needs no brackets.
            if args.is_empty() && matches!(self.peek_kind(), TokenKind::Kw(Keyword::For)) {
                args.push(self.parse_comp_tail(arg, line)?);
                break;
            }
            args.push(arg);
            if matches!(self.peek_kind(), TokenKind::Comma) {
                self.advance();
            } else {
                break;
            }
        }
        Ok(args)
    }

    fn parse_primary(&mut self) -> Result<Expr, LangError> {
        let tok = self.advance();
        let line = tok.line;
        match tok.kind {
            TokenKind::Int(n) => {
                if let Some((dim, label)) = self.try_consume_unit_suffix() {
                    Ok(Expr::QtyLit {
                        raw: n as f64,
                        dim,
                        label,
                        line,
                    })
                } else {
                    Ok(Expr::IntLit(n, line))
                }
            }
            TokenKind::Float(f) => {
                if let Some((dim, label)) = self.try_consume_unit_suffix() {
                    Ok(Expr::QtyLit {
                        raw: f,
                        dim,
                        label,
                        line,
                    })
                } else {
                    Ok(Expr::FloatLit(f, line))
                }
            }
            TokenKind::Kw(Keyword::True) => Ok(Expr::BoolLit(true, line)),
            TokenKind::Kw(Keyword::False) => Ok(Expr::BoolLit(false, line)),
            TokenKind::Str(mut parts) => {
                if self.python {
                    self.join_texts(&mut parts);
                }
                if matches!(self.peek_kind(), TokenKind::Dot)
                    && matches!(self.peek_n(1), TokenKind::Ident(m) if m == "format")
                    && matches!(self.peek_n(2), TokenKind::LParen)
                {
                    return self.parse_format_call(parts, line);
                }
                self.build_str_expr(parts, line)
            }
            TokenKind::Kw(Keyword::Secret) => {
                self.expect_kind(&TokenKind::LParen, "(")?;
                let inner = self.parse_expr()?;
                self.expect_kind(&TokenKind::RParen, ")")?;
                Ok(Expr::Secret {
                    expr: Box::new(inner),
                    line,
                })
            }
            TokenKind::Kw(Keyword::Print) => self.parse_print(line),
            // `lambda x: x * 2`, `lambda: 0`, `lambda a, b: a + b`.
            TokenKind::Ident(name)
                if name == "lambda"
                    && (matches!(self.peek_kind(), TokenKind::Colon)
                        || (matches!(self.peek_kind(), TokenKind::Ident(_))
                            && matches!(
                                self.peek_n(1),
                                TokenKind::Colon | TokenKind::Comma | TokenKind::Eq
                            ))) =>
            {
                self.parse_lambda(line)
            }
            TokenKind::Ident(name) if name == crate::habits::EMPTY_TUPLE => {
                Ok(Expr::ListLit(Vec::new(), self.tuple_at(line)))
            }
            TokenKind::Ident(name) => {
                if matches!(self.peek_kind(), TokenKind::LParen) {
                    self.advance();
                    // `run(lambda: 3)` is a call.
                    if matches!(self.peek_kind(), TokenKind::Ident(first) if first != "lambda")
                        && matches!(self.peek_n(1), TokenKind::Colon)
                    {
                        self.parse_model_init(name, line)
                    } else {
                        let args = self.parse_arg_list()?;
                        self.expect_kind(&TokenKind::RParen, ")")?;
                        Ok(Expr::Call { name, args, line })
                    }
                } else {
                    Ok(Expr::Var(name, line))
                }
            }
            TokenKind::LBracket => {
                let mut items = Vec::new();
                if matches!(self.peek_kind(), TokenKind::Star) {
                    return self.parse_list_spread(items, line);
                }
                if !matches!(self.peek_kind(), TokenKind::RBracket | TokenKind::Eof) {
                    let first = self.parse_expr()?;
                    if matches!(self.peek_kind(), TokenKind::Kw(Keyword::For)) {
                        let comp = self.parse_comp_tail(first, line)?;
                        self.expect_kind(&TokenKind::RBracket, "]")?;
                        return Ok(comp);
                    }
                    items.push(first);
                    // Without a comma the literal must end here (`[1 2]` stays an error).
                    if matches!(self.peek_kind(), TokenKind::Comma) {
                        self.advance();
                    } else {
                        self.expect_kind(&TokenKind::RBracket, "]")?;
                        return Ok(Expr::ListLit(items, line));
                    }
                }
                while !matches!(self.peek_kind(), TokenKind::RBracket | TokenKind::Eof) {
                    if matches!(self.peek_kind(), TokenKind::Star) {
                        return self.parse_list_spread(items, line);
                    }
                    items.push(self.parse_expr()?);
                    if matches!(self.peek_kind(), TokenKind::Comma) {
                        self.advance();
                    } else {
                        break;
                    }
                }
                self.expect_kind(&TokenKind::RBracket, "]")?;
                Ok(Expr::ListLit(items, line))
            }
            TokenKind::LBrace => self.parse_brace(line),
            TokenKind::LParen => {
                if matches!(self.peek_kind(), TokenKind::RParen) {
                    self.advance();
                    return Ok(Expr::UnitLit(line));
                }
                // `(n := len(xs))`, `(*xs, 1)`.
                if self.at_walrus() || self.python && matches!(self.peek_kind(), TokenKind::Star) {
                    return self.parse_python_brackets(line);
                }
                let expr = self.parse_expr()?;
                if matches!(self.peek_kind(), TokenKind::Comma) {
                    return self.parse_tuple_rest(expr, line);
                }
                // `(x * 2 for x in xs)`: a comprehension in round brackets is the list.
                if matches!(self.peek_kind(), TokenKind::Kw(Keyword::For)) {
                    let list = self.parse_comp_tail(expr, line)?;
                    self.expect_kind(&TokenKind::RParen, ")")?;
                    return Ok(list);
                }
                self.expect_kind(&TokenKind::RParen, ")")?;
                Ok(expr)
            }
            other => Err(LangError::ParseError {
                line,
                msg: format!("Unexpected token in expression: {other:?}"),
            }),
        }
    }

    /// `[*xs, 1, *ys]`: the rest of a list from its first `*`, read as the lists joined.
    #[inline(never)]
    fn parse_list_spread(&mut self, mut items: Vec<Expr>, line: usize) -> Result<Expr, LangError> {
        while !matches!(self.peek_kind(), TokenKind::RBracket | TokenKind::Eof) {
            if matches!(self.peek_kind(), TokenKind::Star) {
                self.advance();
                let list = self.parse_expr()?;
                items.push(crate::habit_calls::spread(list, false, line));
            } else {
                items.push(self.parse_expr()?);
            }
            if matches!(self.peek_kind(), TokenKind::Comma) {
                self.advance();
            } else {
                break;
            }
        }
        self.expect_kind(&TokenKind::RBracket, "]")?;
        // One list alone is copied: `[*xs]` is a list of its own.
        if items.len() == 1 {
            items.push(crate::habit_calls::spread(
                Expr::ListLit(Vec::new(), line),
                false,
                line,
            ));
        }
        Ok(crate::habit_calls::gather(items, line).0)
    }

    /// `{..}` after its brace: a map, a set or a comprehension of either. Kept out of
    /// `parse_primary`, whose frame every nested bracket pays for.
    #[inline(never)]
    fn parse_brace(&mut self, line: usize) -> Result<Expr, LangError> {
        let mut entries = Vec::new();
        // `{**base, "k": v}`: what stands before it is put under what follows.
        let mut under: Option<Expr> = None;
        while !matches!(self.peek_kind(), TokenKind::RBrace | TokenKind::Eof) {
            if matches!(self.peek_kind(), TokenKind::StarStar) {
                self.advance();
                let more = self.parse_expr()?;
                let mut pieces = Vec::new();
                pieces.extend(under.take());
                if !entries.is_empty() || pieces.is_empty() {
                    pieces.push(Expr::MapLit(std::mem::take(&mut entries), line));
                }
                pieces.push(more);
                under = pieces.into_iter().reduce(|a, b| Expr::Call {
                    name: crate::pyrt::BOR_FN.to_string(),
                    args: vec![a, b],
                    line,
                });
                if matches!(self.peek_kind(), TokenKind::Comma) {
                    self.advance();
                    continue;
                }
                break;
            }
            let key = self.parse_expr()?;
            if entries.is_empty()
                && matches!(
                    self.peek_kind(),
                    TokenKind::Comma | TokenKind::RBrace | TokenKind::Kw(Keyword::For)
                )
            {
                return self.parse_set_rest(key, line);
            }
            self.expect_kind(&TokenKind::Colon, ":")?;
            let val = self.parse_expr()?;
            if entries.is_empty() && matches!(self.peek_kind(), TokenKind::Kw(Keyword::For)) {
                return self.parse_map_comp(key, val, line);
            }
            entries.push((key, val));
            if matches!(self.peek_kind(), TokenKind::Comma) {
                self.advance();
            } else {
                break;
            }
        }
        self.expect_kind(&TokenKind::RBrace, "}")?;
        if let Some(under) = under {
            if entries.is_empty() {
                return Ok(under);
            }
            return Ok(Expr::Call {
                name: crate::pyrt::BOR_FN.to_string(),
                args: vec![under, Expr::MapLit(entries, line)],
                line,
            });
        }
        Ok(Expr::MapLit(entries, line))
    }

    /// `Name(field: value, ..)` after its `(`.
    #[inline(never)]
    fn parse_model_init(&mut self, name: String, line: usize) -> Result<Expr, LangError> {
        let mut fields = Vec::new();
        while !matches!(self.peek_kind(), TokenKind::RParen | TokenKind::Eof) {
            let field_name = self.expect_ident("field")?;
            self.expect_kind(&TokenKind::Colon, ":")?;
            let val = self.parse_expr()?;
            fields.push((field_name, val));
            if matches!(self.peek_kind(), TokenKind::Comma) {
                self.advance();
            } else {
                break;
            }
        }
        self.expect_kind(&TokenKind::RParen, ")")?;
        Ok(Expr::ModelInit { name, fields, line })
    }

    fn try_consume_unit_suffix(&mut self) -> Option<(DimVec, String)> {
        if let TokenKind::Ident(ident) = self.peek_kind() {
            if let Some((dim, _canonical)) = resolve_unit_name(ident) {
                let label = ident.clone();
                self.advance();
                return Some((dim, label));
            }
        }
        None
    }

    fn build_str_expr(&self, parts: Vec<StrPart>, line: usize) -> Result<Expr, LangError> {
        if parts.is_empty() {
            return Ok(Expr::StrLit(String::new(), line));
        }
        if parts.len() == 1 {
            if let StrPart::Lit(s) = &parts[0] {
                return Ok(Expr::StrLit(s.clone(), line));
            }
        }
        let mut interp_parts = Vec::with_capacity(parts.len());
        for part in parts {
            match part {
                StrPart::Lit(s) => interp_parts.push(InterpPart::Lit(s)),
                StrPart::Expr {
                    src,
                    line: expr_line,
                } => {
                    if src.trim().is_empty() {
                        return Err(LangError::ParseError {
                            line: expr_line,
                            msg: "Empty `{}` interpolation in string".into(),
                        });
                    }
                    // `{value:format}`: the format becomes the second argument of a call.
                    let (src, format) = split_format(&src);
                    // `{total=}`: the text before the value too.
                    let (mut quoted, mut made_text) = (false, false);
                    let src = match src.trim_end().strip_suffix('=') {
                        Some(before) if self.python && !before.ends_with(['=', '!', '<', '>']) => {
                            interp_parts.push(InterpPart::Lit(src.to_string()));
                            quoted = format.is_none();
                            before
                        }
                        _ => src,
                    };
                    // `{name!r}`.
                    let src = match src.trim_end().strip_suffix("!r") {
                        Some(before) if self.python => {
                            quoted = true;
                            before
                        }
                        _ => match src.trim_end().strip_suffix("!s") {
                            Some(before) if self.python => {
                                quoted = false;
                                made_text = true;
                                before
                            }
                            _ => src,
                        },
                    };
                    if let Some(format) = format {
                        if src.trim().is_empty() {
                            return Err(LangError::ParseError {
                                line: expr_line,
                                msg: "A format needs a value in front of the `:`".into(),
                            });
                        }
                        // A format with a `{value}` of its own (`{name:>{width}}`) is put
                        // together and checked when the line runs.
                        if !format.contains('{') && !self.wider_format(format) {
                            crate::stdlib::parse_format(format).map_err(|msg| {
                                LangError::ParseError {
                                    line: expr_line,
                                    msg,
                                }
                            })?;
                        }
                    }
                    let inner = crate::pylib::resolve_inline(lex_inline_expr(
                        src,
                        expr_line,
                        self.python,
                    )?)?;
                    let toks = crate::habits::normalize_with(&inner, true, self.python);
                    let mut sub_parser = Parser {
                        tokens: &toks,
                        pos: 0,
                        depth: self.depth + INTERP_DEPTH_COST,
                        hidden: 0,
                        no_show: self.no_show,
                        loops: 0,
                        methods: Vec::new(),
                        sigs: Vec::new(),
                        raw: false,
                        last_fn_value: false,
                        fn_head: false,
                        loop_head: false,
                        fn_name: None,
                        def_lines: Vec::new(),
                        fn_line: 0,
                        nested: Vec::new(),
                        classes: Vec::new(),
                        python: false,
                        kinds: false,
                        walrus: Vec::new(),
                        kept: Vec::new(),
                        handlers: Vec::new(),
                        plain_words: Vec::new(),
                        examples: Vec::new(),
                        example_fns: Vec::new(),
                        global_names: Vec::new(),
                    };
                    if sub_parser.depth >= MAX_NESTING_DEPTH {
                        return Err(LangError::ParseError {
                            line: expr_line,
                            msg: format!("Nesting too deep (limit is {MAX_NESTING_DEPTH} levels)"),
                        });
                    }
                    let expr = sub_parser.parse_expr()?;
                    if !sub_parser.is_eof() {
                        return Err(LangError::ParseError {
                            line: expr_line,
                            msg: format!(
                                "Unexpected trailing token {:?} in string interpolation",
                                sub_parser.peek_kind()
                            ),
                        });
                    }
                    let expr = if quoted || made_text {
                        Expr::Call {
                            name: if quoted { "repr" } else { "str" }.to_string(),
                            args: vec![expr],
                            line: expr_line,
                        }
                    } else {
                        expr
                    };
                    let expr = match format {
                        Some(format) if self.wider_format(format) => {
                            let spec = self.format_expr(format, expr_line)?;
                            crate::habit_calls::call(
                                crate::pyrt::FMT_FN,
                                vec![expr, spec],
                                expr_line,
                            )
                        }
                        Some(format) => Expr::Call {
                            name: crate::stdlib::FMT_FN.to_string(),
                            args: vec![expr, self.format_expr(format, expr_line)?],
                            line: expr_line,
                        },
                        None => expr,
                    };
                    interp_parts.push(InterpPart::Expr(expr));
                }
            }
        }
        Ok(Expr::StrInterp(interp_parts, line))
    }

    /// Whether a format is one of Python's that `fmt` does not read (`,`, `.1%`, `+d`, `x`,
    /// a date's `%Y`): `pyfmt.rs` writes it, which only the interpreter runs.
    fn wider_format(&self, format: &str) -> bool {
        if format.contains('{') {
            // Put together when the line runs: Python's formats in a program of its rules.
            return self.python;
        }
        crate::stdlib::parse_format(format).is_err()
            && crate::pyfmt::known(format)
            && (self.python || format.contains([',', '%', '+', '#', '_']))
    }

    /// The format of `{value:format}` as an expression: its text, or, when it holds a
    /// `{value}` of its own (`>{width}`), that text read as a string with interpolation.
    fn format_expr(&self, format: &str, line: usize) -> Result<Expr, LangError> {
        if !format.contains('{') {
            return Ok(Expr::StrLit(format.to_string(), line));
        }
        if format.contains(['"', '\\', '\n']) {
            return Err(LangError::ParseError {
                line,
                msg: crate::stdlib::unknown_format(format),
            });
        }
        // In a Python file a string interpolates only with its `f`.
        let prefix = if self.python { "f" } else { "" };
        let toks = lex_inline_expr(&format!("{prefix}\"{format}\""), line, self.python)?;
        let mut sub_parser = Parser {
            tokens: &toks,
            pos: 0,
            depth: self.depth + INTERP_DEPTH_COST,
            hidden: 0,
            no_show: self.no_show,
            loops: 0,
            methods: Vec::new(),
            sigs: Vec::new(),
            raw: false,
            last_fn_value: false,
            fn_head: false,
            loop_head: false,
            fn_name: None,
            def_lines: Vec::new(),
            fn_line: 0,
            nested: Vec::new(),
            classes: Vec::new(),
            python: false,
            kinds: false,
            walrus: Vec::new(),
            kept: Vec::new(),
            handlers: Vec::new(),
            plain_words: Vec::new(),
            examples: Vec::new(),
            example_fns: Vec::new(),
            global_names: Vec::new(),
        };
        if sub_parser.depth >= MAX_NESTING_DEPTH {
            return Err(LangError::ParseError {
                line,
                msg: format!("Nesting too deep (limit is {MAX_NESTING_DEPTH} levels)"),
            });
        }
        let expr = sub_parser.parse_expr()?;
        if !sub_parser.is_eof() {
            return Err(LangError::ParseError {
                line,
                msg: crate::stdlib::unknown_format(format),
            });
        }
        Ok(expr)
    }
}

/// Splits the text between `{` and `}` of an interpolation into the value and its format:
/// the first `:` outside brackets and quotes starts the format (`{price:.2f}`).
fn split_format(src: &str) -> (&str, Option<&str>) {
    let mut depth = 0usize;
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for (at, c) in src.char_indices() {
        if let Some(q) = quote {
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == q {
                quote = None;
            }
            continue;
        }
        match c {
            '"' | '\'' => quote = Some(c),
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth = depth.saturating_sub(1),
            ':' if depth == 0 => return (&src[..at], Some(&src[at + 1..])),
            _ => {}
        }
    }
    (src, None)
}

fn extract_literal_string(parts: &[StrPart], line: usize, ctx: &str) -> Result<String, LangError> {
    if parts.is_empty() {
        return Ok(String::new());
    }
    if parts.len() == 1 {
        if let StrPart::Lit(s) = &parts[0] {
            return Ok(s.clone());
        }
    }
    Err(LangError::ParseError {
        line,
        msg: format!("{ctx} cannot contain `{{...}}` interpolation"),
    })
}

fn parse_capability(name: &str, line: usize) -> Result<CapabilityMask, LangError> {
    match name.to_ascii_uppercase().as_str() {
        "PURE" | "SAF" => Ok(CapabilityMask::PURE),
        "NET" | "AG" | "AĞ" => Ok(CapabilityMask::NET),
        "FS" | "FILESYSTEM" | "DOSYA" | "DOSYASISTEMI" | "DOSYASİSTEMİ" => Ok(CapabilityMask::FS),
        "CLOCK" | "SAAT" => Ok(CapabilityMask::CLOCK),
        "DB" | "VERITABANI" | "VERİTABANI" => Ok(CapabilityMask::DB),
        "ENCLAVE" => Ok(CapabilityMask::ENCLAVE),
        "ACCEL" => Ok(CapabilityMask::ACCEL),
        "QUANTUM" | "KUANTUM" => Ok(CapabilityMask::QUANTUM),
        "MESH" => Ok(CapabilityMask::MESH),
        "TOOLS" | "TOOL" | "ARAÇLAR" | "ARACLAR" | "ARAÇ" | "ARAC" => Ok(CapabilityMask::TOOLS),
        _ => Err(LangError::ParseError {
            line,
            msg: format!("Unknown capability `{name}`"),
        }),
    }
}

/// `true` for an expression that can be read twice with the same result and no effect:
/// names, literals, and fields, elements and arithmetic of those.
fn is_plain_value(expr: &Expr) -> bool {
    match expr {
        Expr::Var(..)
        | Expr::IntLit(..)
        | Expr::FloatLit(..)
        | Expr::BoolLit(..)
        | Expr::StrLit(..)
        | Expr::UnitLit(..) => true,
        Expr::Unary { expr, .. } => is_plain_value(expr),
        Expr::Binary { left, right, .. } => is_plain_value(left) && is_plain_value(right),
        Expr::Index { target, index, .. } => is_plain_value(target) && is_plain_value(index),
        Expr::FieldAccess { target, .. } => is_plain_value(target),
        _ => false,
    }
}

/// `a < f(x) < c`, where `first` is `a < f(x)`: `[lo < mid and mid < c for lo, mid in
/// [[a, f(x)]]][0]`. Each value is worked out once, from left to right, and `c` only if the
/// first comparison holds. Gives `first` back when it is not such a comparison (the third
/// link of a chain whose second one was built here).
fn chain_once(first: Expr, op: BinOp, right: Expr, line: usize) -> Result<Expr, Expr> {
    const LOW: &str = "__pl_low";
    const MID: &str = "__pl_mid";
    let ordered = |op: &BinOp| {
        matches!(
            op,
            BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge | BinOp::Eq | BinOp::Ne
        )
    };
    let (low, first_op, middle) = match first {
        Expr::Binary {
            op,
            left,
            right,
            line: _,
        } if ordered(&op) => (*left, op, *right),
        other => return Err(other),
    };
    let name = |n: &str| Box::new(Expr::Var(n.to_string(), line));
    let compare = |op, left, right| {
        Box::new(Expr::Binary {
            op,
            left,
            right,
            line,
        })
    };
    let item = Expr::Binary {
        op: BinOp::And,
        left: compare(first_op, name(LOW), name(MID)),
        right: compare(op, name(MID), Box::new(right)),
        line,
    };
    let pair = Expr::ListLit(vec![low, middle], line);
    Ok(Expr::Index {
        target: Box::new(Expr::ListComp {
            item: Box::new(item),
            vars: vec![LOW.to_string(), MID.to_string()],
            iter: Box::new(Expr::ListLit(vec![pair], line)),
            cond: None,
            line,
        }),
        index: Box::new(Expr::IntLit(0, line)),
        line,
    })
}

/// One `except` line and its block.
struct Clause {
    err_name: Option<String>,
    kinds: Option<String>,
    body: Vec<Stmt>,
    line: usize,
}

/// A `try` whose handlers name kinds of error (docs/DESIGN_V26.md): one handler that holds
/// the error under a hidden name and runs the first block whose kinds take it; none, and the
/// error goes on.
fn kinds_handler(body: Vec<Stmt>, clauses: Vec<Clause>, line: usize) -> Stmt {
    let hidden = format!("__py_err{line}");
    let held = || Expr::Var(hidden.clone(), line);
    let text = |s: &str| Expr::StrLit(s.to_string(), line);
    let mut chain = vec![Stmt::Raise {
        value: held(),
        line,
    }];
    for c in clauses.into_iter().rev() {
        let mut block = Vec::with_capacity(c.body.len() + 1);
        if let Some(name) = c.err_name {
            block.push(Stmt::Assign {
                name,
                value: Expr::Call {
                    name: "__py_message".into(),
                    args: vec![held(), text("")],
                    line: c.line,
                },
                line: c.line,
            });
        }
        block.extend(c.body);
        let kinds = c.kinds.unwrap_or_default();
        chain = if kinds.is_empty() {
            block
        } else {
            // The answer worked out in one step where the error's text starts with a kind's
            // name; `__py_caught` as written otherwise (docs/DESIGN_V131.md).
            let asked = format!("__py_q{}", c.line);
            let call = |name: &str| Expr::Call {
                name: name.into(),
                args: vec![held(), text(&kinds), text("")],
                line: c.line,
            };
            let is = |n: i64| Expr::Binary {
                left: Box::new(Expr::Var(asked.clone(), c.line)),
                op: crate::ast::BinOp::Eq,
                right: Box::new(Expr::IntLit(n, c.line)),
                line: c.line,
            };
            let set = |n: i64| Stmt::Assign {
                name: asked.clone(),
                value: Expr::IntLit(n, c.line),
                line: c.line,
            };
            vec![
                Stmt::Assign {
                    name: asked.clone(),
                    value: call(crate::pyrt::CATCHQ_FN),
                    line: c.line,
                },
                Stmt::If {
                    cond: is(2),
                    then_body: vec![Stmt::If {
                        cond: call("__py_caught"),
                        then_body: vec![set(1)],
                        else_body: vec![set(0)],
                        line: c.line,
                    }],
                    else_body: Vec::new(),
                    line: c.line,
                },
                Stmt::If {
                    cond: is(1),
                    then_body: block,
                    else_body: chain,
                    line: c.line,
                },
            ]
        };
    }
    Stmt::Try {
        body,
        err_name: Some(hidden),
        handler: chain,
        recover_only: false,
        line,
    }
}

#[cfg(test)]
mod kept_reading_tests {
    use super::{keep_read, parse, take_read};

    fn read(text: &str) -> crate::ast::Program {
        parse(&crate::lexer::lex(text).expect("lexes")).expect("parses")
    }

    #[test]
    fn a_reading_is_taken_once_and_only_for_its_own_text() {
        let text = "x = 1\nprint(x + 1)\n";
        keep_read(text, read(text));
        assert!(take_read("x = 2\nprint(x + 1)\n").is_none());
        keep_read(text, read(text));
        assert!(take_read(text).is_some());
        assert!(take_read(text).is_none());
    }

    #[test]
    fn a_switch_that_changes_the_reading_throws_it_away() {
        let text = "for i in 0..3:\n    print(i)\n";
        keep_read(text, read(text));
        crate::desugar::set_steps_counted(true);
        let taken = take_read(text);
        crate::desugar::set_steps_counted(false);
        assert!(taken.is_none());
    }

    #[test]
    fn a_text_with_contract_lines_is_not_kept() {
        let text = "fn f(x: Int) -> Int:\n    requires x > 0\n    return x\nprint(f(1))\n";
        keep_read(text, read(text));
        assert!(take_read(text).is_none());
    }
}

#[cfg(test)]
mod stack_floor_tests {
    #[test]
    fn a_reading_on_a_thread_nobody_sized_stops_before_its_stack_ends() {
        // 49 brackets keep inside the nesting limit and, in a debug build, need more stack
        // than the 2 MiB thread a host gets without asking.
        let src = format!("x = {}1{}\nprint(x)\n", "(".repeat(49), ")".repeat(49));
        let read = std::thread::Builder::new()
            .stack_size(2 * 1024 * 1024)
            .spawn(move || {
                crate::lexer::lex(&src)
                    .and_then(|t| super::parse(&t))
                    .map(|_| ())
                    .map_err(|e| e.to_string())
            })
            .expect("thread")
            .join()
            .expect("no overflow");
        if let Err(e) = read {
            assert!(e.contains("Nesting too deep"), "{e}");
        }
    }
}
