//! Python's `re` (docs/DESIGN_V34.md): Python's pattern syntax, matched by backtracking over
//! the characters of a text, so that positions are counted as Python counts them.
//!
//! Patterns: literals, `.`, classes (`[a-z]`, `[^,]`, `\d`, `\w`, `\s` and their capitals),
//! `^`, `$`, `\A`, `\Z`, `\b`, `\B`, groups (`(..)`, `(?:..)`, `(?P<name>..)`), back
//! references (`\1`, `(?P=name)`), `|`, `*`, `+`, `?`, `{m}`, `{m,}`, `{m,n}` (each greedy or,
//! with `?` after it, lazy), look-ahead and look-behind (`(?=..)`, `(?!..)`, `(?<=..)`,
//! `(?<!..)`), and the flags `re.I`, `re.M`, `re.S`, `re.X` (also written `(?imsx)` at the
//! start). A pattern is compiled once per run and kept.

use crate::{LangError, Value};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

pub(crate) const IGNORECASE: i64 = 2;
pub(crate) const MULTILINE: i64 = 8;
pub(crate) const DOTALL: i64 = 16;
pub(crate) const VERBOSE: i64 = 64;

/// Steps one match may take before the run stops: a pattern that backtracks without end.
const STEP_LIMIT: u64 = 200_000_000;
/// Instructions one pattern may compile to (counted repetition is written out).
const SIZE_LIMIT: usize = 200_000;

fn err(msg: String) -> LangError {
    LangError::RuntimeError(msg)
}

#[derive(Clone, Debug)]
enum Item {
    Range(char, char),
    Digit(bool),
    Word(bool),
    Space(bool),
}

#[derive(Clone, Debug)]
struct Class {
    items: Vec<Item>,
    negated: bool,
    /// Whether each ASCII character is in the class, worked out once: plain, and with
    /// case ignored.
    ascii: [u64; 2],
    ascii_ic: [u64; 2],
}

#[derive(Clone, Copy, Debug)]
enum Assert {
    LineStart,
    LineEnd,
    TextStart,
    TextEnd,
    Boundary,
    NotBoundary,
}

#[derive(Clone, Debug)]
enum Node {
    Char(char),
    Any,
    Class(Class),
    Assert(Assert),
    Group(Option<usize>, Box<Node>),
    Concat(Vec<Node>),
    Alt(Vec<Node>),
    Repeat {
        node: Box<Node>,
        min: u32,
        max: Option<u32>,
        greedy: bool,
    },
    Backref(usize),
    Look {
        ahead: bool,
        negated: bool,
        node: Box<Node>,
    },
}

#[derive(Clone, Debug)]
enum Inst {
    Char(char),
    Any,
    Class(Box<Class>),
    Assert(Assert),
    Split(usize, usize),
    Jmp(usize),
    Save(usize),
    Backref(usize),
    Mark(usize),
    /// Leaves the loop when its body took nothing since the mark, as Python does: the
    /// empty turn counts, the loop ends.
    Check(usize, usize),
    Look {
        ahead: bool,
        negated: bool,
        prog: usize,
    },
    Match,
}

/// A compiled pattern.
pub(crate) struct Regex {
    progs: Vec<Vec<Inst>>,
    /// Groups, counting the whole match as group 0.
    pub groups: usize,
    pub names: Vec<(String, usize)>,
    flags: i64,
    registers: usize,
    /// `names` as the map a match carries, made once.
    names_value: Value,
    /// What the first character of a match must be, when every match takes one: a search
    /// skips the places where none of these fits.
    first: Option<Vec<Inst>>,
    /// The pattern as steps that never need to go back, when it is one (see [`linear`]).
    linear: Option<Vec<Step>>,
}

/// One character a [`Step`] takes.
#[derive(Clone, Debug)]
enum One {
    Char(char),
    Any,
    Class(Box<Class>),
}

/// A step of a pattern matched in one pass.
#[derive(Clone, Debug)]
enum Step {
    /// `min` to `max` characters `one` takes, as many as there are.
    Run {
        one: One,
        min: u32,
        max: u32,
    },
    /// These characters, in order.
    Text(Box<[char]>),
    Save(usize),
    Assert(Assert),
}

/// Whether no character is taken by both `a` and `b`.
fn disjoint(a: &One, b: &One, dotall: bool) -> bool {
    match (a, b) {
        (One::Char(x), One::Char(y)) => x != y,
        (One::Char(x), One::Class(k)) | (One::Class(k), One::Char(x)) => !k.holds(*x, false),
        (One::Any, One::Char(x)) | (One::Char(x), One::Any) => !dotall && *x == '\n',
        (One::Class(a), One::Class(b)) => {
            (a.ascii_only() || b.ascii_only())
                && a.ascii[0] & b.ascii[0] == 0
                && a.ascii[1] & b.ascii[1] == 0
        }
        _ => false,
    }
}

/// The pattern `node` as steps that never go back, when it is one: characters, classes and
/// greedy loops over one of them, groups and assertions, and every loop followed by what
/// its own character cannot be. Then the first way the steps find is the only one, and a
/// match at a place takes one pass over the text. `None` for any other pattern, and with
/// case ignored.
fn linear(node: &Node, flags: i64) -> Option<Vec<Step>> {
    fn flat(node: &Node, out: &mut Vec<Step>) -> Option<()> {
        let one = |n: &Node| match n {
            Node::Char(c) => Some(One::Char(*c)),
            Node::Any => Some(One::Any),
            Node::Class(k) => Some(One::Class(Box::new(k.clone()))),
            _ => None,
        };
        match node {
            Node::Char(_) | Node::Any | Node::Class(_) => out.push(Step::Run {
                one: one(node)?,
                min: 1,
                max: 1,
            }),
            Node::Assert(a) => out.push(Step::Assert(*a)),
            Node::Group(g, inner) => {
                if let Some(g) = g {
                    out.push(Step::Save(2 * g));
                }
                flat(inner, out)?;
                if let Some(g) = g {
                    out.push(Step::Save(2 * g + 1));
                }
            }
            Node::Concat(items) => {
                for item in items {
                    flat(item, out)?;
                }
            }
            Node::Repeat {
                node,
                min,
                max,
                greedy,
            } => {
                let max = max.unwrap_or(u32::MAX);
                if !*greedy && *min != max {
                    return None;
                }
                out.push(Step::Run {
                    one: one(node)?,
                    min: *min,
                    max,
                });
            }
            _ => return None,
        }
        Some(())
    }
    if flags & IGNORECASE != 0 {
        return None;
    }
    let dotall = flags & DOTALL != 0;
    let mut steps = Vec::new();
    flat(node, &mut steps)?;
    // A loop that can take a different number of characters must be followed by what its
    // character cannot be, up to the first step that has to take one.
    for (i, step) in steps.iter().enumerate() {
        let Step::Run { one, min, max } = step else {
            continue;
        };
        if min == max {
            continue;
        }
        let mut asserted = false;
        let mut ended = true;
        for next in &steps[i + 1..] {
            match next {
                Step::Save(_) | Step::Text(_) => {}
                Step::Assert(_) => asserted = true,
                Step::Run {
                    one: other, min, ..
                } => {
                    if !disjoint(one, other, dotall) {
                        return None;
                    }
                    if *min > 0 {
                        ended = false;
                        break;
                    }
                }
            }
        }
        if ended && asserted {
            return None;
        }
    }
    // Characters one after the other become one step.
    let mut out: Vec<Step> = Vec::with_capacity(steps.len());
    for step in steps {
        if let Step::Run {
            one: One::Char(c),
            min: 1,
            max: 1,
        } = step
        {
            match out.last_mut() {
                Some(Step::Text(t)) => {
                    let mut v = t.to_vec();
                    v.push(c);
                    *t = v.into_boxed_slice();
                }
                _ => out.push(Step::Text(Box::new([c]))),
            }
            continue;
        }
        out.push(step);
    }
    Some(out)
}

/// The steps that can take a match's first character, or `None` when a match can start
/// without taking one (an empty match, an assertion, a back reference).
fn first_steps(prog: &[Inst]) -> Option<Vec<Inst>> {
    let mut seen = vec![false; prog.len()];
    let mut todo = vec![0usize];
    let mut out = Vec::new();
    while let Some(pc) = todo.pop() {
        if pc >= prog.len() || seen[pc] {
            continue;
        }
        seen[pc] = true;
        match &prog[pc] {
            Inst::Char(_) | Inst::Any | Inst::Class(_) => out.push(prog[pc].clone()),
            Inst::Split(a, b) => {
                todo.push(*a);
                todo.push(*b);
            }
            Inst::Jmp(a) => todo.push(*a),
            Inst::Save(_) | Inst::Mark(_) => todo.push(pc + 1),
            _ => return None,
        }
    }
    Some(out)
}

struct Parser<'a> {
    chars: Vec<char>,
    at: usize,
    groups: usize,
    names: Vec<(String, usize)>,
    flags: i64,
    source: &'a str,
}

impl Parser<'_> {
    fn fail<T>(&self, what: &str) -> Result<T, LangError> {
        Err(err(format!(
            "re.error: {what} at position {} in the pattern {:?}",
            self.at, self.source
        )))
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.at).copied()
    }

    fn eat(&mut self, c: char) -> bool {
        if self.peek() == Some(c) {
            self.at += 1;
            true
        } else {
            false
        }
    }

    fn skip_verbose(&mut self) {
        if self.flags & VERBOSE == 0 {
            return;
        }
        while let Some(c) = self.peek() {
            if c.is_whitespace() {
                self.at += 1;
            } else if c == '#' {
                while let Some(c) = self.peek() {
                    self.at += 1;
                    if c == '\n' {
                        break;
                    }
                }
            } else {
                break;
            }
        }
    }

    fn alternation(&mut self) -> Result<Node, LangError> {
        let mut options = vec![self.sequence()?];
        while self.eat('|') {
            options.push(self.sequence()?);
        }
        Ok(if options.len() == 1 {
            options.pop().unwrap_or(Node::Concat(Vec::new()))
        } else {
            Node::Alt(options)
        })
    }

    fn sequence(&mut self) -> Result<Node, LangError> {
        let mut items = Vec::new();
        loop {
            self.skip_verbose();
            match self.peek() {
                None | Some('|') | Some(')') => break,
                _ => {}
            }
            let atom = self.atom()?;
            self.skip_verbose();
            items.push(self.quantified(atom)?);
        }
        Ok(if items.len() == 1 {
            items.pop().unwrap_or(Node::Concat(Vec::new()))
        } else {
            Node::Concat(items)
        })
    }

    fn number(&mut self) -> Option<u32> {
        let start = self.at;
        while matches!(self.peek(), Some(c) if c.is_ascii_digit()) {
            self.at += 1;
        }
        if self.at == start {
            return None;
        }
        self.chars[start..self.at]
            .iter()
            .collect::<String>()
            .parse()
            .ok()
    }

    fn quantified(&mut self, atom: Node) -> Result<Node, LangError> {
        let mut node = atom;
        loop {
            let (min, max) = match self.peek() {
                Some('*') => {
                    self.at += 1;
                    (0, None)
                }
                Some('+') => {
                    self.at += 1;
                    (1, None)
                }
                Some('?') => {
                    self.at += 1;
                    (0, Some(1))
                }
                Some('{') => {
                    let back = self.at;
                    self.at += 1;
                    let low = self.number();
                    let (min, max) = if self.eat(',') {
                        (low.unwrap_or(0), self.number())
                    } else {
                        match low {
                            Some(n) => (n, Some(n)),
                            None => {
                                self.at = back;
                                return Ok(node);
                            }
                        }
                    };
                    if !self.eat('}') {
                        // `{` that is no repetition stands for itself, as in Python.
                        self.at = back;
                        return Ok(node);
                    }
                    if matches!(max, Some(m) if m < min) {
                        return self.fail("min repeat greater than max repeat");
                    }
                    (min, max)
                }
                _ => return Ok(node),
            };
            if matches!(node, Node::Assert(_)) || matches!(node, Node::Repeat { .. }) {
                if matches!(node, Node::Repeat { .. }) {
                    return self.fail("multiple repeat");
                }
                return self.fail("nothing to repeat");
            }
            let greedy = !self.eat('?');
            node = Node::Repeat {
                node: Box::new(node),
                min,
                max,
                greedy,
            };
            // `a*+` is a possessive repeat in new Pythons; here it is an error.
            if matches!(self.peek(), Some('*' | '+' | '?')) {
                return self.fail("multiple repeat");
            }
        }
    }

    fn atom(&mut self) -> Result<Node, LangError> {
        let Some(c) = self.peek() else {
            return self.fail("unexpected end of pattern");
        };
        self.at += 1;
        Ok(match c {
            '.' => Node::Any,
            '^' => Node::Assert(Assert::LineStart),
            '$' => Node::Assert(Assert::LineEnd),
            '[' => Node::Class(self.class()?),
            '(' => self.group()?,
            '\\' => self.escape()?,
            '*' | '+' | '?' => return self.fail("nothing to repeat"),
            c => Node::Char(c),
        })
    }

    fn group(&mut self) -> Result<Node, LangError> {
        if self.eat('?') {
            match self.peek() {
                Some(':') => {
                    self.at += 1;
                    let inner = self.alternation()?;
                    self.close()?;
                    return Ok(Node::Group(None, Box::new(inner)));
                }
                Some('=') | Some('!') => {
                    let negated = self.peek() == Some('!');
                    self.at += 1;
                    let inner = self.alternation()?;
                    self.close()?;
                    return Ok(Node::Look {
                        ahead: true,
                        negated,
                        node: Box::new(inner),
                    });
                }
                Some('<') if matches!(self.chars.get(self.at + 1), Some('=' | '!')) => {
                    let negated = self.chars[self.at + 1] == '!';
                    self.at += 2;
                    let inner = self.alternation()?;
                    self.close()?;
                    return Ok(Node::Look {
                        ahead: false,
                        negated,
                        node: Box::new(inner),
                    });
                }
                Some('P') => {
                    self.at += 1;
                    if self.eat('<') {
                        let name = self.name('>')?;
                        self.groups += 1;
                        let index = self.groups;
                        self.names.push((name, index));
                        let inner = self.alternation()?;
                        self.close()?;
                        return Ok(Node::Group(Some(index), Box::new(inner)));
                    }
                    if self.eat('=') {
                        let name = self.name(')')?;
                        return match self.names.iter().find(|(n, _)| *n == name) {
                            Some((_, i)) => Ok(Node::Backref(*i)),
                            None => self.fail(&format!("unknown group name '{name}'")),
                        };
                    }
                    return self.fail("unknown extension ?P");
                }
                Some('#') => {
                    while let Some(c) = self.peek() {
                        self.at += 1;
                        if c == ')' {
                            return Ok(Node::Concat(Vec::new()));
                        }
                    }
                    return self.fail("missing ), unterminated comment");
                }
                Some(c) if "aiLmsux".contains(c) => {
                    // Flags for the whole pattern, as `(?i)`.
                    while let Some(c) = self.peek() {
                        self.at += 1;
                        match c {
                            'i' => self.flags |= IGNORECASE,
                            'm' => self.flags |= MULTILINE,
                            's' => self.flags |= DOTALL,
                            'x' => self.flags |= VERBOSE,
                            'a' | 'L' | 'u' => {}
                            ')' => return Ok(Node::Concat(Vec::new())),
                            ':' => {
                                let inner = self.alternation()?;
                                self.close()?;
                                return Ok(Node::Group(None, Box::new(inner)));
                            }
                            _ => return self.fail("unknown flag"),
                        }
                    }
                    return self.fail("missing ), unterminated subpattern");
                }
                _ => return self.fail("unknown extension"),
            }
        }
        self.groups += 1;
        let index = self.groups;
        let inner = self.alternation()?;
        self.close()?;
        Ok(Node::Group(Some(index), Box::new(inner)))
    }

    fn close(&mut self) -> Result<(), LangError> {
        if self.eat(')') {
            Ok(())
        } else {
            self.fail("missing ), unterminated subpattern")
        }
    }

    fn name(&mut self, end: char) -> Result<String, LangError> {
        let mut name = String::new();
        while let Some(c) = self.peek() {
            self.at += 1;
            if c == end {
                if name.is_empty() {
                    return self.fail("missing group name");
                }
                return Ok(name);
            }
            name.push(c);
        }
        self.fail("missing group name end")
    }

    /// The character an escape stands for, when it stands for one.
    fn plain_escape(&mut self, c: char) -> Result<Option<char>, LangError> {
        Ok(Some(match c {
            'n' => '\n',
            't' => '\t',
            'r' => '\r',
            'f' => '\x0c',
            'v' => '\x0b',
            'a' => '\x07',
            '0' => '\0',
            'x' | 'u' | 'U' => {
                let len = match c {
                    'x' => 2,
                    'u' => 4,
                    _ => 8,
                };
                let digits: String = self.chars.iter().skip(self.at).take(len).collect();
                if digits.len() != len {
                    return self.fail(&format!("incomplete escape \\{c}"));
                }
                self.at += len;
                match u32::from_str_radix(&digits, 16)
                    .ok()
                    .and_then(char::from_u32)
                {
                    Some(c) => c,
                    None => return self.fail("bad escape"),
                }
            }
            c if c.is_ascii_alphanumeric() => return Ok(None),
            c => c,
        }))
    }

    fn escape(&mut self) -> Result<Node, LangError> {
        let Some(c) = self.peek() else {
            return self.fail("bad escape (end of pattern)");
        };
        self.at += 1;
        Ok(match c {
            'd' | 'D' => Node::Class(Class::new(vec![Item::Digit(false)], c == 'D')),
            'w' | 'W' => Node::Class(Class::new(vec![Item::Word(false)], c == 'W')),
            's' | 'S' => Node::Class(Class::new(vec![Item::Space(false)], c == 'S')),
            'b' => Node::Assert(Assert::Boundary),
            'B' => Node::Assert(Assert::NotBoundary),
            'A' => Node::Assert(Assert::TextStart),
            'Z' => Node::Assert(Assert::TextEnd),
            '1'..='9' => {
                let mut n = c.to_digit(10).unwrap_or(0) as usize;
                if let Some(d) = self.peek().and_then(|d| d.to_digit(10)) {
                    if n * 10 + d as usize <= self.groups {
                        n = n * 10 + d as usize;
                        self.at += 1;
                    }
                }
                if n > self.groups {
                    return self.fail(&format!("invalid group reference {n}"));
                }
                Node::Backref(n)
            }
            c => match self.plain_escape(c)? {
                Some(c) => Node::Char(c),
                None => return self.fail(&format!("bad escape \\{c}")),
            },
        })
    }

    fn class(&mut self) -> Result<Class, LangError> {
        let negated = self.eat('^');
        let mut items = Vec::new();
        let mut first = true;
        loop {
            let Some(c) = self.peek() else {
                return self.fail("unterminated character set");
            };
            self.at += 1;
            if c == ']' && !first {
                break;
            }
            first = false;
            let low = if c == '\\' {
                let Some(e) = self.peek() else {
                    return self.fail("bad escape (end of pattern)");
                };
                self.at += 1;
                match e {
                    'd' | 'D' => {
                        items.push(Item::Digit(e == 'D'));
                        continue;
                    }
                    'w' | 'W' => {
                        items.push(Item::Word(e == 'W'));
                        continue;
                    }
                    's' | 'S' => {
                        items.push(Item::Space(e == 'S'));
                        continue;
                    }
                    'b' => '\x08',
                    e => match self.plain_escape(e)? {
                        Some(c) => c,
                        None => return self.fail(&format!("bad escape \\{e}")),
                    },
                }
            } else {
                c
            };
            if self.peek() == Some('-') && !matches!(self.chars.get(self.at + 1), Some(']') | None)
            {
                self.at += 1;
                let mut high = self.chars[self.at];
                self.at += 1;
                if high == '\\' {
                    let e = self.peek().unwrap_or('\\');
                    self.at += 1;
                    high = match self.plain_escape(e)? {
                        Some(c) => c,
                        None => return self.fail("bad character range"),
                    };
                }
                if high < low {
                    return self.fail(&format!("bad character range {low}-{high}"));
                }
                items.push(Item::Range(low, high));
            } else {
                items.push(Item::Range(low, low));
            }
        }
        Ok(Class::new(items, negated))
    }
}

fn can_be_empty(node: &Node) -> bool {
    match node {
        Node::Char(_) | Node::Any | Node::Class(_) => false,
        Node::Assert(_) | Node::Look { .. } | Node::Backref(_) => true,
        Node::Group(_, n) => can_be_empty(n),
        Node::Concat(items) => items.iter().all(can_be_empty),
        Node::Alt(items) => items.iter().any(can_be_empty),
        Node::Repeat { node, min, .. } => *min == 0 || can_be_empty(node),
    }
}

struct Compiler {
    progs: Vec<Vec<Inst>>,
    registers: usize,
}

impl Compiler {
    fn emit(&mut self, prog: usize, inst: Inst) -> Result<usize, LangError> {
        let p = &mut self.progs[prog];
        if p.len() >= SIZE_LIMIT {
            return Err(err("re.error: the pattern is too large".to_string()));
        }
        p.push(inst);
        Ok(p.len() - 1)
    }

    fn here(&self, prog: usize) -> usize {
        self.progs[prog].len()
    }

    fn patch(&mut self, prog: usize, at: usize, inst: Inst) {
        self.progs[prog][at] = inst;
    }

    fn node(&mut self, prog: usize, node: &Node) -> Result<(), LangError> {
        match node {
            Node::Char(c) => {
                self.emit(prog, Inst::Char(*c))?;
            }
            Node::Any => {
                self.emit(prog, Inst::Any)?;
            }
            Node::Class(c) => {
                self.emit(prog, Inst::Class(Box::new(c.clone())))?;
            }
            Node::Assert(a) => {
                self.emit(prog, Inst::Assert(*a))?;
            }
            Node::Backref(g) => {
                self.emit(prog, Inst::Backref(*g))?;
            }
            Node::Group(index, inner) => {
                if let Some(i) = index {
                    self.emit(prog, Inst::Save(2 * i))?;
                }
                self.node(prog, inner)?;
                if let Some(i) = index {
                    self.emit(prog, Inst::Save(2 * i + 1))?;
                }
            }
            Node::Concat(items) => {
                for n in items {
                    self.node(prog, n)?;
                }
            }
            Node::Alt(options) => {
                let mut ends = Vec::new();
                for (k, option) in options.iter().enumerate() {
                    if k + 1 < options.len() {
                        let split = self.emit(prog, Inst::Split(0, 0))?;
                        self.node(prog, option)?;
                        ends.push(self.emit(prog, Inst::Jmp(0))?);
                        let next = self.here(prog);
                        self.patch(prog, split, Inst::Split(split + 1, next));
                    } else {
                        self.node(prog, option)?;
                    }
                }
                let end = self.here(prog);
                for j in ends {
                    self.patch(prog, j, Inst::Jmp(end));
                }
            }
            Node::Repeat {
                node,
                min,
                max,
                greedy,
            } => {
                for _ in 0..*min {
                    self.node(prog, node)?;
                }
                let empty = can_be_empty(node);
                match max {
                    None => {
                        let top = self.emit(prog, Inst::Split(0, 0))?;
                        let register = self.registers;
                        if empty {
                            self.registers += 1;
                            self.emit(prog, Inst::Mark(register))?;
                        }
                        self.node(prog, node)?;
                        let check = if empty {
                            Some(self.emit(prog, Inst::Check(register, 0))?)
                        } else {
                            None
                        };
                        self.emit(prog, Inst::Jmp(top))?;
                        let out = self.here(prog);
                        if let Some(at) = check {
                            self.patch(prog, at, Inst::Check(register, out));
                        }
                        self.patch(
                            prog,
                            top,
                            if *greedy {
                                Inst::Split(top + 1, out)
                            } else {
                                Inst::Split(out, top + 1)
                            },
                        );
                    }
                    Some(max) => {
                        let mut skips = Vec::new();
                        for _ in *min..*max {
                            skips.push(self.emit(prog, Inst::Split(0, 0))?);
                            self.node(prog, node)?;
                        }
                        let out = self.here(prog);
                        for s in skips {
                            self.patch(
                                prog,
                                s,
                                if *greedy {
                                    Inst::Split(s + 1, out)
                                } else {
                                    Inst::Split(out, s + 1)
                                },
                            );
                        }
                    }
                }
            }
            Node::Look {
                ahead,
                negated,
                node,
            } => {
                self.progs.push(Vec::new());
                let sub = self.progs.len() - 1;
                self.node(sub, node)?;
                self.emit(sub, Inst::Match)?;
                self.emit(
                    prog,
                    Inst::Look {
                        ahead: *ahead,
                        negated: *negated,
                        prog: sub,
                    },
                )?;
            }
        }
        Ok(())
    }
}

impl Regex {
    pub(crate) fn new(source: &str, flags: i64) -> Result<Regex, LangError> {
        let mut p = Parser {
            chars: source.chars().collect(),
            at: 0,
            groups: 0,
            names: Vec::new(),
            flags,
            source,
        };
        let node = p.alternation()?;
        if p.at < p.chars.len() {
            return p.fail("unbalanced parenthesis");
        }
        let mut c = Compiler {
            progs: vec![Vec::new()],
            registers: 0,
        };
        c.node(0, &node)?;
        c.emit(0, Inst::Match)?;
        let first = first_steps(&c.progs[0]);
        let linear = linear(&node, p.flags);
        let mut names_map = crate::Dict::new();
        for (n, i) in &p.names {
            names_map.insert(n.as_str(), Value::Int(*i as i64));
        }
        Ok(Regex {
            progs: c.progs,
            groups: p.groups + 1,
            names_value: Value::map(names_map),
            names: p.names,
            flags: p.flags,
            registers: c.registers,
            first,
            linear,
        })
    }
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn fold(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

impl Class {
    fn new(items: Vec<Item>, negated: bool) -> Class {
        let mut class = Class {
            items,
            negated,
            ascii: [0; 2],
            ascii_ic: [0; 2],
        };
        for b in 0u8..128 {
            let c = char::from(b);
            if class.holds_slow(c, false) {
                class.ascii[usize::from(b >> 6)] |= 1 << (b & 63);
            }
            if class.holds_slow(c, true) {
                class.ascii_ic[usize::from(b >> 6)] |= 1 << (b & 63);
            }
        }
        class
    }

    #[inline]
    fn holds(&self, c: char, ignore_case: bool) -> bool {
        let n = c as u32;
        if n < 128 {
            let bits = if ignore_case {
                &self.ascii_ic
            } else {
                &self.ascii
            };
            return bits[(n >> 6) as usize] & (1 << (n & 63)) != 0;
        }
        self.holds_slow(c, ignore_case)
    }

    /// Whether every character the class takes is ASCII.
    fn ascii_only(&self) -> bool {
        !self.negated
            && self.items.iter().all(|item| match item {
                Item::Range(_, b) => (*b as u32) < 128,
                Item::Digit(neg) => !neg,
                _ => false,
            })
    }

    fn holds_slow(&self, c: char, ignore_case: bool) -> bool {
        let one = |c: char| {
            self.items.iter().any(|item| match item {
                Item::Range(a, b) => *a <= c && c <= *b,
                Item::Digit(neg) => c.is_ascii_digit() != *neg,
                Item::Word(neg) => is_word(c) != *neg,
                Item::Space(neg) => c.is_whitespace() != *neg,
            })
        };
        let found = one(c)
            || (ignore_case
                && (one(fold(c)) || c.to_uppercase().next().is_some_and(|u| u != c && one(u))));
        found != self.negated
    }
}

enum Frame {
    Branch(usize, usize),
    Save(usize, Option<usize>),
    Register(usize, usize),
    /// The branches a greedy loop over one character left, `Branch(pc, s)` for every `s`
    /// from the first to the second place, the last one on top.
    Run(usize, usize, usize),
}

/// Whether one-character instruction `inst` takes `c`.
#[inline(always)]
fn single(inst: &Inst, c: char, ignore_case: bool, dotall: bool) -> bool {
    match inst {
        Inst::Char(x) => c == *x || (ignore_case && fold(c) == fold(*x)),
        Inst::Any => dotall || c != '\n',
        Inst::Class(class) => class.holds(c, ignore_case),
        _ => false,
    }
}

/// One search's state: the text and the places of the groups.
pub(crate) struct Run<'a> {
    re: &'a Regex,
    text: &'a [char],
    pub caps: Vec<Option<usize>>,
    registers: Vec<usize>,
    steps: u64,
    /// The backtracking stack, kept between searches.
    spare: Vec<Frame>,
}

thread_local! {
    /// The backtracking stack of the last search that ended, kept for the next one, so a
    /// search does not grow a stack of its own from nothing.
    static SPARE: std::cell::Cell<Vec<Frame>> = const { std::cell::Cell::new(Vec::new()) };
    /// The group places and registers of the last search, kept the same way.
    static SPARE_CAPS: std::cell::Cell<(Vec<Option<usize>>, Vec<usize>)> =
        const { std::cell::Cell::new((Vec::new(), Vec::new())) };
}

impl Drop for Run<'_> {
    fn drop(&mut self) {
        let mut spare = std::mem::take(&mut self.spare);
        if spare.capacity() <= 1 << 16 {
            spare.clear();
            SPARE.with(|s| s.set(spare));
        }
        let caps = std::mem::take(&mut self.caps);
        let registers = std::mem::take(&mut self.registers);
        if caps.capacity() <= 1 << 12 && registers.capacity() <= 1 << 12 {
            SPARE_CAPS.with(|s| s.set((caps, registers)));
        }
    }
}

impl<'a> Run<'a> {
    pub(crate) fn new(re: &'a Regex, text: &'a [char]) -> Run<'a> {
        let (mut caps, mut registers) = SPARE_CAPS.with(|s| s.take());
        caps.clear();
        caps.resize(2 * re.groups, None);
        registers.clear();
        registers.resize(re.registers, usize::MAX);
        Run {
            re,
            text,
            caps,
            registers,
            steps: 0,
            spare: SPARE.with(|s| s.take()),
        }
    }

    fn assert(&self, a: Assert, sp: usize) -> bool {
        let t = self.text;
        let multi = self.re.flags & MULTILINE != 0;
        match a {
            Assert::LineStart => sp == 0 || (multi && t[sp - 1] == '\n'),
            Assert::LineEnd => {
                sp == t.len() || (sp + 1 == t.len() && t[sp] == '\n') || (multi && t[sp] == '\n')
            }
            Assert::TextStart => sp == 0,
            Assert::TextEnd => sp == t.len(),
            Assert::Boundary | Assert::NotBoundary => {
                let before = sp > 0 && is_word(t[sp - 1]);
                let after = sp < t.len() && is_word(t[sp]);
                (before != after) == matches!(a, Assert::Boundary)
            }
        }
    }

    /// [`Run::exec`] for a pattern that never goes back: its steps in one pass.
    #[inline(never)]
    fn one_pass(
        &mut self,
        steps: &[Step],
        start: usize,
        end: Option<usize>,
        nonempty: bool,
    ) -> Option<usize> {
        let text = self.text;
        let dotall = self.re.flags & DOTALL != 0;
        let mut sp = start;
        for step in steps {
            match step {
                Step::Run { one, min, max } => {
                    let room = text.len() - sp;
                    let most = (*max as usize).min(room);
                    let here = &text[sp..sp + most];
                    // The loop for each kind of character apart, so none asks which it is.
                    let k = match one {
                        One::Char(x) => here.iter().position(|c| c != x),
                        One::Any if dotall => None,
                        One::Any => here.iter().position(|c| *c == '\n'),
                        One::Class(class) => {
                            let bits = class.ascii;
                            here.iter().position(|&c| {
                                let n = c as u32;
                                if n < 128 {
                                    bits[(n >> 6) as usize] & (1 << (n & 63)) == 0
                                } else {
                                    !class.holds_slow(c, false)
                                }
                            })
                        }
                    }
                    .unwrap_or(most);
                    if k < *min as usize {
                        return None;
                    }
                    sp += k;
                }
                Step::Text(t) => {
                    if text.get(sp..sp + t.len()) != Some(&t[..]) {
                        return None;
                    }
                    sp += t.len();
                }
                Step::Save(slot) => self.caps[*slot] = Some(sp),
                Step::Assert(a) => {
                    if !self.assert(*a, sp) {
                        return None;
                    }
                }
            }
        }
        if end.is_some_and(|e| e != sp) || (nonempty && sp == start) {
            return None;
        }
        Some(sp)
    }

    /// Runs program `prog` from `start`: the end of the match, if any. `end` asks for a
    /// match that ends there; `nonempty` for one that is not empty.
    fn exec(
        &mut self,
        prog: usize,
        start: usize,
        end: Option<usize>,
        nonempty: bool,
    ) -> Result<Option<usize>, LangError> {
        let re = self.re;
        if prog == 0 {
            if let Some(steps) = &re.linear {
                return Ok(self.one_pass(steps, start, end, nonempty));
            }
        }
        let insts = &re.progs[prog];
        let text = self.text;
        let ignore_case = re.flags & IGNORECASE != 0;
        let dotall = re.flags & DOTALL != 0;
        let mut stack: Vec<Frame> = std::mem::take(&mut self.spare);
        stack.clear();
        let (mut pc, mut sp) = (0usize, start);
        loop {
            self.steps += 1;
            if self.steps > STEP_LIMIT {
                return Err(err(
                    "re: the pattern backtracks too long on this text".to_string()
                ));
            }
            let ok = match &insts[pc] {
                Inst::Char(c) => {
                    let hit = sp < text.len()
                        && (text[sp] == *c || (ignore_case && fold(text[sp]) == fold(*c)));
                    if hit {
                        sp += 1;
                        pc += 1;
                    }
                    hit
                }
                Inst::Any => {
                    let hit = sp < text.len() && (dotall || text[sp] != '\n');
                    if hit {
                        sp += 1;
                        pc += 1;
                    }
                    hit
                }
                Inst::Class(class) => {
                    let hit = sp < text.len() && class.holds(text[sp], ignore_case);
                    if hit {
                        sp += 1;
                        pc += 1;
                    }
                    hit
                }
                Inst::Assert(a) => {
                    let hit = self.assert(*a, sp);
                    pc += 1;
                    hit
                }
                // A greedy loop over one character, `x*`: the characters it takes are read in one
                // go, with the steps the loop would count and one frame for every branch it
                // would leave.
                Inst::Split(a, b)
                    if *a == pc + 1
                        && *b == pc + 3
                        && matches!(insts.get(pc + 2), Some(Inst::Jmp(t)) if *t == pc)
                        && matches!(insts[pc + 1], Inst::Char(_) | Inst::Any | Inst::Class(_)) =>
                {
                    let one = &insts[pc + 1];
                    let mut k = 0;
                    while sp + k < text.len() && single(one, text[sp + k], ignore_case, dotall) {
                        k += 1;
                    }
                    self.steps += 3 * k as u64 + 1;
                    if self.steps > STEP_LIMIT {
                        return Err(err(
                            "re: the pattern backtracks too long on this text".to_string()
                        ));
                    }
                    if k > 0 {
                        stack.push(Frame::Run(*b, sp, sp + k - 1));
                    }
                    pc = *b;
                    sp += k;
                    true
                }
                Inst::Split(a, b) => {
                    stack.push(Frame::Branch(*b, sp));
                    pc = *a;
                    true
                }
                Inst::Jmp(a) => {
                    pc = *a;
                    true
                }
                Inst::Save(slot) => {
                    stack.push(Frame::Save(*slot, self.caps[*slot]));
                    self.caps[*slot] = Some(sp);
                    pc += 1;
                    true
                }
                Inst::Mark(r) => {
                    stack.push(Frame::Register(*r, self.registers[*r]));
                    self.registers[*r] = sp;
                    pc += 1;
                    true
                }
                Inst::Check(r, out) => {
                    pc = if self.registers[*r] == sp {
                        *out
                    } else {
                        pc + 1
                    };
                    true
                }
                Inst::Backref(g) => match (self.caps[2 * g], self.caps[2 * g + 1]) {
                    (Some(a), Some(b)) if b >= a => {
                        let len = b - a;
                        let hit = sp + len <= text.len()
                            && (0..len).all(|k| {
                                let (x, y) = (text[a + k], text[sp + k]);
                                x == y || (ignore_case && fold(x) == fold(y))
                            });
                        if hit {
                            sp += len;
                            pc += 1;
                        }
                        hit
                    }
                    _ => false,
                },
                Inst::Look {
                    ahead,
                    negated,
                    prog,
                } => {
                    let (ahead, negated, sub) = (*ahead, *negated, *prog);
                    let saved = self.caps.clone();
                    let found = if ahead {
                        self.exec(sub, sp, None, false)?.is_some()
                    } else {
                        let mut found = false;
                        for from in (0..=sp).rev() {
                            if self.exec(sub, from, Some(sp), false)?.is_some() {
                                found = true;
                                break;
                            }
                        }
                        found
                    };
                    if negated || !found {
                        self.caps = saved;
                    }
                    pc += 1;
                    found != negated
                }
                Inst::Match => {
                    let fits = end.is_none_or(|e| e == sp) && !(nonempty && sp == start);
                    if fits {
                        stack.clear();
                        self.spare = stack;
                        return Ok(Some(sp));
                    }
                    false
                }
            };
            if ok {
                continue;
            }
            loop {
                match stack.pop() {
                    None => {
                        self.spare = stack;
                        return Ok(None);
                    }
                    Some(Frame::Branch(p, s)) => {
                        pc = p;
                        sp = s;
                        break;
                    }
                    Some(Frame::Run(p, lo, hi)) => {
                        if hi > lo {
                            stack.push(Frame::Run(p, lo, hi - 1));
                        }
                        pc = p;
                        sp = hi;
                        break;
                    }
                    Some(Frame::Save(slot, old)) => self.caps[slot] = old,
                    Some(Frame::Register(r, old)) => self.registers[r] = old,
                }
            }
        }
    }

    /// The first match at `from` or after (`anchored`: only at `from`). `nonempty` asks that
    /// a match at `from` itself be longer than nothing, as after an empty match.
    pub(crate) fn find(
        &mut self,
        from: usize,
        anchored: bool,
        whole: bool,
        nonempty: bool,
    ) -> Result<bool, LangError> {
        let last = if anchored { from } else { self.text.len() };
        let ignore_case = self.re.flags & IGNORECASE != 0;
        let dotall = self.re.flags & DOTALL != 0;
        for start in from..=last {
            if let Some(first) = &self.re.first {
                let fits = self.text.get(start).is_some_and(|&c| {
                    first.iter().any(|step| match step {
                        Inst::Char(x) => c == *x || (ignore_case && fold(c) == fold(*x)),
                        Inst::Any => dotall || c != '\n',
                        Inst::Class(class) => class.holds(c, ignore_case),
                        _ => true,
                    })
                });
                if !fits {
                    continue;
                }
            }
            // A group set inside a look-ahead is not taken back by the try that fails later.
            self.caps.iter_mut().for_each(|c| *c = None);
            let end = whole.then_some(self.text.len());
            if let Some(stop) = self.exec(0, start, end, nonempty && start == from)? {
                self.caps[0] = Some(start);
                self.caps[1] = Some(stop);
                return Ok(true);
            }
        }
        Ok(false)
    }
}

thread_local! {
    static CACHE: RefCell<HashMap<(String, i64), Rc<Regex>>> = RefCell::new(HashMap::new());
    /// The patterns used last, found again without building a key (a loop asks for the same
    /// few patterns over and over).
    static RECENT: RefCell<Vec<(crate::Text, i64, Rc<Regex>)>> = const { RefCell::new(Vec::new()) };
    /// A buffer for the characters of the text being searched, kept between searches.
    static CHARS: RefCell<Vec<char>> = const { RefCell::new(Vec::new()) };
}

/// Runs `f` on the characters of `s`, in a buffer kept between calls.
fn with_chars<T>(s: &str, f: impl FnOnce(&[char]) -> T) -> T {
    let mut buf = CHARS.with(|b| std::mem::take(&mut *b.borrow_mut()));
    buf.clear();
    if s.is_ascii() {
        buf.extend(s.bytes().map(char::from));
    } else {
        buf.extend(s.chars());
    }
    let out = f(&buf);
    CHARS.with(|b| {
        let mut b = b.borrow_mut();
        if buf.capacity() >= b.capacity() && buf.capacity() <= 1 << 20 {
            *b = buf;
        }
    });
    out
}

/// The text a search runs on.
fn text_ref<'a>(v: &'a Value, what: &str) -> Result<&'a crate::Text, LangError> {
    match v {
        Value::Str(s) => Ok(s),
        other => Err(err(format!(
            "re: {what} must be a text, found {}",
            crate::stdlib::type_name(other)
        ))),
    }
}

/// The compiled pattern a value stands for: a text, or what `re.compile` gave.
pub(crate) fn pattern(value: &Value, flags: &Value) -> Result<Rc<Regex>, LangError> {
    let mut flags = match flags {
        Value::Int(f) => *f,
        Value::Unit => 0,
        Value::Bool(b) => i64::from(*b),
        other => {
            return Err(err(format!(
                "re: flags must be an Int, found {}",
                crate::stdlib::type_name(other)
            )))
        }
    };
    let source: &crate::Text = match value {
        Value::Str(s) => s,
        Value::Map(m) => match (m.get(COMPILED), m.get("flags")) {
            (Some(Value::Str(s)), Some(Value::Int(f))) => {
                flags |= *f;
                s
            }
            _ => {
                return Err(err(
                    "re: a pattern is a text or what re.compile gives".to_string()
                ))
            }
        },
        other => {
            return Err(err(format!(
                "re: a pattern is a text, found {}",
                crate::stdlib::type_name(other)
            )))
        }
    };
    let recent = RECENT.with(|r| {
        r.borrow()
            .iter()
            .find(|(s, f, _)| *f == flags && s.as_str() == source.as_str())
            .map(|(_, _, re)| re.clone())
    });
    if let Some(re) = recent {
        return Ok(re);
    }
    let re = CACHE.with(|cache| {
        let key = (source.to_string(), flags);
        if let Some(re) = cache.borrow().get(&key) {
            return Ok(re.clone());
        }
        let re = Rc::new(Regex::new(&key.0, flags)?);
        let mut cache = cache.borrow_mut();
        if cache.len() > 512 {
            cache.clear();
        }
        cache.insert(key, re.clone());
        Ok::<_, LangError>(re)
    })?;
    RECENT.with(|r| {
        let mut r = r.borrow_mut();
        if r.len() >= 8 {
            r.remove(0);
        }
        r.push((source.clone(), flags, re.clone()));
    });
    Ok(re)
}

/// The key of the map `re.compile` gives that holds the pattern.
pub(crate) const COMPILED: &str = "pattern";
/// The key of a match's map that marks it as a match.
const MATCH_MARK: &str = "__re_match__";

fn text_of(v: &Value, what: &str) -> Result<String, LangError> {
    match v {
        Value::Str(s) => Ok(s.to_string()),
        other => Err(err(format!(
            "re: {what} must be a text, found {}",
            crate::stdlib::type_name(other)
        ))),
    }
}

fn int_of(v: &Value) -> i64 {
    match v {
        Value::Int(n) => *n,
        _ => 0,
    }
}

/// A list, and by Python's rules a tuple.
fn tuple(items: Vec<Value>) -> Value {
    Value::List(crate::value::List::new(items).into_tuple(crate::dict::python_rules_running()))
}

fn slice(text: &[char], a: usize, b: usize) -> Value {
    Value::Str(crate::Text::from(text[a..b].iter().collect::<String>()))
}

/// A match as a map: the text, the place of each group and the names of the groups.
fn match_value(re: &Regex, whole: &crate::Text, caps: &[Option<usize>]) -> Value {
    if let Some(m) = MATCHES.with(|kept| reuse_match(&mut kept.borrow_mut(), re, whole, caps)) {
        return m;
    }
    let m = new_match(re, whole, caps);
    if let Value::Map(d) = &m {
        MATCHES.with(|kept| {
            let mut kept = kept.borrow_mut();
            kept.rotate_left(1);
            kept[1] = Some(d.clone());
        });
    }
    m
}

thread_local! {
    /// The last two matches made. One no name holds any more is filled with the next match
    /// in place: a loop that matches line after line makes no new map for each (the match
    /// of the turn before is still held while the next is made, so two are kept).
    static MATCHES: RefCell<[Option<std::sync::Arc<crate::Dict>>; 2]> =
        const { RefCell::new([None, None]) };
}

/// A kept match that nothing else holds, filled with this match; `None` when there is none.
fn reuse_match(
    kept: &mut [Option<std::sync::Arc<crate::Dict>>; 2],
    re: &Regex,
    whole: &crate::Text,
    caps: &[Option<usize>],
) -> Option<Value> {
    for slot in kept.iter_mut() {
        let Some(arc) = slot else { continue };
        let Some(d) = std::sync::Arc::get_mut(arc) else {
            continue;
        };
        // Only a map still laid out as `new_match` made it (a program may have changed it).
        let laid_out = d.len() == 4
            && [MATCH_MARK, "string", "spans", "names"]
                .iter()
                .enumerate()
                .all(|(i, key)| d.kept_entry(i).is_some_and(|(k, _)| k.as_str() == *key));
        if !laid_out {
            continue;
        }
        *d.value_at_mut(0)? = Value::Bool(true);
        *d.value_at_mut(1)? = Value::Str(whole.clone());
        let spans = d.value_at_mut(2)?;
        match spans {
            Value::List(l) if matches!(l.items(), crate::list::Items::Int(_)) => {
                if let crate::list::Items::Int(v) = l.items_mut() {
                    v.clear();
                    fill_spans(v, re, caps);
                }
            }
            _ => {
                let mut v = Vec::with_capacity(2 * re.groups);
                fill_spans(&mut v, re, caps);
                *spans = Value::List(crate::value::List::of_ints(v));
            }
        }
        *d.value_at_mut(3)? = re.names_value.clone();
        return Some(Value::Map(arc.clone()));
    }
    None
}

/// The start and end of each group, one after the other; -1 for a group that took no part.
fn fill_spans(spans: &mut Vec<i64>, re: &Regex, caps: &[Option<usize>]) {
    let caps = &caps[..2 * re.groups];
    spans.extend(
        caps.chunks_exact(2)
            .flat_map(|pair| match (pair[0], pair[1]) {
                (Some(a), Some(b)) => [a as i64, b as i64],
                _ => [-1, -1],
            }),
    );
}

/// A match as a new map.
fn new_match(re: &Regex, whole: &crate::Text, caps: &[Option<usize>]) -> Value {
    // The start and end of each group, one after the other; -1 for a group that took no part.
    let mut spans = Vec::with_capacity(2 * re.groups);
    for g in 0..re.groups {
        match (caps[2 * g], caps[2 * g + 1]) {
            (Some(a), Some(b)) => {
                spans.push(a as i64);
                spans.push(b as i64);
            }
            _ => {
                spans.push(-1);
                spans.push(-1);
            }
        }
    }
    // Four different keys, in the order a program that shows the map sees them.
    Value::map(crate::Dict::from_unique(
        vec![
            (crate::Text::from(MATCH_MARK), Value::Bool(true)),
            (crate::Text::from("string"), Value::Str(whole.clone())),
            (
                crate::Text::from("spans"),
                Value::List(crate::value::List::of_ints(spans)),
            ),
            (crate::Text::from("names"), re.names_value.clone()),
        ],
        false,
    ))
}

/// Every match in order, as Python's `finditer` finds them: after an empty match the next
/// must not be empty at the same place.
fn each_match(
    re: &Regex,
    text: &[char],
    limit: usize,
    mut found: impl FnMut(&[Option<usize>]) -> Result<(), LangError>,
) -> Result<(), LangError> {
    let mut run = Run::new(re, text);
    let mut pos = 0;
    let mut nonempty = false;
    let mut count = 0;
    while pos <= text.len() && (limit == 0 || count < limit) {
        if !run.find(pos, false, false, nonempty)? {
            break;
        }
        let (a, b) = (run.caps[0].unwrap_or(0), run.caps[1].unwrap_or(0));
        found(&run.caps)?;
        count += 1;
        nonempty = a == b;
        pos = b;
    }
    Ok(())
}

fn group_text(text: &[char], caps: &[Option<usize>], g: usize) -> Value {
    match (caps[2 * g], caps[2 * g + 1]) {
        (Some(a), Some(b)) => slice(text, a, b),
        _ => Value::Unit,
    }
}

/// `re.search`, `re.match`, `re.fullmatch` (`mode` 0, 1, 2): the match or `None`.
pub(crate) fn find(p: &Value, s: &Value, flags: &Value, mode: &Value) -> Result<Value, LangError> {
    let re = pattern(p, flags)?;
    let whole = text_ref(s, "the text")?;
    let mode = int_of(mode);
    with_chars(whole.as_str(), |text| {
        let mut run = Run::new(&re, text);
        Ok(if run.find(0, mode != 0, mode == 2, false)? {
            match_value(&re, whole, &run.caps)
        } else {
            Value::Unit
        })
    })
}

/// `re.findall`: the whole matches, or the one group, or lists of the groups.
pub(crate) fn findall(p: &Value, s: &Value, flags: &Value) -> Result<Value, LangError> {
    let re = pattern(p, flags)?;
    let whole = text_ref(s, "the text")?;
    let mut out = Vec::new();
    with_chars(whole.as_str(), |text| {
        each_match(&re, text, 0, |caps| {
            let empty = || Value::Str(crate::Text::from(""));
            out.push(match re.groups {
                1 => group_text(text, caps, 0),
                2 => match group_text(text, caps, 1) {
                    Value::Unit => empty(),
                    v => v,
                },
                n => tuple(
                    (1..n)
                        .map(|g| match group_text(text, caps, g) {
                            Value::Unit => empty(),
                            v => v,
                        })
                        .collect(),
                ),
            });
            Ok(())
        })
    })?;
    Ok(Value::list(out))
}

/// `re.finditer`: the matches, at most `limit` (0: all).
pub(crate) fn finditer(
    p: &Value,
    s: &Value,
    flags: &Value,
    limit: &Value,
) -> Result<Value, LangError> {
    let re = pattern(p, flags)?;
    let whole = text_ref(s, "the text")?;
    let mut out = Vec::new();
    let limit = usize::try_from(int_of(limit)).unwrap_or(0);
    with_chars(whole.as_str(), |text| {
        each_match(&re, text, limit, |caps| {
            out.push(match_value(&re, whole, caps));
            Ok(())
        })
    })?;
    Ok(Value::list(out))
}

/// What `repl` gives for one match: `\1`, `\g<1>`, `\g<name>` and the plain escapes.
fn expand(
    re: &Regex,
    repl: &str,
    text: &[char],
    caps: &[Option<usize>],
) -> Result<String, LangError> {
    let mut out = String::new();
    let r: Vec<char> = repl.chars().collect();
    let mut i = 0;
    let group = |g: usize, out: &mut String| -> Result<(), LangError> {
        if g >= re.groups {
            return Err(err(format!("re.error: invalid group reference {g}")));
        }
        if let Value::Str(s) = group_text(text, caps, g) {
            out.push_str(&s);
        }
        Ok(())
    };
    while i < r.len() {
        let c = r[i];
        if c != '\\' || i + 1 == r.len() {
            out.push(c);
            i += 1;
            continue;
        }
        let e = r[i + 1];
        i += 2;
        match e {
            '0'..='9' => {
                let mut g = e.to_digit(10).unwrap_or(0) as usize;
                if i < r.len() && r[i].is_ascii_digit() {
                    g = g * 10 + r[i].to_digit(10).unwrap_or(0) as usize;
                    i += 1;
                }
                group(g, &mut out)?;
            }
            'g' if i < r.len() && r[i] == '<' => {
                let close = r[i..].iter().position(|&c| c == '>').map(|k| i + k);
                let Some(close) = close else {
                    return Err(err("re.error: missing >, unterminated name".to_string()));
                };
                let name: String = r[i + 1..close].iter().collect();
                i = close + 1;
                let g = match name.parse::<usize>() {
                    Ok(g) => g,
                    Err(_) => match re.names.iter().find(|(n, _)| *n == name) {
                        Some((_, g)) => *g,
                        None => return Err(err(format!("re: unknown group name '{name}'"))),
                    },
                };
                group(g, &mut out)?;
            }
            'n' => out.push('\n'),
            't' => out.push('\t'),
            'r' => out.push('\r'),
            '\\' => out.push('\\'),
            e if e.is_ascii_alphabetic() => {
                return Err(err(format!("re.error: bad escape \\{e}")));
            }
            e => {
                out.push('\\');
                out.push(e);
            }
        }
    }
    Ok(out)
}

/// `re.sub` with a text to put in place of each match (`subn`: with the count, as a list).
pub(crate) fn sub(
    p: &Value,
    repl: &Value,
    s: &Value,
    count: &Value,
    flags: &Value,
    with_count: bool,
) -> Result<Value, LangError> {
    let re = pattern(p, flags)?;
    let whole = text_ref(s, "the text")?;
    let limit = usize::try_from(int_of(count)).unwrap_or(0);
    let mut out = String::new();
    let mut last = 0;
    let mut n = 0;
    with_chars(whole.as_str(), |text| -> Result<(), LangError> {
        match repl {
            Value::Str(r) => {
                let r = r.to_string();
                each_match(&re, text, limit, |caps| {
                    let (a, b) = (caps[0].unwrap_or(0), caps[1].unwrap_or(0));
                    out.extend(&text[last..a]);
                    out.push_str(&expand(&re, &r, text, caps)?);
                    last = b;
                    n += 1;
                    Ok(())
                })?;
            }
            // The texts for the matches in order, worked out by the program (a function given
            // as `repl`).
            Value::List(items) => {
                let items = items.to_vec();
                each_match(&re, text, limit, |caps| {
                    let (a, b) = (caps[0].unwrap_or(0), caps[1].unwrap_or(0));
                    out.extend(&text[last..a]);
                    match items.get(n) {
                        Some(Value::Str(t)) => out.push_str(t),
                        Some(other) => {
                            return Err(err(format!(
                                "re.sub: the function must give a text, gave {}",
                                crate::stdlib::type_name(other)
                            )))
                        }
                        None => {}
                    }
                    last = b;
                    n += 1;
                    Ok(())
                })?;
            }
            other => {
                return Err(err(format!(
                    "re.sub: the replacement must be a text or a function, found {}",
                    crate::stdlib::type_name(other)
                )))
            }
        }
        out.extend(&text[last..]);
        Ok(())
    })?;
    let out = Value::Str(crate::Text::from(out));
    Ok(if with_count {
        tuple(vec![out, Value::Int(n as i64)])
    } else {
        out
    })
}

/// `re.split`: the pieces between the matches, with the groups between them.
pub(crate) fn split(
    p: &Value,
    s: &Value,
    maxsplit: &Value,
    flags: &Value,
) -> Result<Value, LangError> {
    let re = pattern(p, flags)?;
    let whole = text_ref(s, "the text")?;
    let limit = usize::try_from(int_of(maxsplit)).unwrap_or(0);
    let mut out = Vec::new();
    let mut last = 0;
    with_chars(whole.as_str(), |text| {
        each_match(&re, text, limit, |caps| {
            let (a, b) = (caps[0].unwrap_or(0), caps[1].unwrap_or(0));
            out.push(slice(text, last, a));
            for g in 1..re.groups {
                out.push(group_text(text, caps, g));
            }
            last = b;
            Ok(())
        })?;
        out.push(slice(text, last, text.len()));
        Ok(Value::list(out))
    })
}

/// `re.compile`: the pattern and its flags, checked now.
pub(crate) fn compile(p: &Value, flags: &Value) -> Result<Value, LangError> {
    let re = pattern(p, flags)?;
    let mut d = crate::Dict::new();
    let source = match p {
        Value::Map(m) => m.get(COMPILED).cloned().unwrap_or(Value::Unit),
        other => other.clone(),
    };
    d.insert(COMPILED, source);
    d.insert("flags", Value::Int(re.flags));
    d.insert("groups", Value::Int(re.groups as i64 - 1));
    Ok(Value::map(d))
}

/// `re.escape`.
pub(crate) fn escape(s: &Value) -> Result<Value, LangError> {
    let text = text_of(s, "the text")?;
    let mut out = String::new();
    for c in text.chars() {
        if "()[]{}?*+-|^$\\.&~# \t\n\r\x0b\x0c".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    Ok(Value::Str(crate::Text::from(out)))
}

/// The places of a match's groups, read one at a time from the map.
struct Spans<'a>(Option<&'a crate::value::List>);

impl Spans<'_> {
    fn len(&self) -> usize {
        self.0.map_or(0, |l| l.len() / 2)
    }

    fn get(&self, g: usize) -> (i64, i64) {
        if let Some(l) = self.0 {
            // The list `match_value` made: its numbers read where they are.
            if let crate::list::Items::Int(v) = l.items() {
                return match (v.get(2 * g), v.get(2 * g + 1)) {
                    (Some(a), Some(b)) => (*a, *b),
                    _ => (-1, -1),
                };
            }
        }
        match self.0 {
            Some(l) => (
                l.get(2 * g).as_ref().map_or(-1, int_of),
                l.get(2 * g + 1).as_ref().map_or(-1, int_of),
            ),
            None => (-1, -1),
        }
    }
}

/// A match's map and the places of its groups.
type MatchParts<'a> = (&'a crate::Dict, Spans<'a>);

fn as_match(m: &Value) -> Result<MatchParts<'_>, LangError> {
    // A match as `match_value` made it: its keys in their places.
    if let Value::Map(d) = m {
        if let (Some((k0, _)), Some((k2, Value::List(spans)))) = (d.kept_entry(0), d.kept_entry(2))
        {
            if d.len() == 4 && k0.as_str() == MATCH_MARK && k2.as_str() == "spans" {
                return Ok((d, Spans(Some(spans))));
            }
        }
    }
    let Value::Map(d) = m else {
        return Err(err(format!(
            "A match was expected, found {} (did the search find nothing?)",
            crate::stdlib::type_name(m)
        )));
    };
    if d.get(MATCH_MARK).is_none() {
        return Err(err("A match was expected, found a Map".to_string()));
    }
    let spans = Spans(match d.get("spans") {
        Some(Value::List(l)) => Some(l),
        _ => None,
    });
    Ok((d, spans))
}

fn group_index(d: &crate::Dict, spans: &Spans, g: &Value) -> Result<usize, LangError> {
    let i = match g {
        Value::Int(n) => *n,
        Value::Str(name) => match d.get("names") {
            Some(Value::Map(names)) => match names.get(name) {
                Some(Value::Int(i)) => *i,
                _ => return Err(err(format!("IndexError: no such group '{name}'"))),
            },
            _ => return Err(err(format!("IndexError: no such group '{name}'"))),
        },
        other => {
            return Err(err(format!(
                "IndexError: a group is an Int or a name, found {}",
                crate::stdlib::type_name(other)
            )))
        }
    };
    if i < 0 || i as usize >= spans.len() {
        return Err(err("IndexError: no such group".to_string()));
    }
    Ok(i as usize)
}

/// A match's `group`, `groups`, `groupdict`, `start`, `end`, `span`; `args` is the list of
/// the arguments the method was given.
/// `m[1]`, `m["name"]`: the group of a match, or `None` when the map is no match.
#[cold]
pub(crate) fn group_at(
    map: &std::sync::Arc<crate::dict::Dict>,
    index: &Value,
) -> Option<Result<Value, LangError>> {
    let m = Value::Map(map.clone());
    as_match(&m).ok()?;
    Some(match_group(&m, index))
}

/// `m.group(g)`: the text of one group, or `None` when it took no part.
pub(crate) fn match_group(m: &Value, g: &Value) -> Result<Value, LangError> {
    let (d, spans) = as_match(m)?;
    let (a, b) = spans.get(group_index(d, &spans, g)?);
    if a < 0 {
        return Ok(Value::Unit);
    }
    let text = match d.kept_entry(1) {
        Some((k, v)) if k.as_str() == "string" => Some(v),
        _ => d.get("string"),
    };
    Ok(Value::Str(match text {
        Some(Value::Str(text)) => crate::Text::from(text.char_slice(a as usize, b as usize)),
        _ => crate::Text::from(""),
    }))
}

pub(crate) fn match_method(m: &Value, method: &Value, args: &Value) -> Result<Value, LangError> {
    let (d, spans) = as_match(m)?;
    let empty = crate::Text::from("");
    let text: &crate::Text = match d.get("string") {
        Some(Value::Str(s)) => s,
        _ => &empty,
    };
    let held;
    let args: &[Value] = match args {
        Value::List(l) => {
            held = l.to_vec();
            &held
        }
        _ => &[],
    };
    let text_at = |g: usize| -> Value {
        let (a, b) = spans.get(g);
        if a < 0 {
            Value::Unit
        } else {
            Value::Str(crate::Text::from(text.char_slice(a as usize, b as usize)))
        }
    };
    let method: &str = match method {
        Value::Str(s) => s,
        other => {
            return Err(err(format!(
                "re: the method must be a text, found {}",
                crate::stdlib::type_name(other)
            )))
        }
    };
    let one = |k: usize| -> Result<usize, LangError> {
        match args.get(k) {
            None => Ok(0),
            Some(g) => group_index(d, &spans, g),
        }
    };
    Ok(match method {
        "group" => {
            if args.len() <= 1 {
                text_at(one(0)?)
            } else {
                let mut all = Vec::new();
                for g in args {
                    all.push(text_at(group_index(d, &spans, g)?));
                }
                tuple(all)
            }
        }
        "groups" => {
            let default = args.first().cloned().unwrap_or(Value::Unit);
            tuple(
                (1..spans.len())
                    .map(|g| match text_at(g) {
                        Value::Unit => default.clone(),
                        v => v,
                    })
                    .collect(),
            )
        }
        "groupdict" => {
            let mut out = crate::Dict::new();
            if let Some(Value::Map(names)) = d.get("names") {
                let mut pairs: Vec<(String, i64)> = names
                    .iter()
                    .filter_map(|(k, v)| match v {
                        Value::Int(i) => Some((k.to_string(), *i)),
                        _ => None,
                    })
                    .collect();
                pairs.sort_by_key(|(_, i)| *i);
                for (k, i) in pairs {
                    out.insert(k.as_str(), text_at(i as usize));
                }
            }
            Value::map(out)
        }
        "start" => Value::Int(spans.get(one(0)?).0),
        "end" => Value::Int(spans.get(one(0)?).1),
        "span" => {
            let (a, b) = spans.get(one(0)?);
            tuple(vec![Value::Int(a), Value::Int(b)])
        }
        other => return Err(err(format!("A match has no method `{other}`"))),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(p: &str, s: &str) -> Vec<String> {
        let v = findall(&Value::Str(p.into()), &Value::Str(s.into()), &Value::Int(0)).unwrap();
        match v {
            Value::List(l) => l.to_vec().iter().map(|v| v.to_string()).collect(),
            _ => panic!(),
        }
    }

    #[test]
    fn patterns_find_what_python_finds() {
        assert_eq!(all(r"\d+", "a1 b22 c333"), ["1", "22", "333"]);
        assert_eq!(all(r"[a-c]+", "abxcba"), ["ab", "cba"]);
        assert_eq!(all(r"a.*?b", "aXbaYYb"), ["aXb", "aYYb"]);
        assert_eq!(all(r"(\w)\1", "aabbcd"), ["a", "b"]);
        assert_eq!(all(r"(?<=\$)\d+", "cost $12 and $3"), ["12", "3"]);
        assert_eq!(all(r"\b\w+(?!ing)\b", "sing go"), ["sing", "go"]);
        assert_eq!(all(r"x*", "ab"), ["", "", ""]);
        assert_eq!(all(r"a{2,3}", "aaaaaaa"), ["aaa", "aaa"]);
        assert_eq!(all(r"(?i)HeLLo", "hello HELLO"), ["hello", "HELLO"]);
        assert_eq!(all(r"(a|b)+c", "ababc"), ["b"]);
        assert_eq!(all(r"(?:a|bc)*$", "abcbc"), ["abcbc", ""]);
        assert_eq!(all(r"(a*)*b", "aaab"), [""]);
    }

    #[test]
    fn classes_answer_the_same_from_the_table_and_from_their_items() {
        for (p, flags) in [
            (r"[a-cx-z0-9_]", 0),
            (r"[^\d\s]", 0),
            (r"[\w-]", IGNORECASE),
            (r"[A-F]", IGNORECASE),
            (r"[^a-z]", IGNORECASE),
            ("[é-ÿa]", IGNORECASE),
        ] {
            let re = Regex::new(p, flags).unwrap();
            for inst in &re.progs[0] {
                if let Inst::Class(class) = inst {
                    for c in (0u8..128).map(char::from) {
                        for ic in [false, true] {
                            assert_eq!(
                                class.holds(c, ic),
                                class.holds_slow(c, ic),
                                "{p} {c:?} {ic}"
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn a_match_reads_its_groups_from_the_text_it_was_found_in() {
        let p = Value::Str("(?P<w>[a-zé]+)(\\d)?".into());
        let m = find(
            &p,
            &Value::Str("--é1 x".into()),
            &Value::Int(0),
            &Value::Int(0),
        )
        .unwrap();
        let group = |g: Value| {
            match_method(&m, &Value::Str("group".into()), &Value::list(vec![g]))
                .unwrap()
                .to_string()
        };
        assert_eq!(group(Value::Int(0)), "é1");
        assert_eq!(group(Value::Str("w".into())), "é");
        assert_eq!(group(Value::Int(2)), "1");
        let span = match_method(&m, &Value::Str("span".into()), &Value::list(vec![]))
            .unwrap()
            .to_string();
        assert_eq!(span, "[2, 4]");
    }
}
