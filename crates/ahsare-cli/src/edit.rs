//! `ahsare edit` (docs/AGENT_EDITING.md): the changes of many files in one call, each said by
//! what is new and as little of the old as finds the place. What fits is done; what does not
//! is named, so that only that has to be said again.

use crate::commands::{CliError, Result};
use crate::look::{callers, other_heads, place};
use crate::way_back;
use ahsare_lang::disk;
use std::io::{IsTerminal, Read};
use std::path::{Path, PathBuf};

#[path = "edit_pack.rs"]
mod pack;

const USAGE: &str = "edit: ahsare edit [<file> [<name>]] < changes. The changes:
@ FILE [NAME]   the file, and the definition in it, that the next lines are about
s/old/new/      inside one line; s/old/new/g: everywhere there
- old line      a line to take out; a part found once will do; `- ...`: all up to the next one named
= kept line     a line that stays, to say where
+ new line      what stands there instead; alone: at the end of the definition or file";

/// A line of a file, and whether it is new.
type Line = (String, bool);

enum Step {
    /// `s/old/new/`, and whether it is meant for every place.
    Swap(String, String, bool),
    /// Lines with their sign: `-`, `=` or `+`.
    Lines(Vec<(char, String)>),
}

/// The changes under one `@` line.
struct Part {
    file: PathBuf,
    name: Option<String>,
    steps: Vec<(usize, Step)>,
    at: usize,
}

/// A file while it is changed: the lines from `lo` up to `hi` are those the changes are
/// about, and `last` is the line after the last change.
#[derive(Clone)]
struct State {
    lines: Vec<Line>,
    lo: usize,
    hi: usize,
    last: usize,
}

struct File {
    path: PathBuf,
    /// Its text, if it was there.
    was: Option<String>,
    lines: Vec<Line>,
    crlf: bool,
}

/// What did not fit: the line of the changes, and why.
type Misfit = (usize, String);

fn indent(line: &str) -> &str {
    &line[..line.len() - line.trim_start().len()]
}

fn is_skip(line: &str) -> bool {
    matches!(line.trim(), "..." | "…")
}

fn cut(s: &str, most: usize) -> String {
    match s.char_indices().nth(most) {
        Some((i, _)) => format!("{}…", &s[..i]),
        None => s.to_string(),
    }
}

/// `s/old/new/g` taken apart at the signs that no backslash stands before.
fn swap(line: &str) -> Option<std::result::Result<Step, String>> {
    let sign = line.strip_prefix('s')?.chars().next()?;
    if !"/|#~,!".contains(sign) {
        return None;
    }
    let mut parts = vec![String::new()];
    let mut chars = line[2..].chars();
    while let Some(c) = chars.next() {
        let part = parts.last_mut().expect("one part at least");
        if c == '\\' {
            match chars.next() {
                Some(n) if n == sign => part.push(n),
                n => {
                    part.push(c);
                    part.extend(n);
                }
            }
        } else if c == sign {
            parts.push(String::new());
        } else {
            part.push(c);
        }
    }
    let end = parts.get(2).map_or("", |e| e.trim());
    if parts.len() != 3 || !["", "g"].contains(&end) || parts[0].is_empty() {
        return Some(Err(format!(
            "`s{sign}old{sign}new{sign}` has {sign} three times: for a text with {sign} write \
             s|old|new| or lines with `-` and `+`"
        )));
    }
    let all = end == "g";
    // `sed` wants a backslash before a `&` that is meant as one.
    let new = parts.swap_remove(1).replace("\\&", "&");
    Some(Ok(Step::Swap(parts.swap_remove(0), new, all)))
}

/// The file and the name of an `@` line. A path may hold blanks.
fn target(said: &str) -> Option<(PathBuf, Option<String>)> {
    let said = said.trim();
    if said.is_empty() {
        return None;
    }
    if Path::new(said).is_file() {
        return Some((PathBuf::from(said), None));
    }
    let blanks: Vec<usize> = said.match_indices(' ').map(|(i, _)| i).collect();
    let at = blanks
        .iter()
        .rev()
        .find(|i| Path::new(&said[..**i]).is_file())
        .or(blanks.first());
    let Some(&at) = at else {
        return Some((PathBuf::from(said), None));
    };
    let words = ["def", "class", "fn", "function", "func", "struct", "impl"];
    let name = said[at..]
        .split_whitespace()
        .find(|w| !words.contains(w))
        .map(|w| w.split('(').next().unwrap_or(w).trim_end_matches(':'))
        .filter(|w| !w.is_empty());
    Some((PathBuf::from(&said[..at]), name.map(str::to_string)))
}

/// Without the blank after the sign, unless the lines are written as `diff` writes them.
fn unsigned(lines: Vec<(char, String)>) -> Vec<(char, String)> {
    let as_diff = lines
        .iter()
        .any(|(_, t)| !t.trim().is_empty() && !t.starts_with([' ', '\t']) && !is_skip(t));
    lines
        .into_iter()
        .map(|(sign, t)| match t.strip_prefix(' ') {
            Some(rest) if !as_diff => (sign, rest.to_string()),
            _ => (sign, t),
        })
        .collect()
}

fn read_changes(text: &str, misfits: &mut Vec<Misfit>) -> Vec<Part> {
    let mut parts: Vec<Part> = Vec::new();
    let mut open: Vec<(char, String)> = Vec::new();
    let mut from = 0;
    let close = |parts: &mut Vec<Part>, open: &mut Vec<(char, String)>, from: usize| {
        if let (false, Some(p)) = (open.is_empty(), parts.last_mut()) {
            p.steps
                .push((from, Step::Lines(unsigned(std::mem::take(open)))));
        }
    };
    let lines: Vec<&str> = text.lines().collect();
    for (i, line) in lines.iter().enumerate() {
        let n = i + 1;
        // `@property` is a line of Python whose sign was forgotten.
        let decorator = |l: &str| {
            let word = l.trim_start_matches(|c: char| c.is_alphanumeric() || c == '_');
            word.is_empty() || word.starts_with('(')
        };
        if let Some(said) = line.strip_prefix('@').filter(|l| !decorator(l)) {
            close(&mut parts, &mut open, from);
            match target(said) {
                Some((file, name)) => parts.push(Part {
                    file,
                    name,
                    steps: Vec::new(),
                    at: n,
                }),
                None => misfits.push((n, "`@` needs a file".into())),
            }
            continue;
        }
        if line.trim().is_empty() {
            // An empty line between `+` lines is one of them.
            let more = lines.get(i + 1).is_some_and(|l| l.starts_with('+'));
            match open.last() {
                Some(('+', _)) if more => open.push(('+', String::new())),
                _ => close(&mut parts, &mut open, from),
            }
            continue;
        }
        if parts.is_empty() {
            misfits.push((n, "no file is named yet: `@ FILE` first".into()));
            return parts;
        }
        if let Some(step) = swap(line) {
            close(&mut parts, &mut open, from);
            match step {
                Ok(step) => {
                    let part = parts.last_mut().expect("a file is named");
                    part.steps.push((n, step));
                }
                Err(why) => misfits.push((n, why)),
            }
            continue;
        }
        let sign = line.chars().next().unwrap_or(' ');
        if !"-=+".contains(sign) {
            close(&mut parts, &mut open, from);
            misfits.push((n, "a line begins with `@`, `-`, `=`, `+` or `s/`".into()));
            continue;
        }
        // New lines end a change, unless nothing old was named before them.
        let ended = sign != '+'
            && open.last().is_some_and(|(s, _)| *s == '+')
            && open.iter().any(|(s, _)| *s != '+');
        if ended {
            close(&mut parts, &mut open, from);
        }
        if open.is_empty() {
            from = n;
        }
        open.push((sign, line[1..].to_string()));
    }
    close(&mut parts, &mut open, from);
    parts
}

/// How much two lines are alike, from 0 to 1: the pairs of letters they share.
fn alike(a: &str, b: &str) -> f64 {
    let pairs = |s: &str| -> Vec<(char, char)> {
        let c: Vec<char> = s.trim().chars().take(400).collect();
        let mut p: Vec<(char, char)> = c.windows(2).map(|w| (w[0], w[1])).collect();
        p.sort_unstable();
        p
    };
    let (a, b) = (pairs(a), pairs(b));
    let (mut i, mut j, mut same) = (0, 0, 0);
    while i < a.len() && j < b.len() {
        match a[i].cmp(&b[j]) {
            std::cmp::Ordering::Less => i += 1,
            std::cmp::Ordering::Greater => j += 1,
            std::cmp::Ordering::Equal => {
                same += 1;
                i += 1;
                j += 1;
            }
        }
    }
    2.0 * same as f64 / (a.len() + b.len()).max(1) as f64
}

/// Numbers of lines, the first few.
fn numbers(at: &[usize]) -> String {
    let mut s: Vec<String> = at.iter().take(9).map(|i| (i + 1).to_string()).collect();
    if at.len() > 9 {
        s.push("..".into());
    }
    s.join(", ")
}

/// Every place where `find` stands in the line, replaced.
fn replaced(line: &str, find: &str, new: &str) -> (usize, String) {
    (line.matches(find).count(), line.replace(find, new))
}

/// Without the backslashes a pattern needs before signs: `\(a\)` is `(a)`.
fn plain(s: &str) -> String {
    let mut out = String::new();
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        match chars.peek() {
            Some(n) if c == '\\' && n.is_ascii_punctuation() => {
                out.push(*n);
                chars.next();
            }
            _ => out.push(c),
        }
    }
    out
}

/// The part of `line` that `^a.*b$` means: the ends, and any text for `.*`.
fn pattern(line: &str, old: &str) -> Option<(usize, usize)> {
    let (start, rest) = match old.strip_prefix('^') {
        Some(rest) => (true, rest),
        None => (false, old),
    };
    let (end, rest) = match rest.strip_suffix('$') {
        Some(rest) if !rest.ends_with('\\') => (true, rest),
        _ => (false, rest),
    };
    let pieces: Vec<String> = rest.split(".*").map(plain).collect();
    if !(start || end || pieces.len() > 1) || pieces.concat().trim().is_empty() {
        return None;
    }
    let first = &pieces[0];
    if pieces.len() == 1 {
        let at = match (start, end) {
            (true, _) => line.starts_with(first.as_str()).then_some(0)?,
            _ => line.ends_with(first.as_str()).then(|| line.len() - first.len())?,
        };
        let to = at + first.len();
        return (!end || to == line.len()).then_some((at, to));
    }
    let from = match start {
        true => line.starts_with(first.as_str()).then_some(0)?,
        false => line.find(first.as_str())?,
    };
    let mut to = from + first.len();
    for (i, piece) in pieces.iter().enumerate().skip(1) {
        // `.*` takes as much as it can.
        let last = i + 1 == pieces.len();
        to = match last && piece.is_empty() {
            true => line.len(),
            false if last => to + line[to..].rfind(piece.as_str())? + piece.len(),
            false => to + line[to..].find(piece.as_str())? + piece.len(),
        };
    }
    (!end || to == line.len()).then_some((from, to))
}

/// `\n` in the new text is a new line, except inside quotes, where the program says it.
fn broken_up(new: &str) -> String {
    let mut out = String::new();
    let mut quote: Option<char> = None;
    let mut chars = new.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n') if quote.is_none() => out.push('\n'),
                n => {
                    out.push(c);
                    out.extend(n);
                }
            }
            continue;
        }
        if matches!(c, '"' | '\'' | '`') {
            quote = match quote {
                None => Some(c),
                Some(q) if q == c => None,
                q => q,
            };
        }
        out.push(c);
    }
    out
}

/// What the changes of one part are about, for messages.
struct About<'a> {
    label: &'a str,
    named: bool,
}

impl State {
    fn near(&self, said: &str) -> String {
        let best = (self.lo..self.hi)
            .map(|i| (alike(&self.lines[i].0, said), i))
            .max_by(|a, b| a.0.total_cmp(&b.0).then(b.1.cmp(&a.1)));
        match best {
            Some((much, i)) if much > 0.3 => format!(
                " The nearest is line {}: {}",
                i + 1,
                cut(self.lines[i].0.trim(), 160)
            ),
            _ => String::new(),
        }
    }

    fn swap(&mut self, old: &str, new: &str, all: bool, about: &About) -> Told {
        let (bare, bare_new) = (plain(old), broken_up(&plain(new)));
        let new = broken_up(new);
        type Form<'a> = Box<dyn Fn(&str) -> (usize, String) + 'a>;
        let forms: [Form; 3] = [
            Box::new(|l| replaced(l, old, &new)),
            Box::new(|l| replaced(l, &bare, &bare_new)),
            Box::new(|l| match pattern(l, old) {
                Some((a, z)) => (1, format!("{}{}{}", &l[..a], bare_new, &l[z..])),
                None => (0, String::new()),
            }),
        ];
        for form in forms {
            let hits: Vec<(usize, usize, String)> = (self.lo..self.hi)
                .map(|i| (i, form(&self.lines[i].0)))
                .filter(|(_, (n, _))| *n > 0)
                .map(|(i, (n, l))| (i, n, l))
                .collect();
            let count: usize = hits.iter().map(|h| h.1).sum();
            if count == 0 {
                continue;
            }
            if count > 1 && !all {
                let at: Vec<usize> = hits.iter().map(|h| h.0).collect();
                return Err(format!(
                    "`{}` is {count} times in {} (lines {}): say more of it, or end with /g",
                    cut(old, 80),
                    about.label,
                    numbers(&at)
                ));
            }
            for (i, _, l) in hits.into_iter().rev() {
                let new: Vec<Line> = l.split('\n').map(|l| (l.to_string(), true)).collect();
                self.last = self.last.max(i + new.len());
                self.hi += new.len() - 1;
                self.lines.splice(i..=i, new);
            }
            return Ok(Vec::new());
        }
        Err(format!(
            "`{}` is not in {}.{}",
            cut(old, 120),
            about.label,
            self.near(old)
        ))
    }

    /// The lines that `old` names when it begins on line `i`; `None` in it skips lines.
    fn fits(&self, old: &[Option<&str>], i: usize, part: bool) -> Option<Vec<usize>> {
        let same = |j: usize, said: &str, part: bool| {
            let (line, said) = (self.lines[j].0.trim(), said.trim());
            line == said || (part && !said.is_empty() && line.contains(said))
        };
        let mut j = i;
        let mut at = Vec::new();
        let mut skips = false;
        for said in old {
            let Some(said) = said else {
                skips = true;
                continue;
            };
            if std::mem::take(&mut skips) {
                j = (j..self.hi)
                    .find(|j| same(*j, said, false))
                    .or_else(|| (j..self.hi).find(|j| part && same(*j, said, true)))?;
            }
            if j >= self.hi || !same(j, said, part) {
                return None;
            }
            at.push(j);
            j += 1;
        }
        Some(at)
    }

    /// `way`: how the new lines get their indentation (0: what the old line lacks of it,
    /// 1: they have it, 2: that of the first old line).
    fn put(&mut self, said: &[(char, String)], way: u8, about: &About) -> Told {
        let news = || said.iter().filter(|x| x.0 == '+');
        let mut said: Vec<&(char, String)> = said.iter().collect();
        // A skip before the first line named says nothing.
        if let Some(k) = said.iter().position(|x| x.0 != '+') {
            if is_skip(&said[k].1) && said[k].0 == '=' {
                said.remove(k);
            }
        }
        let old: Vec<Option<&str>> = said
            .iter()
            .filter(|x| x.0 != '+')
            .map(|x| (!is_skip(&x.1)).then_some(x.1.as_str()))
            .collect();
        if old.is_empty() {
            let depth = |l: &str| indent(l).len();
            let first = news().find(|x| !x.1.trim().is_empty());
            let mut at = self.hi;
            // Before the line that closes the definition, when they stand deeper than it.
            if about.named && self.hi > self.lo + 1 {
                let end = &self.lines[self.hi - 1].0;
                if end.trim_start().starts_with('}')
                    && first.is_some_and(|x| depth(&x.1) > depth(end))
                {
                    at -= 1;
                }
            }
            let new: Vec<Line> = news().map(|x| (x.1.clone(), true)).collect();
            self.hi += new.len();
            self.last = at + new.len();
            self.lines.splice(at..at, new);
            return Ok(Vec::new());
        }
        let (Some(Some(first)), Some(Some(_))) = (old.first(), old.last()) else {
            return Err("`...` stands between two lines that are named".into());
        };
        let mut places: Vec<Vec<usize>> = Vec::new();
        let mut part = false;
        for in_part in [false, true] {
            places = (self.lo..self.hi)
                .filter_map(|i| self.fits(&old, i, in_part))
                .collect();
            part = in_part;
            if !places.is_empty() {
                break;
            }
        }
        if places.is_empty() {
            // The first line that is nowhere is the one to say again.
            let lost = old.iter().flatten().find(|o| {
                let o = o.trim();
                !self.lines[self.lo..self.hi].iter().any(|l| match o.is_empty() {
                    true => l.0.trim().is_empty(),
                    false => l.0.contains(o),
                })
            });
            // A line that stays only says where: others may stand between it and the next one.
            if lost.is_none() {
                // A line named twice in a row, once to say where, is one line.
                let twice = |x: &[&(char, String)]| {
                    let (a, b) = (x[0].1.trim(), x[1].1.trim());
                    !a.is_empty()
                        && match (x[0].0, x[1].0) {
                            ('=', '-') => a == b,
                            ('-', '=') => b.contains(a),
                            _ => false,
                        }
                };
                if let Some(k) = said.windows(2).position(twice) {
                    let mut once: Vec<(char, String)> = said.iter().map(|x| (*x).clone()).collect();
                    once.remove(k);
                    return self.put(&once, way, about);
                }
                let mut apart: Vec<(char, String)> = Vec::new();
                let mut before = ' ';
                for x in &said {
                    let skip = is_skip(&x.1);
                    if x.0 != '+' {
                        if !skip && before != ' ' && (before == '=' || x.0 == '=') {
                            apart.push(('=', "...".into()));
                        }
                        before = if skip { ' ' } else { x.0 };
                    }
                    apart.push((*x).clone());
                }
                if apart.len() > said.len() {
                    return self.put(&apart, way, about);
                }
            }
            return Err(match lost {
                Some(l) => format!(
                    "not in {}: {}.{}",
                    about.label,
                    cut(l.trim(), 120),
                    self.near(l)
                ),
                None => format!(
                    "these lines do not follow each other in {}: say `...` between them, or \
                     change them one by one (first: {})",
                    about.label,
                    cut(first.trim(), 80)
                ),
            });
        }
        let mut notes = Vec::new();
        if places.len() > 1 && !indent(first).is_empty() {
            let deep: Vec<usize> = (0..places.len())
                .filter(|p| indent(&self.lines[places[*p][0]].0) == indent(first))
                .collect();
            if let [only] = deep[..] {
                places = vec![places.swap_remove(only)];
            }
        }
        if places.len() > 1 {
            let starts: Vec<usize> = places.iter().map(|p| p[0]).collect();
            let next = places.iter().position(|p| p[0] >= self.last);
            let Some(next) = next.filter(|_| self.last > self.lo) else {
                return Err(format!(
                    "`{}` is {} times in {} (lines {}): add a line, or the definition after \
                     the file name",
                    cut(first.trim(), 80),
                    places.len(),
                    about.label,
                    numbers(&starts)
                ));
            };
            notes.push(format!(
                "of {} places with `{}` the next one, line {}",
                places.len(),
                cut(first.trim(), 60),
                starts[next] + 1
            ));
            places.swap(0, next);
        }
        let at = &places[0];
        let (from, to) = (at[0], at[at.len() - 1] + 1);
        let own = indent(&self.lines[from].0).to_string();
        let deep = news()
            .find(|x| !x.1.trim().is_empty())
            .is_some_and(|x| !indent(&x.1).is_empty());
        let pad = match way {
            0 if deep && indent(first).is_empty() => "",
            0 => &own[..own.len().saturating_sub(indent(first).len())],
            1 => "",
            _ => &own,
        };
        let mut out: Vec<Line> = Vec::new();
        let mut kept: Vec<(String, String)> = Vec::new();
        let mut j = from;
        let mut k = 0;
        for (n, (sign, t)) in said.iter().enumerate() {
            if *sign == '+' {
                // A part of a line, taken out and put back, is the line.
                match kept.iter().position(|(said, _)| said == t.trim()) {
                    Some(i) => out.push((kept.remove(i).1, false)),
                    None if t.trim().is_empty() => out.push((String::new(), true)),
                    None => out.push((format!("{pad}{t}"), true)),
                }
                continue;
            }
            if is_skip(t) {
                while j < at[k] {
                    if *sign == '=' {
                        out.push(self.lines[j].clone());
                    }
                    j += 1;
                }
                continue;
            }
            let line = &self.lines[j];
            if *sign == '=' {
                out.push(line.clone());
            } else if part && line.0.trim() != t.trim() {
                let again = |x: &&&(char, String)| x.0 == '+' && x.1.trim() == t.trim();
                if said[n..].iter().any(|x| again(&x)) {
                    kept.push((t.trim().to_string(), line.0.clone()));
                } else {
                    notes.push(format!(
                        "line {} was taken out as a whole: {}",
                        j + 1,
                        cut(line.0.trim(), 140)
                    ));
                }
            }
            j += 1;
            k += 1;
        }
        self.last = from + out.len();
        self.hi = self.hi + out.len() - (to - from);
        self.lines.splice(from..to, out);
        Ok(notes)
    }

    fn step(&mut self, step: &Step, way: u8, about: &About) -> Told {
        match step {
            Step::Swap(old, new, all) => self.swap(old, new, *all, about),
            Step::Lines(said) => self.put(said, way, about),
        }
    }
}

type Told = std::result::Result<Vec<String>, String>;

/// Why these lines cannot be read as Python: a bracket or a text left open, or an
/// indentation that fits nothing. Everything Python can read passes.
fn not_python(lines: &[Line]) -> Option<String> {
    let mut open: Vec<(char, usize)> = Vec::new();
    // The quotes that end the text that goes on over lines, and whether it is raw.
    let mut text: Option<(&str, usize)> = None;
    let mut levels = vec![0usize];
    let mut block: Option<usize> = None;
    let mut goes_on = false;
    let said = |n: usize, why: &str| {
        Some(format!("line {}: {why}: {}", n + 1, cut(lines[n].0.trim(), 100)))
    };
    for (n, (line, _)) in lines.iter().enumerate() {
        let b: Vec<char> = line.chars().collect();
        let mut i = 0;
        if text.is_none() && open.is_empty() && !goes_on {
            let t = line.trim();
            if t.is_empty() || t.starts_with('#') {
                continue;
            }
            let mut depth = 0;
            for c in line.chars() {
                match c {
                    ' ' => depth += 1,
                    '\t' => depth = depth / 8 * 8 + 8,
                    '\u{c}' => depth = 0,
                    _ => break,
                }
            }
            let now = *levels.last().unwrap_or(&0);
            if block.is_some() && depth <= now {
                return said(n, "an indented block is expected");
            }
            if depth > now {
                if block.is_none() {
                    return said(n, "its indentation fits nothing");
                }
                levels.push(depth);
            }
            while levels.last().is_some_and(|l| *l > depth) {
                levels.pop();
            }
            if levels.last() != Some(&depth) {
                return said(n, "its indentation fits nothing");
            }
            block = None;
        }
        goes_on = false;
        let mut end = ' ';
        while i < b.len() {
            let c = b[i];
            if let Some((q, _)) = text {
                let is_end = q.chars().enumerate().all(|(k, q)| b.get(i + k) == Some(&q));
                if c == '\\' {
                    i += 2;
                } else if is_end {
                    i += q.len();
                    text = None;
                    end = '"';
                } else {
                    i += 1;
                }
                continue;
            }
            match c {
                '#' => break,
                '"' | '\'' => {
                    let three = b.get(i + 1) == Some(&c) && b.get(i + 2) == Some(&c);
                    let q = match (c, three) {
                        ('"', true) => "\"\"\"",
                        ('"', false) => "\"",
                        (_, true) => "'''",
                        (_, false) => "'",
                    };
                    text = Some((q, n));
                    i += q.len();
                    continue;
                }
                '(' | '[' | '{' => open.push((c, n)),
                ')' | ']' | '}' => {
                    let fits = matches!(
                        (open.pop(), c),
                        (Some(('(', _)), ')') | (Some(('[', _)), ']') | (Some(('{', _)), '}')
                    );
                    if !fits {
                        return said(n, "a bracket closes nothing");
                    }
                }
                '\\' if i + 1 == b.len() => goes_on = true,
                _ => {}
            }
            if !c.is_whitespace() {
                end = c;
            }
            i += 1;
        }
        if let Some((q, _)) = text {
            // A text in single quotes goes on only after a backslash.
            if q.len() == 1 && !line.ends_with('\\') {
                return said(n, "a text is not closed");
            }
        } else if end == ':' && open.is_empty() {
            block = Some(n);
        }
    }
    if let Some((_, n)) = text {
        return said(n, "a text is not closed");
    }
    if let Some((_, n)) = open.last() {
        return said(*n, "a bracket is not closed");
    }
    block.and_then(|n| said(n, "an indented block is expected after it"))
}

fn opened(path: &Path) -> std::result::Result<File, String> {
    let was = match std::fs::read(path) {
        Ok(bytes) => Some(
            String::from_utf8(bytes).map_err(|_| format!("{} is not text", path.display()))?,
        ),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    let text = was.as_deref().unwrap_or("");
    let crlf = text.contains("\r\n") && text.matches('\n').count() == text.matches("\r\n").count();
    let lines = text
        .split('\n')
        .map(|l| match crlf {
            true => (l.strip_suffix('\r').unwrap_or(l).to_string(), false),
            false => (l.to_string(), false),
        })
        .collect();
    Ok(File {
        path: path.to_path_buf(),
        lines,
        crlf,
        was,
    })
}

/// A named JavaScript method can be documented using the exact comment
/// shown by look. Only an explicit comment-only edit may leave the body.
fn jsdoc(file: &File, part: &Part, start: usize) -> Option<(usize, usize)> {
    let [(_, Step::Lines(lines))] = part.steps.as_slice() else {
        return None;
    };
    if !matches!(
        file.path.extension()?.to_str()?,
        "js" | "jsx" | "mjs" | "cjs" | "ts" | "tsx"
    ) || !lines.iter().any(|(sign, _)| *sign == '=')
        || !lines
            .iter()
            .all(|(_, line)| line.trim_start().starts_with("* ") && !line.contains("*/"))
    {
        return None;
    }
    let end = start.checked_sub(1)?;
    if file.lines[end].0.trim() != "*/" {
        return None;
    }
    for i in (0..end).rev() {
        let line = file.lines[i].0.trim();
        if line == "/**" {
            return Some((i + 1, end));
        }
        if !line.starts_with('*') || line.contains("*/") {
            break;
        }
    }
    None
}

/// Does what fits of one part. The notes say where more was done than was said.
fn change(file: &mut File, part: &Part, notes: &mut Vec<String>, misfits: &mut Vec<Misfit>) {
    let label = file.path.display().to_string();
    if file.was.is_none() && file.lines.len() == 1 {
        let only_new = |s: &(usize, Step)| match &s.1 {
            Step::Lines(l) => l.iter().all(|x| x.0 == '+'),
            Step::Swap(..) => false,
        };
        if part.steps.is_empty() || !part.steps.iter().all(only_new) {
            misfits.push((part.at, format!("{label} is not there")));
            return;
        }
    }
    let mut hi = file.lines.len();
    // The end of the last line is no line.
    if file.lines.last().is_some_and(|l| l.0.is_empty()) {
        hi -= 1;
    }
    let mut lo = 0;
    if let (Some(name), true) = (&part.name, file.lines.len() > 1) {
        let lines: Vec<String> = file.lines.iter().map(|l| l.0.clone()).collect();
        match place(&file.path, &lines, name) {
            Ok((from, to)) => (lo, hi) = jsdoc(file, part, from).unwrap_or((from, to)),
            Err(why) => {
                misfits.push((part.at, format!("{label} {why}")));
                return;
            }
        }
    }
    let about = About {
        label: &match &part.name {
            Some(name) => format!("{label} {name}"),
            None => label.clone(),
        },
        named: part.name.is_some(),
    };
    let mut state = State {
        lines: std::mem::take(&mut file.lines),
        lo,
        hi,
        last: lo,
    };
    let python = file.path.extension().is_some_and(|e| e == "py");
    let checked = python && not_python(&state.lines).is_none();
    let mut k = 0;
    while k < part.steps.len() {
        let mut why: Option<Misfit> = None;
        let mut done = None;
        // One change may leave Python that cannot be read until the next one is done too.
        'more: for upto in k + 1..=part.steps.len().min(k + 4) {
            for way in 0..3 {
                let mut now = state.clone();
                let mut told = Vec::new();
                for (n, step) in &part.steps[k..upto] {
                    match now.step(step, way, &about) {
                        Ok(more) => told.extend(more),
                        Err(e) => {
                            why.get_or_insert((*n, e));
                            break 'more;
                        }
                    }
                }
                match checked.then(|| not_python(&now.lines)).flatten() {
                    None => {
                        done = Some((now, told, upto));
                        break 'more;
                    }
                    Some(e) => {
                        let e = format!("{label} would no longer be Python: {e}");
                        why.get_or_insert((part.steps[k].0, e));
                    }
                }
            }
        }
        match done {
            Some((now, told, upto)) => {
                state = now;
                notes.extend(told.into_iter().map(|t| format!("{label}: {t}")));
                k = upto;
            }
            None => {
                misfits.extend(why);
                k += 1;
            }
        }
    }
    file.lines = state.lines;
}

impl File {
    fn text(&self) -> String {
        let end = if self.crlf { "\r\n" } else { "\n" };
        let lines: Vec<&str> = self.lines.iter().map(|l| l.0.as_str()).collect();
        let mut text = lines.join(end);
        if self.was.is_none() && !text.ends_with('\n') {
            text.push('\n');
        }
        text
    }

    /// `src/a.py: lines 3-5, 9 (+4 -2)`.
    fn said(&self) -> String {
        let mut rows: Vec<(usize, usize)> = Vec::new();
        for (i, _) in self.lines.iter().enumerate().filter(|(_, l)| l.1) {
            match rows.last_mut() {
                Some((_, to)) if *to + 1 == i => *to = i,
                _ => rows.push((i, i)),
            }
        }
        let new: usize = rows.iter().map(|(a, z)| z - a + 1).sum();
        let had = self.was.as_deref().map_or(1, |t| t.split('\n').count());
        let gone = (had + new).saturating_sub(self.lines.len());
        let rows: Vec<String> = rows
            .iter()
            .map(|(a, z)| match a == z {
                true => format!("{}", a + 1),
                false => format!("{}-{}", a + 1, z + 1),
            })
            .collect();
        let lines = match rows.is_empty() {
            true => String::new(),
            false => format!(" lines {}", rows.join(", ")),
        };
        format!("{}:{lines} (+{new} -{gone})", self.path.display())
    }
}

/// Who calls what takes other arguments now, or is gone.
fn calls(files: &[&File]) -> Vec<String> {
    let mut names: Vec<(String, bool)> = Vec::new();
    for f in files {
        if let Some(was) = &f.was {
            names.extend(other_heads(&f.path, was, &f.text()));
        }
    }
    names.sort();
    names.dedup();
    if names.is_empty() {
        return Vec::new();
    }
    let here = std::env::current_dir().and_then(|d| d.canonicalize());
    let inside = |f: &&File| match (&here, f.path.canonicalize()) {
        (Ok(here), Ok(p)) => p.starts_with(here),
        _ => true,
    };
    let root = match files.iter().find(|f| !inside(f)) {
        Some(f) => f.path.parent().unwrap_or(Path::new(".")).to_path_buf(),
        None => PathBuf::from("."),
    };
    let all: Vec<&str> = names.iter().map(|n| n.0.as_str()).collect();
    callers(&root, &all)
        .iter()
        .zip(&names)
        .filter(|(calls, _)| !calls.is_empty())
        .map(|(calls, (name, gone))| {
            let more = match calls.len() {
                n if n > 12 => format!(" and {} more", n - 12),
                _ => String::new(),
            };
            let calls = calls[..calls.len().min(12)].join(", ");
            match gone {
                true => format!("`{name}` is gone; still called in {calls}{more}"),
                false => format!("`{name}` takes other arguments now; called in {calls}{more}"),
            }
        })
        .collect()
}

pub fn cmd_edit(args: &[String]) -> Result<()> {
    if let [flag, file] = args {
        if flag == "--pack" && !std::io::stdin().is_terminal() {
            return pack::run(file);
        }
    }
    if args.iter().any(|a| a.starts_with('-')) || std::io::stdin().is_terminal() {
        return Err(CliError::InvalidArgs(USAGE.into()));
    }
    let mut text = String::new();
    std::io::stdin().read_to_string(&mut text)?;
    if !args.is_empty() {
        text = format!("@ {}\n{text}", args.join(" "));
    }
    let mut misfits: Vec<Misfit> = Vec::new();
    let parts = read_changes(&text, &mut misfits);
    if parts.is_empty() && misfits.is_empty() {
        return Err(CliError::InvalidArgs(USAGE.into()));
    }
    let mut files: Vec<File> = Vec::new();
    let mut notes = Vec::new();
    for part in &parts {
        let at = match files.iter().position(|f| f.path == part.file) {
            Some(at) => at,
            None => match opened(&part.file) {
                Ok(f) => {
                    files.push(f);
                    files.len() - 1
                }
                Err(why) => {
                    misfits.push((part.at, why));
                    continue;
                }
            },
        };
        change(&mut files[at], part, &mut notes, &mut misfits);
    }
    let changed: Vec<&File> = files
        .iter()
        .filter(|f| match &f.was {
            Some(was) => *was != f.text(),
            None => f.lines.len() > 1,
        })
        .collect();
    if !changed.is_empty() {
        crate::exclusions::edits(changed.iter().map(|f| (f.path.as_path(), f.text())))?;
        way_back::begin("edit");
    }
    let written = changed.iter().try_for_each(|f| {
        let failed = |e| CliError::Diagnostic(format!("edit: {}: {e}", f.path.display()));
        if let Some(dir) = f.path.parent().filter(|d| !d.as_os_str().is_empty()) {
            disk::mkdir_all(dir).map_err(failed)?;
        }
        disk::write(&f.path, f.text().as_bytes()).map_err(failed)
    });
    if let Some(note) = way_back::finish(written.is_err()) {
        eprintln!("{note}");
    }
    written?;
    let mut out: Vec<String> = changed.iter().map(|f| f.said()).collect();
    out.extend(calls(&changed).into_iter().map(|c| format!("  {c}")));
    out.extend(notes.into_iter().map(|n| format!("  {n}")));
    if misfits.is_empty() {
        if changed.is_empty() {
            out.push("Nothing to change: the files say this already.".into());
        }
        println!("{}", out.join("\n"));
        return Ok(());
    }
    out.push(match changed.is_empty() {
        true => "Nothing was done:".into(),
        false => "The rest is done; send only these again:".to_string(),
    });
    misfits.sort();
    let lines: Vec<&str> = text.lines().collect();
    for (n, why) in &misfits {
        let said = lines.get(n - 1).map_or("", |l| l.trim_end());
        out.push(format!("  line {n} `{}`: {why}", cut(said, 60)));
    }
    println!("{}", out.join("\n"));
    std::process::exit(1);
}
