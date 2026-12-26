//! `ahsare look` for source code (docs/AGENT_EDITING.md): the definitions of a file with their
//! lines; the definitions of a name whole, with every line that uses it; and the functions
//! nearest to some words. Nothing is parsed: a definition is found by the line it begins on
//! and ends where a line closes it at its own depth, which is how formatted code is written.

use super::{extension, label_of, walk};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

const SOURCES: [&str; 23] = [
    "rs", "py", "js", "mjs", "cjs", "jsx", "ts", "tsx", "go", "c", "h", "cc", "cpp", "hpp", "cs",
    "java", "kt", "swift", "php", "dart", "scala", "zig", "ahs",
];
/// A larger file is made by a program, not written.
const LARGEST: u64 = 4 << 20;
/// Lines of a definition that is printed whole.
const WHOLE_LINES: usize = 220;
/// Characters printed for names and words.
const ROOM: usize = 24_000;
/// Lines that use a name.
const USES: usize = 60;

pub(super) fn is_source(p: &Path) -> bool {
    SOURCES.contains(&extension(p).as_str())
}

struct Def {
    /// First and last line, counted from 0.
    from: usize,
    to: usize,
    depth: usize,
    kind: &'static str,
    name: String,
    /// The line of the first word of its comment.
    doc: usize,
    test: bool,
}

struct Source {
    label: String,
    lines: Vec<String>,
    defs: Vec<Def>,
    test: bool,
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '$'
}

fn first_word(s: &str) -> &str {
    &s[..s.find(|c| !is_word(c)).unwrap_or(s.len())]
}

fn depth_of(line: &str) -> usize {
    line.chars()
        .take_while(|c| c.is_whitespace())
        .map(|c| if c == '\t' { 4 } else { 1 })
        .sum()
}

fn is_comment(line: &str) -> bool {
    let t = line.trim_start();
    ["//", "/*", "* ", "*/"].iter().any(|c| t.starts_with(c))
        || t == "*"
        || (t.starts_with('#') && !t.starts_with("#[") && !t.starts_with("#define"))
}

/// The words that begin a definition in a language.
fn kinds(ext: &str) -> &'static [&'static str] {
    match ext {
        "rs" => &[
            "fn", "struct", "enum", "trait", "impl", "mod", "type", "const", "static", "union",
        ],
        "py" => &["def", "class"],
        "js" | "mjs" | "cjs" | "jsx" | "ts" | "tsx" => &[
            "function", "class", "interface", "type", "enum", "const", "let", "var", "namespace",
        ],
        "go" => &["func", "type", "const", "var"],
        "ahs" => &["fn", "işlev", "def", "model", "yapı", "class"],
        "zig" => &["fn", "const", "var"],
        _ => &[
            "class", "struct", "enum", "interface", "namespace", "record", "protocol", "extension",
            "union", "func", "fun", "function", "def", "object", "trait",
        ],
    }
}

const FUNCTIONS: [&str; 5] = ["fn", "def", "function", "func", "fun"];
const VALUES: [&str; 5] = ["const", "static", "let", "var", "type"];

/// The kind and name of what `line` begins to define.
fn definition(line: &str, ext: &str) -> Option<(&'static str, String)> {
    let mut t = line.trim_start();
    let depth = depth_of(line);
    if t.is_empty() || is_comment(line) {
        return None;
    }
    // `pub(crate) async`, `export default`, `public static`.
    loop {
        let w = first_word(t);
        let rest = &t[w.len()..];
        let skip = match w {
            "pub" | "export" | "default" | "async" | "unsafe" | "public" | "private"
            | "protected" | "internal" | "abstract" | "final" | "override" | "inline"
            | "extern" | "declare" | "sealed" | "partial" | "open" | "data" => true,
            "static" => ext != "rs",
            "const" => ext == "rs" && ["fn", "unsafe"].contains(&first_word(rest.trim_start())),
            _ => false,
        };
        if !skip || !rest.starts_with([' ', '(']) {
            break;
        }
        let rest = rest.trim_start();
        t = match rest.strip_prefix('(') {
            Some(r) if w == "pub" => r.split_once(')')?.1.trim_start(),
            _ if rest.starts_with('"') => rest[1..].split_once('"')?.1.trim_start(),
            _ if rest.starts_with(['(', '=']) => break,
            _ => rest,
        };
    }
    let word = first_word(t);
    if let Some(kind) = kinds(ext).iter().copied().find(|k| *k == word) {
        let rest = t[word.len()..].trim_start_matches('*');
        if rest.starts_with([' ', '<']) {
            let mut rest = rest.trim_start();
            if VALUES.contains(&kind) && depth > 0 && !matches!(ext, "rs" | "zig") {
                return None; // a variable of a function
            }
            if kind == "impl" {
                let head = rest.split(['{']).next().unwrap_or(rest);
                let head = head.split(" where").next().unwrap_or(head);
                let on = match head.rsplit_once(" for ") {
                    Some((_, on)) => on,
                    None if head.starts_with('<') => head.split_once("> ").map_or(head, |x| x.1),
                    None => head,
                };
                let on = on.split('<').next().unwrap_or(on).trim();
                let name = on.rsplit("::").next().unwrap_or(on);
                return Some((kind, name.trim_start_matches(['&', ' ']).to_string()));
            }
            // `func (s *Server) Close()`.
            if kind == "func" && rest.starts_with('(') {
                rest = rest.split_once(')')?.1.trim_start();
            }
            let rest = rest.strip_prefix("mut ").unwrap_or(rest);
            let name = first_word(rest);
            return (!name.is_empty()).then(|| (kind, name.to_string()));
        }
    }
    match ext {
        "js" | "mjs" | "cjs" | "jsx" | "ts" | "tsx" => {
            set_function(t).or_else(|| headed(t, ext)).map(|name| ("fn", name.to_string()))
        }
        "py" => {
            let name = first_word(t);
            let set = t[name.len()..].trim_start();
            let constant = depth == 0
                && name.len() > 1
                && name.chars().any(char::is_uppercase)
                && !name.chars().any(char::is_lowercase)
                && (set.starts_with(':') || set.starts_with('=') && !set.starts_with("=="));
            constant.then(|| ("const", name.to_string()))
        }
        "rs" | "go" | "zig" => None,
        _ => headed(t, ext).map(|name| ("fn", name.to_string())),
    }
}

/// `Cart.prototype.add = function (..) {`, `exports.add = (a, b) => {`, and the same with the
/// function on the next line.
fn set_function(t: &str) -> Option<&str> {
    let end = t.find(|c| !is_word(c) && c != '.')?;
    let (path, rest) = (&t[..end], t[end..].trim_start().strip_prefix('=')?);
    let (_, name) = path.rsplit_once('.')?;
    let rest = rest.trim();
    let value = rest.strip_prefix("async").unwrap_or(rest).trim_start();
    let opens = first_word(value) == "function" || value.ends_with("=> {");
    let below = rest.is_empty() && (path.contains(".prototype.") || path.starts_with("exports."));
    (!name.is_empty() && (opens || below)).then_some(name)
}

/// `name(a, b) {`, `int name(a, b) {`, and Ahsare's `name(a, b) = value`.
fn headed<'a>(t: &'a str, ext: &str) -> Option<&'a str> {
    let open = t.find('(')?;
    let before = t[..open].trim_end();
    let name = &before[before
        .rfind(|c| !is_word(c))
        .map_or(0, |i| i + before[i..].chars().next().map_or(1, char::len_utf8))..];
    let ahsare = ext == "ahs";
    let ends = t.trim_end();
    let no_name = [
        "if", "for", "while", "switch", "catch", "return", "else", "do", "new", "await", "match",
        "with", "elif", "print", "when", "lock", "using", "sizeof", "throw", "super",
    ];
    let first = first_word(t);
    if name.is_empty()
        || name.starts_with(|c: char| c.is_ascii_digit())
        || no_name.contains(&name)
        || no_name.contains(&first)
        || before.contains(['=', '.', '"', '\'', ';', '?', ')'])
    {
        return None;
    }
    if ahsare {
        let close = t.find(')')?;
        let after = t[close + 1..].trim_start();
        return (before == name && after.starts_with('=') && !after.starts_with("=="))
            .then_some(name);
    }
    // A call ends with `)` or `;`; a call that is given a function has `=>` or a second `(`.
    (ends.ends_with('{')
        && !ends.contains("=>")
        && !t[open + 1..].contains("function")
        && t.matches('(').count() == t.matches(')').count())
    .then_some(name)
}

/// The last line of what begins on line `from`.
fn end_of(lines: &[String], from: usize, depth: usize, kind: &str, ext: &str) -> usize {
    let first = lines[from].trim_end();
    let blank = |j: usize| lines[j].trim().is_empty();
    if ext == "py" || ext == "ahs" {
        let mut j = from;
        if kind != "const" {
            // The head may take several lines.
            while ext == "py" && j + 1 < lines.len() && j < from + 40 {
                let l = lines[j].split(" #").next().unwrap_or("").trim_end();
                if l.ends_with(':') || l.contains("): ") || l.contains(":  ") {
                    break;
                }
                j += 1;
            }
        }
        let mut end = j;
        for (k, line) in lines.iter().enumerate().skip(j + 1) {
            if blank(k) {
                continue;
            }
            let closes = kind == "const" && line.starts_with([']', '}', ')']);
            if depth_of(line) <= depth && !closes {
                break;
            }
            end = k;
        }
        return end;
    }
    let value = VALUES.contains(&kind);
    if kind == "fn" && first.ends_with(" =") && from + 1 < lines.len() {
        // The function stands on the next line.
        return end_of(lines, from + 1, depth_of(&lines[from + 1]), "function", ext);
    }
    if first.ends_with(';') || (first.ends_with('}') && first.contains('{')) {
        return from;
    }
    if value && !first.ends_with(['{', '[', '(', '=']) && !first.ends_with("=>") {
        // Its rest stands deeper.
        let mut j = from;
        while j + 1 < lines.len() && !blank(j + 1) && depth_of(&lines[j + 1]) > depth {
            j += 1;
        }
        return j;
    }
    // Whether its body has begun, and the brackets of its head that are open.
    let mut body = first.contains('{');
    let brackets = |l: &str| l.matches('(').count() as i64 - l.matches(')').count() as i64;
    let mut open = brackets(first);
    for (j, line) in lines.iter().enumerate().skip(from + 1).take(6_000) {
        let t = line.trim();
        if t.is_empty() {
            continue;
        }
        let d = depth_of(line);
        if d == depth
            && t.starts_with(['}', ']', ')'])
            && t.chars().all(|c| "}]);,".contains(c))
        {
            return j;
        }
        // Without a body: a method a trait asks for, a prototype.
        open += brackets(t);
        body |= t.contains('{');
        if !value && !body && open <= 0 && t.ends_with(';') {
            return j;
        }
        if depth > 0 && d < depth && !t.starts_with('#') {
            break;
        }
    }
    from
}

fn definitions(lines: &[String], ext: &str) -> Vec<Def> {
    let mut defs: Vec<Def> = Vec::new();
    let mut tests: Option<usize> = None;
    for (i, line) in lines.iter().enumerate() {
        let Some((kind, name)) = definition(line, ext) else {
            continue;
        };
        let depth = depth_of(line);
        // A definition inside a text that a function holds stands no deeper than it.
        if defs
            .iter()
            .rev()
            .take(8)
            .any(|d| d.from < i && i <= d.to && depth <= d.depth && d.kind != "impl")
        {
            continue;
        }
        let to = end_of(lines, i, depth, kind, ext);
        let mut doc = i;
        while doc > 0 {
            let l = lines[doc - 1].trim_start();
            if is_comment(l) || l.starts_with("#[") || l.starts_with('@') {
                doc -= 1;
            } else {
                break;
            }
        }
        if kind == "mod" && name.contains("test") && to > i {
            tests = Some(to);
        }
        let test = tests.is_some_and(|t| i <= t)
            || (doc < i && lines[doc..i].iter().any(|l| l.trim() == "#[test]"));
        defs.push(Def {
            from: i,
            to,
            depth,
            kind,
            name,
            doc,
            test,
        });
    }
    defs
}

/// The head of a definition on one line.
fn head(lines: &[String], d: &Def, most: usize) -> String {
    let mut s = lines[d.from].trim().to_string();
    let mut j = d.from;
    while (d.kind == "fn" || FUNCTIONS.contains(&d.kind))
        && !s.ends_with(['{', ';', ':'])
        && !s.contains(") = ")
        && j < d.to.min(d.from + 12)
    {
        j += 1;
        s.push(' ');
        s.push_str(lines[j].trim());
    }
    let s = s
        .trim_end_matches('{')
        .trim_end()
        .replace("( ", "(")
        .replace(", )", ")");
    super::short(&s, most)
}

fn source(p: &Path, text: &str) -> Source {
    let lines: Vec<String> = text.lines().map(str::to_string).collect();
    let label = label_of(p);
    let name = p.file_name().map_or_else(String::new, |n| {
        n.to_string_lossy().to_lowercase()
    });
    let test = name.starts_with("test_")
        || name.contains("_test.")
        || name.contains("_tests.")
        || name.contains(".test.")
        || name.contains(".spec.")
        || p.components().any(|c| {
            ["test", "tests", "__tests__"].contains(&c.as_os_str().to_string_lossy().as_ref())
        });
    Source {
        defs: definitions(&lines, &extension(p)),
        label,
        lines,
        test,
    }
}

/// Index the same definition spans that look shows, without storing their text.
/// Keep duplicate names separate and leave line numbers out of the digest.
pub(crate) fn symbols(path: &Path, text: &str) -> Vec<(String, usize, String)> {
    let s = source(path, text);
    s.defs
        .iter()
        .filter(|d| !d.name.is_empty() && d.name.chars().all(is_word))
        .map(|d| {
            let mut digest = blake3::Hasher::new();
            for line in &s.lines[d.doc..=d.to] {
                digest.update(line.as_bytes());
                digest.update(b"\n");
            }
            (
                d.name.clone(),
                d.from + 1,
                digest.finalize().to_hex().to_string(),
            )
        })
        .collect()
}

/// What a file defines. `inside`: what classes hold too, not only what stands at the margin.
/// `false` when nothing was found.
pub(super) fn outline(label: &str, p: &Path, text: &str, inside: bool, out: &mut String) -> bool {
    let s = source(p, text);
    if s.defs.is_empty() {
        return false;
    }
    out.push_str(&format!(
        "{label}: {} lines, {} bytes; its definitions (`ahsare look {label} <name>`: one of them \
         whole and what uses it)\n",
        s.lines.len(),
        text.len()
    ));
    let (mut tests, mut told, mut left) = (0, 0, 0);
    for d in &s.defs {
        // A function inside a function is part of it.
        let within = s
            .defs
            .iter()
            .any(|o| (o.kind == "fn" || FUNCTIONS.contains(&o.kind)) && o.from < d.from && d.from <= o.to);
        if d.test {
            tests += usize::from(FUNCTIONS.contains(&d.kind));
        } else if within || (!inside && (d.depth > 0 || told > 1_500)) {
            left += usize::from(!within && d.depth == 0);
        } else {
            let line = format!(
                "{}-{} {}{}\n",
                d.from + 1,
                d.to + 1,
                "  ".repeat(d.depth.min(12) / 4),
                head(&s.lines, d, 150)
            );
            told += line.len();
            out.push_str(&line);
        }
    }
    if left > 0 {
        out.push_str(&format!("… {left} more: name the file\n"));
    }
    if tests > 0 {
        out.push_str(&format!("and {tests} tests\n"));
    }
    true
}

/// What the caller asks for that is no file: a name (`parse`, `Lexer::next`) or some words.
pub(super) fn is_question(a: &str) -> bool {
    let named = |a: &str| {
        !a.is_empty()
            && a.replace("::", ".").split('.').all(|w| !w.is_empty() && w.chars().all(is_word))
    };
    let ends = a.rsplit_once('.').map_or("", |(_, e)| e);
    let file = SOURCES.contains(&ends) || super::PROSE.contains(&ends) || {
        ["csv", "tsv", "json", "jsonl", "log", "txt", "xml", "yaml", "yml"].contains(&ends)
    };
    let either = a.contains('|') && a.split('|').all(|w| named(w.trim()));
    a.split_whitespace().count() > 1 && !a.contains(['/', '\\']) || either || named(a) && !file
}

struct Asked {
    sources: Vec<Source>,
    told: HashSet<(usize, usize)>,
    out: String,
}

/// Prints the definitions of names and the functions nearest to words, from the source files
/// at or below `paths`. `false`: one of them was found nowhere.
pub(super) fn ask(paths: &[PathBuf], questions: &[&str], out: &mut String) -> bool {
    let mut files: Vec<PathBuf> = Vec::new();
    for p in paths {
        if p.is_dir() {
            let (mut found, mut count) = (Vec::new(), 0);
            walk(p, &mut found, &mut count);
            files.extend(found.into_iter().flat_map(|(_, f)| f).filter(|f| is_source(f)));
        } else {
            files.push(p.clone());
        }
    }
    files.sort();
    files.dedup();
    let mut asked = Asked {
        sources: files.iter().filter_map(|p| opened(p)).collect(),
        told: HashSet::new(),
        out: String::new(),
    };
    let mut well = true;
    for q in questions {
        if q.contains('|') && q.split('|').all(|w| w.split_whitespace().count() == 1) {
            for name in q.split('|') {
                well &= asked.name(name.trim());
            }
            continue;
        }
        well &= match q.split_whitespace().count() {
            1 => asked.name(q),
            _ => asked.says(q) || asked.names_in(q) || asked.words(q),
        };
    }
    out.push_str(&asked.out);
    well
}

fn opened(p: &Path) -> Option<Source> {
    let size = std::fs::metadata(p).ok()?.len();
    if size > LARGEST || super::secret(p) {
        return None;
    }
    let r = super::read(p).ok()?;
    // Packed code: a few lines of many thousand characters.
    let packed = r.text.len() > 20_000 && r.text.lines().count() * 1_000 < r.text.len();
    let shown = p.strip_prefix(".").unwrap_or(p);
    (!r.binary && !packed).then(|| source(shown, &r.text))
}

impl Asked {
    /// The lines of a definition with its comment, and the constants it uses.
    fn whole(&mut self, at: usize, k: usize) {
        let s = &self.sources[at];
        let d = &s.defs[k];
        let mut text = format!("== {}:{}-{}\n", s.label, d.doc + 1, d.to + 1);
        let long = d.to - d.doc >= WHOLE_LINES;
        let to = if long { d.from + 40 } else { d.to };
        for l in &s.lines[d.doc..=to.min(s.lines.len() - 1)] {
            text.push_str(&super::short(l, 400));
            text.push('\n');
        }
        if long {
            text.push_str(&format!("… to line {}; in it:\n", d.to + 1));
            for i in s.defs.iter().filter(|i| i.from > d.from && i.to <= d.to) {
                text.push_str(&format!(
                    "{}-{} {}\n",
                    i.from + 1,
                    i.to + 1,
                    head(&s.lines, i, 130)
                ));
            }
        }
        self.told.insert((at, k));
        self.out.push_str(&text);
        self.constants(at, &text);
    }

    /// The values of the constants that stand in `text`, each once.
    fn constants(&mut self, at: usize, text: &str) {
        let mut seen: HashSet<&str> = HashSet::new();
        for w in text.split(|c| !is_word(c)) {
            let constant = w.len() > 2
                && w.starts_with(|c: char| c.is_ascii_uppercase())
                && w.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_');
            if !constant || !seen.insert(w) {
                continue;
            }
            let find = |own: bool| -> Vec<(usize, usize)> {
                let of = |(i, s): (usize, &Source)| -> Vec<(usize, usize)> {
                    let is = |d: &Def| VALUES.contains(&d.kind) && d.name == w && d.to < d.from + 8;
                    (0..s.defs.len()).filter(|k| is(&s.defs[*k])).map(|k| (i, k)).collect()
                };
                self.sources
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| !own || *i == at)
                    .flat_map(of)
                    .collect()
            };
            let mut found = find(true);
            if found.is_empty() {
                found = find(false);
            }
            if let [(i, k)] = found[..] {
                if self.told.insert((i, k)) {
                    let (s, d) = (&self.sources[i], &self.sources[i].defs[k]);
                    let value: Vec<&str> = s.lines[d.from..=d.to].iter().map(|l| l.trim()).collect();
                    self.out.push_str(&format!(
                        "-- {}:{} {}\n",
                        s.label,
                        d.from + 1,
                        super::short(&value.join(" "), 200)
                    ));
                }
            }
        }
    }

    fn name(&mut self, asked: &str) -> bool {
        let dotted = asked.replace("::", ".");
        let mut parts = dotted.rsplit('.');
        let (name, of) = (parts.next().unwrap_or(asked), parts.next());
        let mut found: Vec<(usize, usize)> = Vec::new();
        for (i, s) in self.sources.iter().enumerate() {
            for (k, d) in s.defs.iter().enumerate() {
                let holder = |h: &str| {
                    s.defs
                        .iter()
                        .any(|o| o.name == h && o.from < d.from && d.from <= o.to)
                };
                let inside = found
                    .iter()
                    .any(|(a, b)| *a == i && s.defs[*b].from <= d.from && d.to <= s.defs[*b].to);
                if d.name == name && d.kind != "impl" && !inside && of.is_none_or(holder) {
                    found.push((i, k));
                }
            }
        }
        if found.is_empty() && of.is_some() {
            return self.name(name);
        }
        if found.is_empty() {
            // `exports.add = function addTwo(..) {`
            let own = format!("function {name}(");
            for (i, s) in self.sources.iter().enumerate() {
                let set = |k: &usize| s.lines[s.defs[*k].from].contains(&own);
                found.extend((0..s.defs.len()).filter(set).map(|k| (i, k)));
            }
        }
        let room = |s: &Self| s.out.len() < ROOM;
        for (n, (i, k)) in found.iter().enumerate() {
            if self.told.contains(&(*i, *k)) {
                continue;
            }
            if n < 6 && room(self) {
                self.whole(*i, *k);
            } else {
                let (s, d) = (&self.sources[*i], &self.sources[*i].defs[*k]);
                let line = format!("{}:{}-{} {}\n", s.label, d.from + 1, d.to + 1, head(&s.lines, d, 130));
                self.out.push_str(&line);
            }
        }
        // The lines that say the name, with the function each stands in.
        let mut uses: Vec<(usize, usize, String)> = Vec::new();
        let mut tests: BTreeMap<&str, usize> = BTreeMap::new();
        for (i, s) in self.sources.iter().enumerate() {
            for (n, l) in s.lines.iter().enumerate() {
                let within = |(a, k): &(usize, usize)| {
                    *a == i && s.defs[*k].doc <= n && n <= s.defs[*k].to
                };
                if !says(l, name) || is_comment(l) || found.iter().any(within) {
                    continue;
                }
                let holds = |d: &&Def| {
                    d.from <= n
                        && n <= d.to
                        && (d.kind == "fn"
                            || FUNCTIONS.contains(&d.kind)
                            || ["impl", "class"].contains(&d.kind)
                            || (VALUES.contains(&d.kind) && d.to > d.from + 1))
                };
                let around: Vec<&Def> = s.defs.iter().filter(holds).collect();
                if s.test || around.last().is_some_and(|d| d.test) {
                    *tests.entry(&s.label).or_default() += 1;
                    continue;
                }
                let names: Vec<&str> = around.iter().map(|d| d.name.as_str()).collect();
                uses.push((i, n, names.join(".")));
            }
        }
        if found.is_empty() && uses.is_empty() && tests.is_empty() {
            self.out.push_str(&format!(
                "{asked}: is not there: no file, and no source file here says this name\n"
            ));
            return false;
        }
        let none = match found.is_empty() {
            true => " (it is not defined here)",
            false => "",
        };
        let mut text = format!("== {name} is used in {} lines{none}\n", uses.len());
        let mut last = usize::MAX;
        for (i, n, names) in uses.iter().take(USES) {
            let s = &self.sources[*i];
            if last != *i {
                text.push_str(&format!("{}\n", s.label));
                last = *i;
            }
            let at = if names.is_empty() { "-" } else { names };
            text.push_str(&format!(
                " {} in {at}: {}\n",
                n + 1,
                super::short(s.lines[*n].trim(), 110)
            ));
        }
        if uses.len() > USES {
            text.push_str(&format!(" … {} more: name a folder\n", uses.len() - USES));
        }
        if !tests.is_empty() {
            let all: Vec<String> = tests.iter().take(8).map(|(p, n)| format!("{p} ({n})")).collect();
            text.push_str(&format!("in tests: {}\n", all.join(", ")));
        }
        self.out.push_str(&text);
        true
    }

    /// The definitions named among the words, when one of them can only be a name (`parse_qs`,
    /// `CssError`). `false`: there is none.
    fn names_in(&mut self, question: &str) -> bool {
        let defined = |w: &&str| {
            let mut defs = self.sources.iter().filter(|s| !s.test).flat_map(|s| &s.defs);
            defs.any(|d| d.name == **w && !d.test && !VALUES.contains(&d.kind))
        };
        let names: Vec<&str> = question
            .split(|c| !is_word(c))
            .filter(|w| w.len() > 2)
            .filter(defined)
            .take(5)
            .collect();
        let only_a_name = |w: &&str| {
            let inner = w.trim_matches('_');
            inner.contains('_') || inner.chars().skip(1).any(char::is_uppercase)
        };
        if !names.iter().any(only_a_name) {
            return false;
        }
        for name in names {
            self.name(name);
        }
        true
    }

    /// The lines that say these words just so, else those that say all of them, each with
    /// what stands around it. `false`: there are none, or too many to mean a place.
    fn says(&mut self, question: &str) -> bool {
        let just = question.trim();
        let low = just.to_lowercase();
        let mut asked = stems(question);
        asked.sort();
        asked.dedup();
        type Test<'a> = Box<dyn Fn(&str) -> bool + 'a>;
        let mut ways: Vec<Test> = vec![
            Box::new(|l: &str| l.contains(just)),
            Box::new(|l: &str| l.to_lowercase().contains(&low)),
        ];
        if asked.len() > 2 {
            ways.push(Box::new(|l: &str| {
                let said = stems(l);
                asked.iter().all(|w| said.contains(w))
            }));
        }
        let mut hits: Vec<(usize, usize)> = Vec::new();
        for way in ways {
            for (i, s) in self.sources.iter().enumerate().filter(|(_, s)| !s.test) {
                let lines = s.lines.iter().enumerate().filter(|(_, l)| way(l.as_str()));
                hits.extend(lines.map(move |(n, _)| (i, n)));
            }
            if !hits.is_empty() {
                break;
            }
        }
        if hits.is_empty() || hits.len() > 30 {
            return false;
        }
        self.out
            .push_str(&format!("{} lines say: {just}\n", hits.len()));
        let mut shown: Vec<(usize, usize, usize)> = Vec::new();
        let mut room = 110_usize;
        for (n, (i, at)) in hits.iter().enumerate() {
            if shown.iter().any(|(a, from, to)| a == i && from <= at && at <= to) {
                continue;
            }
            let s = &self.sources[*i];
            let around: Vec<&Def> = s
                .defs
                .iter()
                .filter(|d| d.doc <= *at && *at <= d.to && !["impl", "mod"].contains(&d.kind))
                .collect();
            let names: Vec<&str> = around.iter().map(|d| d.name.as_str()).collect();
            let names = match names.is_empty() {
                true => String::new(),
                false => format!(" in {}", names.join(".")),
            };
            if n >= 6 || room == 0 || self.out.len() > ROOM {
                let line = super::short(s.lines[*at].trim(), 130);
                self.out
                    .push_str(&format!("{}:{}{names}: {line}\n", s.label, at + 1));
                continue;
            }
            // The whole function when it is short, else the lines next to it.
            let (from, to) = match around.iter().find(|d| d.to - d.doc < 45) {
                Some(d) => (d.doc, d.to),
                None => (at.saturating_sub(8), (at + 8).min(s.lines.len() - 1)),
            };
            // What stands above already is not said again.
            let above = shown.iter().filter(|(a, _, to)| a == i && to < at);
            let from = above.map(|(_, _, to)| to + 1).max().unwrap_or(0).max(from);
            let mut text = format!("== {}:{}-{}{names}\n", s.label, from + 1, to + 1);
            for l in &s.lines[from..=to] {
                text.push_str(&super::short(l, 400));
                text.push('\n');
            }
            shown.push((*i, from, to));
            room = room.saturating_sub(to - from + 1);
            self.out.push_str(&text);
            self.constants(*i, &text);
        }
        true
    }

    /// The functions whose name, comment and body hold the rarest of these words most often
    /// (BM25, a word of the name or the comment counting for five).
    fn words(&mut self, question: &str) -> bool {
        let asked: Vec<String> = {
            let mut w = stems(question);
            w.sort();
            w.dedup();
            w
        };
        struct Doc {
            at: (usize, usize),
            hits: Vec<f64>,
            size: f64,
        }
        let mut docs: Vec<Doc> = Vec::new();
        for (i, s) in self.sources.iter().enumerate().filter(|(_, s)| !s.test) {
            let about: Vec<&str> = std::iter::once(s.label.as_str())
                .chain(s.lines.iter().take(40).map(String::as_str).filter(|l| is_comment(l)))
                .collect();
            let about: HashSet<String> = stems(&about.join(" ")).into_iter().collect();
            for (k, d) in s.defs.iter().enumerate() {
                if d.test || ["mod", "impl", "class", "namespace"].contains(&d.kind) {
                    continue;
                }
                let mut hits = vec![0.0; asked.len()];
                let mut size: f64 = 0.0;
                let top = format!("{} {}", d.name, s.lines[d.doc..d.from].join(" "));
                let body = s.lines[d.from..=d.to].join(" ");
                for (text, weight) in [(top, 4.0), (body, 1.0)] {
                    for w in stems(&text) {
                        size += 1.0;
                        if let Ok(n) = asked.binary_search(&w) {
                            hits[n] += weight;
                        }
                    }
                }
                for (n, w) in asked.iter().enumerate() {
                    hits[n] += f64::from(u8::from(about.contains(w)));
                }
                docs.push(Doc {
                    at: (i, k),
                    hits,
                    size: size.max(30.0),
                });
            }
        }
        let all = docs.len() as f64;
        let mean = docs.iter().map(|d| d.size).sum::<f64>() / all.max(1.0);
        let rare: Vec<f64> = (0..asked.len())
            .map(|n| {
                let with = docs.iter().filter(|d| d.hits[n] > 0.0).count() as f64;
                (1.0 + (all - with + 0.5) / (with + 0.5)).ln()
            })
            .collect();
        let score = |d: &Doc| -> f64 {
            let part = |(h, r): (&f64, &f64)| r * h * 2.2 / (h + 1.2 * (0.4 + 0.6 * d.size / mean));
            d.hits.iter().zip(&rare).map(part).sum()
        };
        let mut best: Vec<(f64, (usize, usize))> = docs.iter().map(|d| (score(d), d.at)).collect();
        best.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
        let top = best.first().map_or(0.0, |b| b.0);
        if top <= 0.0 {
            self.out
                .push_str(&format!("no function here says any of: {question}\n"));
            return false;
        }
        self.out
            .push_str("the functions nearest to these words, the first ones whole:\n");
        let mut room = 170;
        for (n, (v, (i, k))) in best.into_iter().take(12).enumerate() {
            let d = &self.sources[i].defs[k];
            let size = d.to - d.doc + 1;
            if n < 4 && size <= 130.min(room) && v > top * 0.6 && !self.told.contains(&(i, k)) {
                room -= size;
                self.whole(i, k);
            } else if v > top * 0.45 {
                let s = &self.sources[i];
                let line = format!("{}:{}-{} {}\n", s.label, d.from + 1, d.to + 1, head(&s.lines, d, 130));
                self.out.push_str(&line);
            }
        }
        true
    }
}

/// Whether `line` says `name` as a word of its own.
fn says(line: &str, name: &str) -> bool {
    line.match_indices(name).any(|(at, _)| {
        !line[..at].ends_with(is_word) && !line[at + name.len()..].starts_with(is_word)
    })
}

/// The words of a text without their endings: `closestName` and `closes` give `closest`,
/// `nam` and `clos`.
pub(super) fn stems(text: &str) -> Vec<String> {
    let mut words: Vec<String> = Vec::new();
    let mut word = String::new();
    let mut low = false;
    for c in text.chars().chain([' ']) {
        let ends = !c.is_alphanumeric() || (low && c.is_uppercase());
        if ends && !word.is_empty() {
            let mut w = std::mem::take(&mut word);
            let digits = w.chars().all(|c| c.is_ascii_digit());
            if digits || w.chars().count() >= 3 {
                for end in ["ing", "ed", "es", "s"] {
                    if w.len() >= end.len() + 3 && w.ends_with(end) {
                        w.truncate(w.len() - end.len());
                        break;
                    }
                }
                words.push(w.trim_end_matches('e').to_string());
            }
        }
        if c.is_alphanumeric() {
            word.extend(c.to_lowercase());
        }
        low = c.is_lowercase();
    }
    words
}

/// The lines of the definition `name` (`total`, `Cart.total`), decorators included, for
/// `ahsare edit`: the first one and the one after the last.
pub(crate) fn place(
    p: &Path,
    lines: &[String],
    name: &str,
) -> std::result::Result<(usize, usize), String> {
    let ext = extension(p);
    let defs = definitions(lines, &ext);
    let dotted = name.replace("::", ".");
    let (of, last) = dotted.rsplit_once('.').unwrap_or(("", dotted.as_str()));
    let holder = of.rsplit('.').next().unwrap_or("");
    let held = |d: &Def| {
        defs.iter()
            .any(|o| o.name == holder && o.from < d.from && d.from <= o.to)
    };
    let mut found: Vec<&Def> = defs.iter().filter(|d| d.name == last).collect();
    if found.iter().any(|d| held(d)) {
        found.retain(|d| held(d));
    }
    // The outermost one is meant; a type is meant with what is implemented for it.
    let least = found.iter().map(|d| d.depth).min().unwrap_or(0);
    found.retain(|d| d.depth == least);
    let above = |d: &Def| {
        let mut from = d.from;
        while from > 0 && depth_of(&lines[from - 1]) == d.depth {
            let l = lines[from - 1].trim_start();
            if !l.starts_with('@') && !l.starts_with("#[") {
                break;
            }
            from -= 1;
        }
        from
    };
    match found.as_slice() {
        [] => {
            let at = lines.iter().position(|l| {
                let word = first_word(l);
                word == name && l[word.len()..].trim_start().starts_with([':', '='])
            });
            if let Some(at) = at {
                return Ok((at, end_of(lines, at, 0, "const", &ext) + 1));
            }
            let mut names: Vec<&str> = Vec::new();
            for d in defs.iter().filter(|d| !d.test) {
                if !names.contains(&d.name.as_str()) {
                    names.push(&d.name);
                }
            }
            Err(match names.is_empty() {
                true => format!("has no definition `{name}`: leave the name out"),
                false => format!(
                    "has no definition `{name}`; it has {}",
                    super::short(&names.join(", "), 300)
                ),
            })
        }
        [one] => Ok((above(one), one.to + 1)),
        [first, .., end] if found.iter().any(|d| d.kind == "impl") => {
            Ok((above(first), end.to + 1))
        }
        many => Err(format!(
            "has `{last}` {} times (lines {}): name it with what holds it, as `Class.{last}`",
            many.len(),
            many.iter()
                .map(|d| (d.from + 1).to_string())
                .collect::<Vec<_>>()
                .join(", ")
        )),
    }
}

/// The functions of `new` that take something else than in `old`, and those that are gone
/// (`true`).
pub(crate) fn other_heads(p: &Path, old: &str, new: &str) -> Vec<(String, bool)> {
    let heads = |text: &str| {
        let lines: Vec<String> = text.lines().map(str::to_string).collect();
        let mut heads: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for d in definitions(&lines, &extension(p)) {
            if FUNCTIONS.contains(&d.kind) {
                let head = head(&lines, &d, 2_000);
                heads.entry(d.name).or_default().push(head);
            }
        }
        heads
    };
    let (old, new) = (heads(old), heads(new));
    old.iter()
        .filter(|(name, head)| new.get(*name) != Some(*head) && !name.starts_with("__"))
        .map(|(name, _)| (name.clone(), !new.contains_key(name)))
        .collect()
}

/// The places in the source at or below `root` that call each of `names`: `src/a.py:12`.
pub(crate) fn callers(root: &Path, names: &[&str]) -> Vec<Vec<String>> {
    let (mut found, mut count) = (Vec::new(), 0);
    walk(root, &mut found, &mut count);
    let mut calls = vec![Vec::new(); names.len()];
    for f in found.into_iter().flat_map(|(_, f)| f).filter(|f| is_source(f)) {
        let Some(s) = opened(&f) else { continue };
        for (n, line) in s.lines.iter().enumerate() {
            if is_comment(line) {
                continue;
            }
            for (name, calls) in names.iter().zip(&mut calls) {
                let called = line.match_indices(name).any(|(at, _)| {
                    let before = line[..at].trim_end();
                    !line[..at].ends_with(is_word)
                        && line[at + name.len()..].starts_with('(')
                        && !FUNCTIONS.iter().any(|f| before.ends_with(f))
                });
                if called && !s.defs.iter().any(|d| d.from == n && d.name == **name) {
                    calls.push(format!("{}:{}", s.label, n + 1));
                }
            }
        }
    }
    calls
}
