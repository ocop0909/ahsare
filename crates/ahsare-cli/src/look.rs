//! `ahsare look` (docs/DESIGN_V100.md): what a folder, a table, a JSON file or a log holds,
//! in few lines. Every row is read; what most rows share is said once, and what few rows do
//! is said with the place of each.

use crate::commands::{CliError, Result};
use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

#[path = "look_issue.rs"]
mod issue;
#[path = "look_source.rs"]
mod source;
pub(crate) use source::{callers, other_heads, place, symbols};

/// A file up to this size is printed as it is: a summary would be no shorter.
const WHOLE: usize = 2_000;
/// Source and prose are read, not counted.
const WHOLE_PROSE: usize = 6_000;
const PROSE: [&str; 12] = [
    "md", "py", "sh", "js", "ts", "rs", "toml", "html", "css", "go", "c", "ahs",
];
/// Bytes read of one file.
const MOST: u64 = 256 << 20;
/// Characters printed; the files that come after are named only.
const ROOM: usize = 16_000;
/// Files a folder may have to be walked to its end.
const FILES: usize = 20_000;
const SKIPPED: [&str; 6] = [
    ".git",
    "node_modules",
    "target",
    "__pycache__",
    ".venv",
    ".mypy_cache",
];

// ---- values ----

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
enum Kind {
    Int,
    Number,
    IntText,
    NumberText,
    /// `1,008` and `2'003.30`.
    Marked,
    Text,
    Empty,
    Bool,
    Null,
    EmptyList,
    EmptyObject,
}

struct Item {
    kind: Kind,
    text: String,
    at: usize,
}

/// `Some(true)`: a whole number; `Some(false)`: a number with a point or an exponent.
fn numeric(s: &str) -> Option<bool> {
    let t = s.strip_prefix(['+', '-']).unwrap_or(s);
    if !t.starts_with(|c: char| c.is_ascii_digit() || c == '.') {
        return None;
    }
    if t.bytes().all(|b| b.is_ascii_digit()) {
        return Some(true);
    }
    t.parse::<f64>().ok().map(|_| false)
}

fn value_of(s: &str) -> f64 {
    s.parse().ok().or_else(|| marked(s)).unwrap_or(f64::NAN)
}

/// The value of a number with a mark between its thousands.
fn marked(s: &str) -> Option<f64> {
    let digits = |t: &str| !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit());
    let t = s.strip_prefix(['+', '-']).unwrap_or(s);
    let mark = t.chars().find(|c| !c.is_ascii_digit())?;
    if ![',', '\'', '.', '_', ' ', '\u{a0}'].contains(&mark) {
        return None;
    }
    let mut groups = t.split(mark);
    if !groups.next().is_some_and(|g| digits(g) && g.len() <= 3) {
        return None;
    }
    let mut groups: Vec<&str> = groups.collect();
    // The last group may have a fraction behind it.
    let last = groups.pop()?;
    let (whole, part) = match last.find([',', '.']) {
        Some(i) => (&last[..i], &last[i + 1..]),
        None => (last, "0"),
    };
    groups.push(whole);
    if !digits(part) || !groups.iter().all(|g| digits(g) && g.len() == 3) {
        return None;
    }
    let sign = if s.starts_with('-') { "-" } else { "" };
    let first = t.split(mark).next().unwrap_or("");
    format!("{sign}{first}{}.{part}", groups.concat())
        .parse()
        .ok()
}

/// A field of a table or a word of a line.
fn field(s: &str, at: usize) -> Item {
    let kind = match numeric(s) {
        Some(true) => Kind::Int,
        Some(false) => Kind::Number,
        None if s.trim().is_empty() => Kind::Empty,
        None if marked(s).is_some() => Kind::Marked,
        None => Kind::Text,
    };
    Item {
        kind,
        text: s.to_string(),
        at,
    }
}

/// `2025-01-07` and `2025-1-30` have one form: `9-9-9`.
fn form(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut digit = false;
    for c in s.chars() {
        if c.is_ascii_digit() {
            if !digit {
                out.push('9');
            }
            digit = true;
        } else {
            digit = false;
            out.push(c);
        }
    }
    out
}

/// `u9` comes before `u10`.
fn natural(a: &str, b: &str) -> Ordering {
    let (mut x, mut y) = (a, b);
    loop {
        let digits = |s: &str| s.bytes().take_while(u8::is_ascii_digit).count();
        let (n, m) = (digits(x), digits(y));
        if n > 0 && m > 0 {
            let (p, q) = (
                x[..n].trim_start_matches('0'),
                y[..m].trim_start_matches('0'),
            );
            match p.len().cmp(&q.len()).then(p.cmp(q)) {
                Ordering::Equal => (x, y) = (&x[n..], &y[m..]),
                other => return other,
            }
            continue;
        }
        match (x.chars().next(), y.chars().next()) {
            (Some(c), Some(d)) if c == d => {
                (x, y) = (&x[c.len_utf8()..], &y[d.len_utf8()..]);
            }
            (c, d) => return c.cmp(&d).then(a.cmp(b)),
        }
    }
}

fn short(s: &str, most: usize) -> String {
    match s.char_indices().nth(most) {
        Some((i, _)) => format!("{}…", &s[..i]),
        None => s.to_string(),
    }
}

/// In quotes, with nothing in it that a terminal would obey.
fn quoted(s: &str) -> String {
    serde_json::to_string(&short(s, 57)).unwrap_or_default()
}

/// One line of a file, as it can be shown.
fn shown(s: &str, most: usize) -> String {
    short(s, most)
        .chars()
        .map(|c| if c.is_control() && c != '\t' { '?' } else { c })
        .collect()
}

type Place<'a> = &'a dyn Fn(usize) -> String;

fn places(at: impl ExactSizeIterator<Item = usize>, place: Place) -> String {
    let more = at.len() > 4;
    let mut out = at.take(4).map(place).collect::<Vec<_>>().join(", ");
    if more {
        out.push_str(" …");
    }
    out
}

/// Few of `n`: worth its places.
fn few(count: usize, n: usize) -> bool {
    count < n && (count * 5 < n || count <= 3)
}

/// What the values of one column are, in one line.
fn profile(items: &[Item], place: Place) -> String {
    let n = items.len();
    let mut count: HashMap<&str, usize> = HashMap::new();
    let mut by: BTreeMap<Kind, Vec<&Item>> = BTreeMap::new();
    let countable = |k: Kind| {
        !matches!(
            k,
            Kind::Null | Kind::EmptyList | Kind::EmptyObject | Kind::Empty
        )
    };
    let mut counted = 0;
    for it in items {
        by.entry(it.kind).or_default().push(it);
        if countable(it.kind) {
            *count.entry(&it.text).or_default() += 1;
            counted += 1;
        }
    }
    let texts = by.contains_key(&Kind::Text) || by.contains_key(&Kind::Bool);
    if count.len() == 1 && counted == n {
        let it = &items[0];
        let v = match it.kind {
            Kind::Text | Kind::IntText | Kind::NumberText => quoted(&it.text),
            _ => it.text.clone(),
        };
        return if n > 1 { format!("always {v}") } else { v };
    }
    let listed = (texts && count.len() <= 8) || (n >= 10 && count.len() <= 5);
    let plain = |s: &str| s.chars().count() <= 30 && !s.contains('\n');
    if listed && by.len() == 1 && counted == n && n > count.len() && count.keys().all(|k| plain(k))
    {
        let mut each: Vec<_> = count.iter().collect();
        each.sort_by(|a, b| b.1.cmp(a.1).then(natural(a.0, b.0)));
        let each: Vec<String> = each
            .iter()
            .map(|(k, c)| match k.contains([',', ';', ':']) {
                true => format!("{} {c}", quoted(k)),
                false => format!("{} {c}", shown(k, 30)),
            })
            .collect();
        return format!("{} values: {}", each.len(), each.join(", "));
    }
    // `7` among `12.5` is a number like the others.
    if by.contains_key(&Kind::Number) {
        if let Some(whole) = by.remove(&Kind::Int) {
            by.entry(Kind::Number).or_default().extend(whole);
        }
    }
    let mut groups: Vec<(Kind, Vec<&Item>)> = by.into_iter().collect();
    groups.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then(a.0.cmp(&b.0)));
    let mut parts = Vec::new();
    let times = |g: &[&Item]| match g.len() == n {
        true => String::new(),
        false => format!(" x{}", g.len()),
    };
    let at = |g: &[&Item]| match few(g.len(), n) {
        true => format!(" ({})", places(g.iter().map(|i| i.at), place)),
        false => String::new(),
    };
    for (kind, g) in &groups {
        let name = match kind {
            Kind::Int => "int",
            Kind::Number => "number",
            Kind::IntText => "text of an int",
            Kind::NumberText => "text of a number",
            Kind::Marked => "number with marks between thousands",
            Kind::Empty => "empty",
            Kind::Bool => "true/false",
            Kind::Null => "null",
            Kind::EmptyList => "empty list",
            Kind::EmptyObject => "empty object",
            Kind::Text => {
                parts.extend(texts_of(g, n, place));
                continue;
            }
        };
        let range = match kind {
            Kind::Int | Kind::Number | Kind::IntText | Kind::NumberText | Kind::Marked => {
                let least =
                    |a: &&&Item, b: &&&Item| value_of(&a.text).total_cmp(&value_of(&b.text));
                let (lo, hi) = (g.iter().min_by(least), g.iter().max_by(least));
                match (lo, hi) {
                    (Some(lo), Some(hi)) if lo.text == hi.text => format!(" {}", lo.text),
                    (Some(lo), Some(hi)) => format!(" {}..{}", lo.text, hi.text),
                    _ => String::new(),
                }
            }
            _ => String::new(),
        };
        parts.push(format!("{name}{}{range}{}", times(g), at(g)));
    }
    let mut out = parts.join("; ");
    if n > 1 && counted > 1 {
        let mut again: Vec<_> = count.iter().filter(|(_, c)| **c > 1).collect();
        if again.is_empty() {
            out.push_str("; all different");
        } else if count.len() > 8 {
            out.push_str(&format!("; {} different", count.len()));
            again.sort_by(|a, b| b.1.cmp(a.1).then(natural(a.0, b.0)));
            if again.len() <= 3 {
                let again: Vec<String> = again
                    .iter()
                    .map(|(k, c)| format!("{} x{c}", quoted(k)))
                    .collect();
                out.push_str(&format!(", more than once: {}", again.join(", ")));
            }
        }
    }
    out
}

/// The texts of a column, those of one form together.
fn texts_of(g: &[&Item], n: usize, place: Place) -> Vec<String> {
    let mut forms: HashMap<String, Vec<&Item>> = HashMap::new();
    for it in g {
        let f = match it.text.bytes().any(|b| b.is_ascii_digit()) {
            true => form(&it.text),
            false => String::new(),
        };
        forms.entry(f).or_default().push(it);
        if forms.len() > 6 {
            let longest = g.iter().map(|i| i.text.chars().count()).max().unwrap_or(0);
            let times = match g.len() == n {
                true => String::new(),
                false => format!(" x{}", g.len()),
            };
            let like: Vec<String> = g.iter().take(2).map(|i| quoted(&i.text)).collect();
            let at = match few(g.len(), n) {
                true => format!(" ({})", places(g.iter().map(|i| i.at), place)),
                false => String::new(),
            };
            return vec![format!(
                "text{times} as {}, longest {longest}{at}",
                like.join(", ")
            )];
        }
    }
    let mut forms: Vec<(String, Vec<&Item>)> = forms.into_iter().collect();
    forms.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then(a.0.cmp(&b.0)));
    let say = |(form, h): &(String, Vec<&Item>)| {
        let mut all: Vec<&str> = h.iter().map(|i| i.text.as_str()).collect();
        all.sort_by(|a, b| natural(a, b));
        all.dedup();
        let what = if all.len() <= 4 && all.iter().all(|t| t.chars().count() <= 40) {
            let all: Vec<String> = all.iter().map(|t| quoted(t)).collect();
            all.join(", ")
        } else if form.is_empty() {
            format!(
                "as {}, {}",
                quoted(all[0]),
                quoted(all[1.min(all.len() - 1)])
            )
        } else {
            format!("{} .. {}", quoted(all[0]), quoted(all[all.len() - 1]))
        };
        let times = match h.len() == n {
            true => String::new(),
            false => format!(" x{}", h.len()),
        };
        let at = match few(h.len(), n) {
            true => format!(" ({})", places(h.iter().map(|i| i.at), place)),
            false => String::new(),
        };
        format!("text{times} {what}{at}")
    };
    forms.iter().map(say).collect()
}

// ---- tables ----

/// The rows of a table with the line each begins at.
fn rows_of(text: &str, delimiter: char) -> Vec<(usize, Vec<String>)> {
    let mut out = Vec::new();
    let (mut row, mut cell) = (Vec::new(), String::new());
    let (mut line, mut begun) = (1, 1);
    let mut inside = false;
    let mut chars = text.chars().peekable();
    let mut any = false;
    while let Some(c) = chars.next() {
        if c == '\n' {
            line += 1;
        }
        if inside {
            match c {
                '"' if chars.peek() == Some(&'"') => {
                    chars.next();
                    cell.push('"');
                }
                '"' => inside = false,
                c => cell.push(c),
            }
            continue;
        }
        match c {
            '"' if cell.is_empty() => {
                inside = true;
                any = true;
            }
            '\r' if chars.peek() == Some(&'\n') => {}
            '\n' => {
                if any || !cell.is_empty() {
                    row.push(std::mem::take(&mut cell));
                }
                out.push((begun, std::mem::take(&mut row)));
                begun = line;
                any = false;
            }
            c if c == delimiter => {
                row.push(std::mem::take(&mut cell));
                any = true;
            }
            c => cell.push(c),
        }
    }
    if any || !cell.is_empty() {
        row.push(cell);
        out.push((begun, row));
    }
    out
}

fn delimiter_of(head: &str) -> char {
    [',', ';', '\t', '|']
        .into_iter()
        .rev()
        .max_by_key(|d| head.matches(*d).count())
        .unwrap_or(',')
}

fn name_of(p: &Path) -> String {
    p.file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
}

fn label_of(p: &Path) -> String {
    p.strip_prefix(".").unwrap_or(p).display().to_string()
}

/// Files with one header are one table.
fn table(files: &[(PathBuf, String)], out: &mut String) {
    let many = files.len() > 1;
    let delimiter = delimiter_of(files[0].1.lines().next().unwrap_or(""));
    let mut head: Vec<String> = Vec::new();
    // A place is the number of the file and the line in it.
    let mut at: Vec<(usize, usize)> = Vec::new();
    let mut columns: Vec<Vec<Item>> = Vec::new();
    let mut odd: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    let mut seen: HashMap<Vec<String>, usize> = HashMap::new();
    let mut twice: Vec<usize> = Vec::new();
    let mut rows = 0;
    for (k, (_, text)) in files.iter().enumerate() {
        for (i, (line, row)) in rows_of(text, delimiter).into_iter().enumerate() {
            if i == 0 {
                if head.is_empty() {
                    columns = row.iter().map(|_| Vec::new()).collect();
                    head = row;
                }
                continue;
            }
            at.push((k, line));
            let here = at.len() - 1;
            if row.is_empty() {
                odd.entry("blank line".into()).or_default().push(here);
            } else if row == head {
                odd.entry("the header again".into()).or_default().push(here);
            } else if row.len() != head.len() {
                let what = format!("a row of {} fields, not {}", row.len(), head.len());
                odd.entry(what).or_default().push(here);
            } else {
                rows += 1;
                for (c, v) in columns.iter_mut().zip(&row) {
                    c.push(field(v, here));
                }
                if seen.insert(row, here).is_some() {
                    twice.push(here);
                }
            }
        }
    }
    let place = |i: usize| match many {
        true => format!("{}:{}", name_of(&files[at[i].0].0), at[i].1),
        false => format!("line {}", at[i].1),
    };
    let first = &files[0].0;
    let ending = match files.iter().any(|(_, t)| t.contains("\r\n")) {
        true => ", lines end in \\r\\n",
        false => "",
    };
    let label = match many {
        true => format!(
            "{} .. {}: {} files with one header, a table of {rows} rows",
            label_of(first),
            name_of(&files[files.len() - 1].0),
            files.len()
        ),
        false => format!("{}: a table of {rows} rows", label_of(first)),
    };
    out.push_str(&format!(
        "{label}, delimiter {}{ending}\n",
        quoted(&delimiter.to_string())
    ));
    for (name, items) in head.iter().zip(&columns) {
        if !items.is_empty() {
            out.push_str(&format!(
                "  {}: {}\n",
                shown(name, 60),
                profile(items, &place)
            ));
        }
    }
    for (what, g) in &odd {
        out.push_str(&format!(
            "  {what} x{}: {}\n",
            g.len(),
            places(g.iter().copied(), &place)
        ));
    }
    if !twice.is_empty() {
        out.push_str(&format!(
            "  a row that was there before x{}: {}\n",
            twice.len(),
            places(twice.iter().copied(), &place)
        ));
    }
}

// ---- JSON ----

enum J {
    Leaf(Kind, String),
    List(Vec<J>),
    Object(Vec<(String, J)>),
}

struct Reader<'a> {
    b: &'a [u8],
    i: usize,
}

impl Reader<'_> {
    fn space(&mut self) {
        while self.b.get(self.i).is_some_and(|c| b" \t\r\n".contains(c)) {
            self.i += 1;
        }
    }

    fn eat(&mut self, c: u8) -> Option<()> {
        self.space();
        (self.b.get(self.i) == Some(&c)).then(|| self.i += 1)
    }

    fn string(&mut self) -> Option<String> {
        self.space();
        let from = self.i;
        self.eat(b'"')?;
        while *self.b.get(self.i)? != b'"' {
            self.i += 1 + (self.b[self.i] == b'\\') as usize;
        }
        self.i += 1;
        serde_json::from_slice(self.b.get(from..self.i)?).ok()
    }

    fn value(&mut self, depth: usize) -> Option<J> {
        self.space();
        if depth > 100 {
            return None;
        }
        match self.b.get(self.i)? {
            b'"' => {
                let s = self.string()?;
                let kind = match numeric(&s) {
                    Some(true) => Kind::IntText,
                    Some(false) => Kind::NumberText,
                    None if s.is_empty() => Kind::Empty,
                    None => Kind::Text,
                };
                Some(J::Leaf(kind, s))
            }
            b'[' => {
                self.i += 1;
                let mut items = Vec::new();
                if self.eat(b']').is_some() {
                    return Some(J::Leaf(Kind::EmptyList, String::new()));
                }
                loop {
                    items.push(self.value(depth + 1)?);
                    if self.eat(b',').is_none() {
                        self.eat(b']')?;
                        return Some(J::List(items));
                    }
                }
            }
            b'{' => {
                self.i += 1;
                let mut pairs = Vec::new();
                if self.eat(b'}').is_some() {
                    return Some(J::Leaf(Kind::EmptyObject, String::new()));
                }
                loop {
                    let k = self.string()?;
                    self.eat(b':')?;
                    pairs.push((k, self.value(depth + 1)?));
                    if self.eat(b',').is_none() {
                        self.eat(b'}')?;
                        return Some(J::Object(pairs));
                    }
                }
            }
            _ => {
                let from = self.i;
                while self
                    .b
                    .get(self.i)
                    .is_some_and(|c| c.is_ascii_alphanumeric() || b"+-.".contains(c))
                {
                    self.i += 1;
                }
                let word = std::str::from_utf8(&self.b[from..self.i]).ok()?;
                let kind = match word {
                    "true" | "false" => Kind::Bool,
                    "null" => Kind::Null,
                    w => match numeric(w)? {
                        true => Kind::Int,
                        false => Kind::Number,
                    },
                };
                Some(J::Leaf(kind, word.to_string()))
            }
        }
    }
}

fn json_of(text: &str) -> Option<J> {
    let mut r = Reader {
        b: text.as_bytes(),
        i: 0,
    };
    let v = r.value(0)?;
    r.space();
    (r.i == r.b.len()).then_some(v)
}

/// What was found at one path, such as `items[].user.ref`.
#[derive(Default)]
struct Spot {
    lengths: Vec<usize>,
    objects: usize,
    /// The keys in the order they came, and which objects have each.
    keys: Vec<String>,
    with: HashMap<String, Vec<usize>>,
    leaves: Vec<Item>,
}

#[derive(Default)]
struct Paths {
    order: Vec<String>,
    spots: HashMap<String, Spot>,
    at: Vec<String>,
}

impl Paths {
    fn spot(&mut self, path: &str) -> &mut Spot {
        if !self.spots.contains_key(path) {
            self.order.push(path.to_string());
        }
        self.spots.entry(path.to_string()).or_default()
    }

    fn walk(&mut self, v: J, path: &str, at: usize) {
        match v {
            J::Leaf(kind, text) => self.spot(path).leaves.push(Item { kind, text, at }),
            J::List(items) => {
                self.spot(path).lengths.push(items.len());
                let inner = format!("{path}[]");
                for (i, x) in items.into_iter().enumerate() {
                    let here = format!("{}[{i}]", self.at[at]);
                    self.at.push(here);
                    let here = self.at.len() - 1;
                    self.walk(x, &inner, here);
                }
            }
            // An object with many keys of one form is a table by key: `{"u1": {..}, ..}`.
            J::Object(pairs) if pairs.len() > 30 => {
                let inner = format!("{path}{{key}}");
                self.spot(path).lengths.push(pairs.len());
                for (k, x) in pairs {
                    self.at
                        .push(format!("{}{{{}}}", self.at[at], short(&k, 30)));
                    let here = self.at.len() - 1;
                    self.spot(&inner).leaves.push(Item {
                        kind: Kind::Text,
                        text: k,
                        at: here,
                    });
                    self.walk(x, &format!("{path}{{}}"), here);
                }
            }
            J::Object(pairs) => {
                let s = self.spot(path);
                s.objects += 1;
                for (k, _) in &pairs {
                    if !s.with.contains_key(k) {
                        s.keys.push(k.clone());
                    }
                    s.with.entry(k.clone()).or_default().push(at);
                }
                for (k, x) in pairs {
                    let inner = match path {
                        "" => k,
                        p => format!("{p}.{k}"),
                    };
                    self.walk(x, &inner, at);
                }
            }
        }
    }

    fn say(&self, out: &mut String) {
        let place = |i: usize| match self.at[i].as_str() {
            "" => "top".to_string(),
            p => p.to_string(),
        };
        for path in self.order.iter().take(80) {
            let s = &self.spots[path];
            let name = match path.as_str() {
                "" => "top",
                p => p,
            };
            let mut parts = Vec::new();
            if let (Some(lo), Some(hi)) = (s.lengths.iter().min(), s.lengths.iter().max()) {
                parts.push(match (s.lengths.len(), lo == hi) {
                    (1, _) => format!("{lo} entries"),
                    (n, true) => format!("{n} lists of {lo}"),
                    (n, false) => format!("{n} lists of {lo}..{hi}"),
                });
            }
            if s.objects > 0 && !(s.leaves.is_empty() && s.lengths.is_empty()) {
                let all = s.objects + s.leaves.len() + s.lengths.len();
                parts.push(format!("an object in {} of {all}", s.objects));
            }
            let missing: Vec<String> = s
                .keys
                .iter()
                .filter(|k| s.with[*k].len() < s.objects)
                .map(|k| {
                    let have = &s.with[k];
                    let at = match few(have.len(), s.objects) {
                        true => format!(" ({})", places(have.iter().copied(), &place)),
                        false => String::new(),
                    };
                    format!("{} in {} of {}{at}", shown(k, 40), have.len(), s.objects)
                })
                .collect();
            if !missing.is_empty() {
                parts.push(format!("not every one has: {}", missing.join("; ")));
            }
            if !s.leaves.is_empty() {
                parts.push(profile(&s.leaves, &place));
            }
            if !parts.is_empty() {
                out.push_str(&format!("  {}: {}\n", shown(name, 90), parts.join("; ")));
            }
        }
        if self.order.len() > 80 {
            out.push_str(&format!("  … {} more paths\n", self.order.len() - 80));
        }
    }
}

fn json(label: &str, text: &str, out: &mut String) -> bool {
    let mut paths = Paths {
        at: vec![String::new()],
        ..Paths::default()
    };
    if let Some(v) = json_of(text) {
        out.push_str(&format!("{label}: JSON\n"));
        paths.walk(v, "", 0);
    } else {
        let mut values = Vec::new();
        for (i, l) in text
            .lines()
            .enumerate()
            .filter(|(_, l)| !l.trim().is_empty())
        {
            match json_of(l) {
                Some(v) => values.push((i + 1, v)),
                None => return false,
            }
        }
        out.push_str(&format!(
            "{label}: JSON, one value on each of {} lines\n",
            values.len()
        ));
        for (line, v) in values {
            paths.at.push(format!("line {line}"));
            let here = paths.at.len() - 1;
            paths.walk(v, "", here);
        }
    }
    paths.say(out);
    true
}

// ---- lines ----

/// `150ms`, `7%`: the number and its unit.
fn unit(s: &str) -> Option<(&str, &str)> {
    let n = s.find(|c: char| c.is_ascii_alphabetic() || c == '%')?;
    let (number, unit) = s.split_at(n);
    (numeric(number).is_some() && unit.bytes().all(|b| b.is_ascii_alphabetic() || b == b'%'))
        .then_some((number, unit))
}

/// `Q352-000` and `R14-7` have one form; a word without digits is itself.
fn code(w: &str) -> String {
    let f = form(w);
    if f == w && !w.contains('9') {
        return f;
    }
    let mut out = String::new();
    for c in f.chars() {
        match c {
            c if c.is_alphabetic() => {
                if !out.ends_with('a') {
                    out.push('a');
                }
            }
            c => out.push(c),
        }
    }
    out
}

/// A printed report: cells that begin and end in the same columns on every line, however many
/// words they have. `None` when the text is no such thing.
fn columns(all: &[&str]) -> Option<String> {
    let full: Vec<(usize, Vec<char>)> = all
        .iter()
        .enumerate()
        .filter(|(_, l)| !l.trim().is_empty() && !l.contains('\t'))
        .map(|(i, l)| (i, l.trim_end().chars().take(400).collect()))
        .collect();
    let n = full.len();
    if n < 10 {
        return None;
    }
    // Lines that have the same number of words are told word by word.
    let mut words: HashMap<usize, usize> = HashMap::new();
    for (i, _) in &full {
        *words.entry(all[*i].split_whitespace().count()).or_default() += 1;
    }
    if words.values().any(|c| c * 10 > n * 7) {
        return None;
    }
    let blank = |l: &[char], c: usize| l.get(c).is_none_or(|c| *c == ' ');
    let width = full.iter().map(|(_, l)| l.len()).max()?;
    let mostly: Vec<usize> = (0..width)
        .filter(|c| full.iter().filter(|(_, l)| blank(l, *c)).count() * 10 >= n * 9)
        .collect();
    let (rows, other): (Vec<_>, Vec<_>) = full
        .iter()
        .partition(|(_, l)| mostly.iter().filter(|c| !blank(l, **c)).count() <= 2);
    if rows.len() * 10 < n * 8 {
        return None;
    }
    let gap: Vec<bool> = (0..=width)
        .map(|c| rows.iter().all(|(_, l)| blank(l, c)))
        .collect();
    let mut cells: Vec<(usize, usize)> = Vec::new();
    for (c, empty) in gap.iter().enumerate().take(width) {
        match cells.last_mut() {
            _ if *empty => {}
            Some(last) if last.1 == c => last.1 = c + 1,
            _ => cells.push((c, c + 1)),
        }
    }
    if cells.len() < 3 || !(1..width).any(|c| gap[c - 1] && gap[c]) {
        return None;
    }
    let cut = |l: &[char], (a, b): (usize, usize)| -> String {
        let cell: String = l.iter().skip(a).take(b - a).collect();
        cell.trim().to_string()
    };
    let digits = |l: &[char]| l.iter().any(char::is_ascii_digit);
    // The names stand over the first row, and again on every page.
    let head = rows.first().filter(|(_, l)| !digits(l));
    // One empty column between two words is a gap only where a name begins behind it: the
    // cell `Steel plate 2 mm` is one.
    let mut joined: Vec<(usize, usize)> = Vec::new();
    for c in cells {
        let named = head.is_some_and(|(_, h)| !cut(h, c).is_empty());
        match joined.last_mut() {
            Some(last) if c.0 == last.1 + 1 && !named => last.1 = c.1,
            _ => joined.push(c),
        }
    }
    let cells = joined;
    let place = |i: usize| format!("line {}", i + 1);
    let is_head = |l: &[char]| head.is_some_and(|(_, h)| h == l);
    let body: Vec<_> = rows.iter().filter(|(_, l)| !is_head(l)).collect();
    let first = body.first()?;
    let mut out = format!(
        "  {} rows in fixed columns as line {}: {}\n",
        body.len(),
        first.0 + 1,
        shown(all[first.0], 160)
    );
    if let Some((i, _)) = head {
        let again: Vec<usize> = rows
            .iter()
            .filter(|(_, l)| is_head(l))
            .map(|r| r.0)
            .collect();
        out.push_str(&format!(
            "  the names of the columns stand in line {}{}\n",
            i + 1,
            match again.len() {
                1 => String::new(),
                _ => format!(" and again: {}", places(again[1..].iter().copied(), &place)),
            }
        ));
    }
    for c in &cells {
        let items: Vec<Item> = body.iter().map(|(i, l)| field(&cut(l, *c), *i)).collect();
        let name = match head {
            Some((_, h)) if !cut(h, *c).is_empty() => format!("{}, ", cut(h, *c)),
            _ => String::new(),
        };
        out.push_str(&format!(
            "    {name}characters {}-{}: {}\n",
            c.0 + 1,
            c.1,
            profile(&items, &place)
        ));
    }
    if !other.is_empty() {
        out.push_str(&format!("  other lines: {}\n", other.len()));
        let rest: Vec<usize> = other.iter().map(|(i, _)| *i).collect();
        forms_of(&rest, all, &mut out);
    }
    Some(out)
}

/// Lines that belong to no group, those of one form together.
fn forms_of(rest: &[usize], all: &[&str], out: &mut String) {
    let place = |i: usize| format!("line {}", i + 1);
    let mut forms: HashMap<String, Vec<usize>> = HashMap::new();
    for i in rest {
        forms.entry(form(all[*i])).or_default().push(*i);
    }
    let mut forms: Vec<Vec<usize>> = forms.into_values().collect();
    forms.sort_by(|a, b| b.len().cmp(&a.len()).then(a[0].cmp(&b[0])));
    for g in forms.iter().take(10) {
        out.push_str(&format!(
            "    x{} ({}): {}\n",
            g.len(),
            places(g.iter().copied(), &place),
            shown(all[g[0]], 120)
        ));
    }
    if forms.len() > 10 {
        out.push_str(&format!("    … {} more forms\n", forms.len() - 10));
    }
}

/// The number of a line and its words.
type Line<'a> = (usize, Vec<&'a str>);

fn lines(label: &str, text: &str, out: &mut String) {
    let all: Vec<&str> = text.lines().collect();
    out.push_str(&format!("{label}: {} lines of text\n", all.len()));
    let mut groups: HashMap<(usize, String), Vec<Line>> = HashMap::new();
    let mut blank = 0;
    if let Some(told) = columns(&all) {
        out.push_str(&told);
        return;
    }
    let mut values = Vec::new();
    for (i, l) in all.iter().enumerate() {
        if l.starts_with('{') {
            if let Some(v) = json_of(l) {
                values.push((i + 1, v));
                continue;
            }
        }
        let words: Vec<&str> = l.split_whitespace().collect();
        match words.first() {
            None => blank += 1,
            Some(w) => groups
                .entry((words.len(), code(w)))
                .or_default()
                .push((i, words)),
        }
    }
    let (mut big, mut rest) = (Vec::new(), Vec::new());
    for ((n, _), g) in groups {
        match g.len() >= 10.max(all.len() / 20) {
            true => big.push((n, g)),
            false => rest.extend(g.into_iter().map(|(i, _)| i)),
        }
    }
    big.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then(a.1[0].0.cmp(&b.1[0].0)));
    let place = |i: usize| format!("line {}", i + 1);
    for (n, g) in &big {
        out.push_str(&format!(
            "  {} lines of {n} words as line {}: {}\n",
            g.len(),
            g[0].0 + 1,
            shown(all[g[0].0], 160)
        ));
        for k in 0..(*n).min(20) {
            if g.iter().all(|(_, w)| w[k] == g[0].1[k]) {
                continue;
            }
            let with: Option<Vec<(&str, &str)>> = g.iter().map(|(_, w)| unit(w[k])).collect();
            let told = match with.filter(|u| u.iter().all(|x| x.1 == u[0].1)) {
                Some(u) => {
                    let values: Vec<f64> = u.iter().map(|x| value_of(x.0)).collect();
                    let hi = values.iter().copied().fold(f64::MIN, f64::max);
                    let lo = values.iter().copied().fold(f64::MAX, f64::min);
                    let top: Vec<usize> = (0..g.len())
                        .filter(|i| values[*i] == hi)
                        .map(|i| g[i].0)
                        .collect();
                    format!(
                        "number with {} after it, {lo}..{hi} (largest: {})",
                        quoted(u[0].1),
                        places(top.into_iter(), &place)
                    )
                }
                None => {
                    let items: Vec<Item> = g.iter().map(|(i, w)| field(w[k], *i)).collect();
                    profile(&items, &place)
                }
            };
            out.push_str(&format!("    word {}: {told}\n", k + 1));
        }
    }
    if let Some((line, _)) = values.first() {
        out.push_str(&format!(
            "  {} lines of JSON, the first is line {line}:\n",
            values.len()
        ));
        let mut paths = Paths::default();
        for (line, v) in values {
            paths.at.push(format!("line {line}"));
            let here = paths.at.len() - 1;
            paths.walk(v, "", here);
        }
        let mut told = String::new();
        paths.say(&mut told);
        for l in told.lines() {
            out.push_str(&format!("  {l}\n"));
        }
    }
    if blank > 0 {
        out.push_str(&format!("  blank lines: {blank}\n"));
    }
    rest.sort_unstable();
    if big.is_empty() {
        for i in rest.iter().take(8) {
            out.push_str(&format!("  {}: {}\n", i + 1, shown(all[*i], 160)));
        }
        if let (Some(i), true) = (rest.last(), rest.len() > 8) {
            out.push_str(&format!("  … {}: {}\n", i + 1, shown(all[*i], 160)));
        }
    } else if !rest.is_empty() {
        out.push_str(&format!("  other lines: {}\n", rest.len()));
        forms_of(&rest, &all, out);
    }
}

// ---- files and folders ----

fn extension(p: &Path) -> String {
    p.extension()
        .map_or_else(String::new, |e| e.to_string_lossy().to_lowercase())
}

/// A file that is made to hold a key or a password is named, not shown.
fn secret(p: &Path) -> bool {
    let name = name_of(p).to_lowercase();
    name.starts_with(".env")
        || name.starts_with("id_rsa")
        || name.starts_with("id_ed25519")
        || name.contains("credentials")
        || matches!(extension(p).as_str(), "pem" | "key" | "p12" | "pfx")
}

pub(crate) fn indexable(path: &Path) -> bool {
    source::is_source(path) && !secret(path)
}

pub(crate) fn skip_directory(path: &Path) -> bool {
    let name = name_of(path);
    name.starts_with('.') || SKIPPED.contains(&name.as_str())
        || matches!(name.as_str(), "build" | "dist" | "vendor" | "venv")
}

struct Content {
    text: String,
    bytes: u64,
    binary: bool,
}

fn read(p: &Path) -> std::io::Result<Content> {
    let bytes = std::fs::metadata(p)?.len();
    let mut data = Vec::new();
    std::fs::File::open(p)?.take(MOST).read_to_end(&mut data)?;
    Ok(taken(data, bytes))
}

fn taken(data: Vec<u8>, bytes: u64) -> Content {
    let binary = data.iter().take(8_192).any(|b| *b == 0);
    let text = String::from_utf8_lossy(&data);
    Content {
        text: text.strip_prefix('\u{feff}').unwrap_or(&text).to_string(),
        bytes,
        binary,
    }
}

fn file(label: &str, p: &Path, r: &Content, named: bool, out: &mut String) {
    let (n, ext) = (r.bytes, extension(p));
    let prose = PROSE.contains(&ext.as_str());
    if r.binary {
        out.push_str(&format!("{label}: {n} bytes, not text\n"));
        return;
    }
    if n > MOST {
        out.push_str(&format!(
            "(of {label} only the first {MOST} bytes are read)\n"
        ));
    }
    if r.text.is_empty() {
        out.push_str(&format!("{label}: empty\n"));
    } else if n as usize <= WHOLE || (prose && n as usize <= WHOLE_PROSE) {
        out.push_str(&format!("{label}: all of its {n} bytes:\n"));
        out.push_str(r.text.trim_end_matches('\n'));
        out.push('\n');
    } else if r.text.trim_start().starts_with(['{', '[']) && json(label, &r.text, out) {
        // Said by `json`.
    } else if matches!(ext.as_str(), "csv" | "tsv") {
        table(&[(p.to_path_buf(), r.text.clone())], out);
    } else if source::is_source(p) && source::outline(label, p, &r.text, named, out) {
        // Said by `outline`.
    } else if prose {
        out.push_str(&format!(
            "{label}: {} lines, {n} bytes; it begins:\n",
            r.text.lines().count()
        ));
        out.push_str(&short(&r.text, 1_500));
        out.push('\n');
    } else {
        lines(label, &r.text, out);
    }
}

/// Every file under `dir`, folder by folder.
fn walk(dir: &Path, found: &mut Vec<(PathBuf, Vec<PathBuf>)>, count: &mut usize) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let (mut files, mut folders) = (Vec::new(), Vec::new());
    for e in entries.flatten() {
        match e.file_type() {
            Ok(t) if t.is_dir() => folders.push(e.path()),
            _ => files.push(e.path()),
        }
    }
    files.sort();
    folders.sort();
    *count += files.len();
    let at = found.len();
    found.push((dir.to_path_buf(), files));
    for f in folders {
        if SKIPPED.contains(&name_of(&f).as_str()) || *count > FILES {
            // Named, so that nobody thinks it is not there.
            found[at].1.push(f.join(""));
        } else {
            walk(&f, found, count);
        }
    }
}

fn listed(p: &Path) -> String {
    let name = match name_of(p) {
        n if n.contains([' ', ',', '"']) || n.chars().any(char::is_control) => quoted(&n),
        n => n,
    };
    if p.as_os_str().to_string_lossy().ends_with(['/', '\\']) {
        return format!("{name}/ (not looked into)");
    }
    if let Ok(to) = std::fs::read_link(p) {
        return format!("{name} -> {}", shown(&to.to_string_lossy(), 80));
    }
    let size = std::fs::metadata(p).map_or(0, |m| m.len());
    format!("{name} {size}")
}

fn folder(dir: &Path, done: &mut Vec<PathBuf>, out: &mut String) {
    let (mut found, mut count) = (Vec::new(), 0);
    walk(dir, &mut found, &mut count);
    out.push_str(&format!(
        "{}: {count} files (name and bytes)\n",
        dir.display()
    ));
    // A folder of source is told by its names: what a file defines is asked for by name.
    let sources = |f: &[PathBuf]| f.iter().filter(|p| source::is_source(p)).count();
    let program = found.iter().map(|(_, f)| sources(f)).sum::<usize>() > 12;
    let mut next: Vec<PathBuf> = Vec::new();
    let mut tables: Vec<Vec<PathBuf>> = Vec::new();
    for (at, files) in found.iter().take(60) {
        let inside = at.strip_prefix(dir).unwrap_or(at);
        let inside = match inside.as_os_str().is_empty() {
            true => ".".to_string(),
            false => inside.display().to_string(),
        };
        if files.is_empty() {
            if at != dir && !found.iter().any(|(p, _)| p != at && p.starts_with(at)) {
                out.push_str(&format!("  {inside}/: empty\n"));
            }
            continue;
        }
        let names: Vec<String> = files
            .iter()
            .take(120)
            .map(|p| match program && source::is_source(p) {
                true => name_of(p),
                false => listed(p),
            })
            .collect();
        let more = match files.len() - names.len() {
            0 => String::new(),
            n => format!(" … {n} more"),
        };
        out.push_str(&format!("  {inside}/: {}{more}\n", names.join(", ")));
        let plain: Vec<&PathBuf> = files
            .iter()
            .filter(|p| std::fs::symlink_metadata(p).is_ok_and(|m| m.is_file()))
            .collect();
        same(&plain, out);
        let mut kinds: BTreeMap<String, Vec<PathBuf>> = BTreeMap::new();
        for p in plain {
            kinds.entry(extension(p)).or_default().push(p.clone());
        }
        for (ext, files) in kinds {
            let part = matches!(ext.as_str(), "json" | "toml" | "lock" | "md") && at != dir;
            if program && (part || source::is_source(&files[0])) {
                continue;
            }
            if matches!(ext.as_str(), "csv" | "tsv") && files.len() > 1 {
                tables.push(files);
            } else if files.len() <= 3 {
                next.extend(files);
            } else if let Some(p) = files.into_iter().find(|p| {
                !ext.is_empty() && std::fs::metadata(p).is_ok_and(|m| m.len() as usize <= WHOLE)
            }) {
                // One of many shows what they are like.
                next.push(p);
            }
        }
    }
    if found.len() > 60 {
        out.push_str(&format!("  … {} more folders\n", found.len() - 60));
    }
    if program {
        out.push_str(&format!(
            "source: `ahsare look {0} <name> ..`, `ahsare look {0} \"<words of the code>\"`, or \
             name a file\n",
            dir.display()
        ));
    }
    for files in tables {
        let mut heads: BTreeMap<String, Vec<(PathBuf, String)>> = BTreeMap::new();
        for p in files {
            if let Ok(r) = read(&p) {
                let head = r.text.lines().next().unwrap_or("").to_string();
                heads.entry(head).or_default().push((p, r.text));
            }
        }
        for g in heads.values() {
            if out.len() < ROOM {
                table(g, out);
            } else {
                out.push_str(&format!("{}: not shown, name it\n", label_of(&g[0].0)));
            }
        }
    }
    for p in next {
        path(&p, false, done, out);
    }
}

/// Files of one content.
fn same(files: &[&PathBuf], out: &mut String) {
    let mut sizes: HashMap<u64, Vec<&PathBuf>> = HashMap::new();
    for p in files {
        let size = std::fs::metadata(p).map_or(0, |m| m.len());
        if size > 0 {
            sizes.entry(size).or_default().push(p);
        }
    }
    let mut groups: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for p in sizes.values().filter(|g| g.len() > 1).flatten() {
        if let Ok(data) = std::fs::read(p) {
            groups
                .entry(blake3::hash(&data).to_hex().to_string())
                .or_default()
                .push(name_of(p));
        }
    }
    let mut groups: Vec<Vec<String>> = groups.into_values().filter(|g| g.len() > 1).collect();
    for g in &mut groups {
        g.sort();
    }
    groups.sort();
    if groups.is_empty() {
        return;
    }
    let told: Vec<String> = groups
        .iter()
        .take(40)
        .map(|g| g.iter().map(|n| quoted(n)).collect::<Vec<_>>().join(" = "))
        .collect();
    let more = match groups.len() > 40 {
        true => " …",
        false => "",
    };
    out.push_str(&format!("    of one content: {}{more}\n", told.join("; ")));
}

/// Says whether it is there. `named`: by the caller, not found in a folder. `done`: the files
/// shown already, so that `look TASK.md .` shows TASK.md once.
fn path(p: &Path, named: bool, done: &mut Vec<PathBuf>, out: &mut String) -> bool {
    if p.is_dir() {
        folder(p, done, out);
        return true;
    }
    let label = label_of(p);
    if !p.exists() {
        out.push_str(&format!("{label}: is not there\n"));
        return false;
    }
    let whole = p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    if done.contains(&whole) {
        return true;
    }
    if secret(p) {
        out.push_str(&format!("{label}: may hold a secret, not shown\n"));
    } else if out.len() > ROOM && !named {
        out.push_str(&format!("{label}: not shown, name it\n"));
        return true;
    } else {
        match read(p) {
            Ok(r) => file(&label, p, &r, named, out),
            Err(e) => {
                out.push_str(&format!("{label}: {e}\n"));
                return false;
            }
        }
    }
    done.push(whole);
    true
}

/// Page the ordinary report at whole line boundaries. A cursor names a line
/// in that report, so the same command can continue without timed server state.
fn page(text: &str, budget: usize, first: usize) -> Result<String> {
    let mut lines = text.split_inclusive('\n').skip(first - 1).peekable();
    if first != 1 && lines.peek().is_none() {
        return Err(CliError::Diagnostic("E_FROM past end".into()));
    }
    let bytes: usize = lines.clone().map(str::len).sum();
    let mut output = String::new();
    for (i, row) in lines.enumerate() {
        if bytes > budget
            && output.len() + row.len() + format!("--from {}\n", first + i + 1).len() > budget
        {
            if i == 0 {
                let need = bytes.min(row.len() + format!("--from {}\n", first + 1).len());
                return Err(CliError::Diagnostic(format!("E_BUDGET need={need}")));
            }
            output.push_str(&format!("--from {}\n", first + i));
            break;
        }
        output.push_str(row);
    }
    Ok(output)
}

pub fn cmd_look(args: &[String]) -> Result<()> {
    let mut args = args;
    let mut budget = None;
    let mut first = 1;
    let mut paging = false;
    let size = |s: &str| {
        s.parse::<usize>()
            .ok()
            .filter(|n| *n > 0)
            .ok_or_else(|| CliError::InvalidArgs("look: positive integer required".into()))
    };
    if let [flag, n, rest @ ..] = args {
        if flag == "--bytes" {
            budget = Some(size(n)?);
            args = rest;
            if let [flag, n, rest @ ..] = args {
                if flag == "--from" {
                    paging = true;
                    first = size(n)?;
                    args = rest;
                }
            }
        }
    }
    if let [flag, file] = args {
        if flag == "--issue" && !paging {
            return issue::run(file, budget.unwrap_or(4000));
        }
    }
    if args.iter().any(|a| a.starts_with("--")) {
        return Err(CliError::InvalidArgs(
            "look: ahsare look [--bytes N [--from LINE]] [<file or folder> ..] [<name> ..] [\"<some words>\" ..] (`-`: \
             standard input; a name: what defines and uses it in the source there; words: the \
             functions nearest to them)"
                .into(),
        ));
    }
    let here = [".".to_string()];
    let args = if args.is_empty() { &here } else { args };
    let mut out = String::new();
    let mut well = true;
    let mut done = Vec::new();
    // What is no file is a question about the source in the files and folders named with it.
    let is_question = |a: &&String| *a != "-" && !Path::new(a).exists() && source::is_question(a);
    let (questions, args): (Vec<&String>, Vec<&String>) = args.iter().partition(is_question);
    let mut args = args;
    if !questions.is_empty() {
        let mut paths: Vec<PathBuf> = args
            .iter()
            .map(PathBuf::from)
            .filter(|p| p.is_dir() || (p.is_file() && source::is_source(p)))
            .collect();
        args.retain(|a| !paths.contains(&PathBuf::from(a)));
        if paths.is_empty() {
            paths.push(PathBuf::from("."));
        }
        let questions: Vec<&str> = questions.iter().map(|q| q.as_str()).collect();
        well &= source::ask(&paths, &questions, &mut out);
    }
    for a in args {
        if a == "-" {
            let mut data = Vec::new();
            std::io::stdin().take(MOST).read_to_end(&mut data)?;
            let n = data.len() as u64;
            file("-", Path::new("-"), &taken(data, n), true, &mut out);
        } else {
            well &= path(Path::new(a), true, &mut done, &mut out);
        }
    }
    if let Some(n) = budget {
        out = page(&out, n, first)?;
    }
    // A reader that has seen enough (`| head`) is no error.
    let _ = std::io::stdout().write_all(out.as_bytes());
    match well {
        true => Ok(()),
        false => Err(CliError::Diagnostic(
            "look: not everything named could be read".into(),
        )),
    }
}
