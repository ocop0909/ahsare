//! `ahsare slim` (docs/DESIGN_V95.md): an agent reads its instruction file again with every
//! step. The long notes of that file move to files of their own; one line of each stays
//! behind, which says what the note is about and where it is.

use crate::commands::{CliError, Result};
use crate::way_back;
use ahsare_lang::disk;
use std::path::{Path, PathBuf};

/// The folder of the notes, beside the instruction file.
const NOTES: &str = "agent-notes";
/// An item of a list shorter than this stays where it is.
const LONG: usize = 420;
/// What stays of a note: its first words, and names from the rest of it.
const HEAD: usize = 230;
const NAMES: usize = 14;

const INTRO: &str = "> A line that starts with `[note N]` holds the first words of a longer note, `agent-notes/N.md`. Before you work on its subject or answer about it, read that file. To find a word in all of them: `grep -il word agent-notes/*.md`.";

/// The first `most` characters.
fn cut(s: &str, most: usize) -> &str {
    s.char_indices().nth(most).map_or(s, |(i, _)| &s[..i])
}

fn indent(line: &str) -> usize {
    line.len() - line.trim_start_matches([' ', '\t']).len()
}

/// The text of a list item's first line.
fn item(line: &str) -> Option<&str> {
    let t = line.trim_start_matches([' ', '\t']);
    t.strip_prefix("- ").or_else(|| t.strip_prefix("* "))
}

/// Whether a line opens or closes a block of code.
fn fence(line: &str) -> bool {
    let t = line.trim_start();
    t.starts_with("```") || t.starts_with("~~~")
}

/// An order is not put where it may go unread; a file named with `@` is loaded only from
/// the instruction file itself.
fn stays(block: &str) -> bool {
    block
        .split(|c: char| !c.is_alphanumeric())
        .any(|w| matches!(w, "NEVER" | "ALWAYS" | "MUST" | "ASLA"))
        || block.lines().any(|l| {
            let l = item(l).unwrap_or(l).trim_start();
            l.starts_with('@')
        })
}

/// The line that stays behind.
fn index_line(block: &str, n: usize) -> String {
    let first = block.lines().next().unwrap_or("");
    let lead = &first[..indent(first)];
    let body = item(first).unwrap_or(first).replace("**", "");
    let mut head = String::new();
    // Whole sentences, until there are enough of them to know the subject by.
    for part in body.trim_end().split_inclusive(". ") {
        if head.chars().count() > 150 {
            break;
        }
        head.push_str(part);
    }
    let head = cut(head.trim_end(), HEAD);
    let mut names: Vec<&str> = Vec::new();
    // What stands between single back-quotes: every second piece of a line.
    for line in block.lines() {
        for code in line.split('`').skip(1).step_by(2) {
            let last = code.split_whitespace().next_back().unwrap_or("");
            let name = last.trim_end_matches('/').rsplit('/').next().unwrap_or("");
            let size = name.chars().count();
            if (4..=60).contains(&size) && !names.contains(&name) && !head.contains(name) {
                names.push(name);
            }
        }
    }
    names.truncate(NAMES);
    let also = if names.is_empty() {
        String::new()
    } else {
        format!(" (also: {})", names.join(", "))
    };
    format!("{lead}- [note {n}] {head}{also}")
}

/// The shorter file and the notes taken out of it, numbered from `from`.
fn slim(text: &str, from: usize) -> (String, Vec<String>) {
    let lines: Vec<&str> = text.split('\n').collect();
    let (mut kept, mut notes): (Vec<String>, Vec<String>) = (Vec::new(), Vec::new());
    let (mut i, mut code) = (0, false);
    while i < lines.len() {
        let line = lines[i];
        if fence(line) {
            code = !code;
        }
        let Some(words) = item(line).filter(|_| !code) else {
            kept.push(line.to_string());
            i += 1;
            continue;
        };
        // The item and what stands deeper than it.
        let (depth, mut end, mut inside) = (indent(line), i + 1, false);
        while end < lines.len() {
            let l = lines[end];
            if !inside && (l.trim().is_empty() || indent(l) <= depth) {
                break;
            }
            if fence(l) {
                inside = !inside;
            }
            end += 1;
        }
        let block = lines[i..end].join("\n");
        if block.chars().count() > LONG && !words.starts_with("[note ") && !stays(&block) {
            let short = index_line(&block, from + notes.len());
            if short.len() * 10 < block.len() * 8 {
                kept.push(short);
                notes.push(block);
                i = end;
                continue;
            }
        }
        kept.push(line.to_string());
        i += 1;
    }
    let mut out = kept.join("\n");
    if !notes.is_empty() && !text.contains(INTRO) {
        out = format!("{INTRO}\n\n{out}");
    }
    (out, notes)
}

/// One more than the highest number a note has.
fn next_number(dir: &Path) -> usize {
    let names = std::fs::read_dir(dir).into_iter().flatten().flatten();
    names
        .filter_map(|e| e.path().file_stem()?.to_str()?.parse::<usize>().ok())
        .max()
        .map_or(1, |n| n + 1)
}

/// `[file] [--write]`.
pub fn cmd_slim(args: &[String]) -> Result<()> {
    let (mut file, mut write) = (None, false);
    for a in args {
        match a.as_str() {
            "--write" => write = true,
            f if !f.starts_with('-') && file.is_none() => file = Some(PathBuf::from(f)),
            _ => {
                return Err(CliError::InvalidArgs(
                    "slim: ahsare slim [CLAUDE.md | AGENTS.md | <file>] [--write]".into(),
                ))
            }
        }
    }
    let file = file
        .or_else(|| {
            ["CLAUDE.md", "AGENTS.md"]
                .map(PathBuf::from)
                .into_iter()
                .find(|p| p.is_file())
        })
        .ok_or_else(|| {
            CliError::InvalidArgs("slim: no CLAUDE.md or AGENTS.md here: name the file".into())
        })?;
    let failed =
        |p: &Path, e: std::io::Error| CliError::InvalidArgs(format!("slim: {}: {e}", p.display()));
    let text = std::fs::read_to_string(&file).map_err(|e| failed(&file, e))?;
    let dir = file.parent().unwrap_or(Path::new("")).join(NOTES);
    let first = next_number(&dir);
    let (short, notes) = slim(&text, first);
    let (was, is) = (text.chars().count(), short.chars().count());
    if notes.is_empty() || is >= was {
        println!("{}: {was} characters, no long note to move", file.display());
        return Ok(());
    }
    println!(
        "{}: {was} characters -> {is}; {} to {}{}",
        file.display(),
        if notes.len() == 1 {
            "1 note".to_string()
        } else {
            format!("{} notes", notes.len())
        },
        dir.display(),
        std::path::MAIN_SEPARATOR
    );
    println!(
        "Roughly {} tokens less for the agent to read with every step.",
        (was - is) / 3
    );
    if !write {
        for (n, note) in notes.iter().enumerate() {
            let words = item(note).unwrap_or(note).replace("**", "");
            let words = words.lines().next().unwrap_or("");
            println!(
                "  {:>6}  [note {}] {}",
                note.chars().count(),
                first + n,
                cut(words, 90)
            );
        }
        println!(
            "Nothing is written yet: ahsare slim {} --write",
            file.display()
        );
        return Ok(());
    }
    way_back::begin("slim");
    let done = (|| {
        disk::mkdir_all(&dir).map_err(|e| failed(&dir, e))?;
        for (n, note) in notes.iter().enumerate() {
            let p = dir.join(format!("{}.md", first + n));
            disk::write(&p, format!("{note}\n").as_bytes()).map_err(|e| failed(&p, e))?;
        }
        disk::write(&file, short.as_bytes()).map_err(|e| failed(&file, e))
    })();
    if let Some(note) = way_back::finish(done.is_err()) {
        eprintln!("{note}");
    }
    done?;
    println!("Written. `ahsare undo` puts everything back.");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn long(head: &str) -> String {
        format!("- {head}. {}`tools/run.sh`", "More about it. ".repeat(40))
    }

    #[test]
    fn long_notes_move_and_rules_stay() {
        let (a, b) = (long("The first subject"), long("Second"));
        let rule = long("NEVER do this");
        let text = format!("# Title\n\n- short\n{a}\n{rule}\n  {b}\n    - deeper\n\nEnd\n");
        let (out, notes) = slim(&text, 3);
        assert_eq!(notes, [a, format!("  {b}\n    - deeper")]);
        assert!(out.starts_with(INTRO));
        assert!(
            out.contains("\n- [note 3] The first subject. More"),
            "{out}"
        );
        assert!(out.contains("\n  - [note 4] Second. More"), "{out}");
        assert!(out.contains("(also: run.sh)"), "{out}");
        assert!(out.contains(&rule) && out.contains("- short\n") && out.ends_with("\n\nEnd\n"));
        // A second time there is nothing left to do.
        assert_eq!(slim(&out, 5), (out, Vec::new()));
    }

    #[test]
    fn code_and_loaded_files_stay() {
        let text = format!(
            "```\n{}\n```\n{}\n  @more.md\n",
            long("In code"),
            long("Loads")
        );
        assert_eq!(slim(&text, 1), (text, Vec::new()));
        // A block of code inside a note goes with it, blank lines and all.
        let note = format!("{}\n  ```\n\nx\n  ```", long("With code"));
        assert_eq!(slim(&format!("{note}\nafter"), 1).1, [note]);
    }

    #[test]
    fn letters_of_more_than_one_byte() {
        let text = format!("- {}", "ığüşöç ".repeat(200));
        let (out, notes) = slim(&text, 1);
        assert_eq!(notes, [text]);
        assert!(out.chars().count() < INTRO.len() + 300);
    }
}
