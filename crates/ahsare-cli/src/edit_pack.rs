//! Encode an approved replacement. Use the actual edit engine as a read-only
//! check before emitting anything. A later apply still needs the same source.
use super::{change, opened, read_changes, CliError, Result};
use std::io::{Read, Write};
use std::path::{Component, Path};

const MAX_BYTES: u64 = 4 * 1024 * 1024;
const MAX_SPAN: usize = 32;

fn error(reason: &str) -> CliError {
    CliError::Diagnostic(format!("E_PACK {reason}"))
}

/// Expand left one line at a time until the old span occurs exactly once.
fn unique_start(lines: &[&str], start: usize, end: usize) -> Result<usize> {
    let keys: Vec<_> = lines.iter().map(|line| line.trim()).collect();
    let mut places: Vec<_> = keys
        .windows(end - start)
        .enumerate()
        .filter_map(|(i, part)| (part == &keys[start..end]).then_some(i))
        .collect();
    let mut left = start;
    while places.len() > 1 {
        if left == 0 || start - left == MAX_SPAN {
            return Err(error("ambiguous"));
        }
        left -= 1;
        let offset = start - left;
        places.retain(|&i| i >= offset && keys[i - offset] == keys[left]);
    }
    Ok(left)
}

pub(super) fn run(name: &str) -> Result<()> {
    let path = Path::new(name);
    if name.trim() != name
        || name.chars().any(char::is_control)
        || path
            .components()
            .any(|c| !matches!(c, Component::Normal(_) | Component::CurDir))
        || !path.is_file()
        || path.metadata()?.len() > MAX_BYTES
    {
        return Err(error("source"));
    }
    let mut file = opened(path).map_err(|why| error(&why))?;
    let mut wanted = String::new();
    std::io::stdin()
        .lock()
        .take(MAX_BYTES + 1)
        .read_to_string(&mut wanted)?;
    if wanted.len() as u64 > MAX_BYTES
        || wanted.contains('\0')
        || file.was.as_ref().is_none_or(|s| s.contains('\0'))
    {
        return Err(error("input"));
    }
    let mut before: Vec<_> = file.lines.iter().map(|(line, _)| line.as_str()).collect();
    let mut after: Vec<_> = wanted
        .split('\n')
        .map(|s| s.strip_suffix('\r').unwrap_or(s))
        .collect();
    if before.len().max(after.len()) > 200_000 {
        return Err(error("line count"));
    }
    // The edit engine keeps a trailing newline as a sentinel outside its search range.
    if file.was.as_ref().is_some_and(|s| s.ends_with('\n')) != wanted.ends_with('\n') {
        return Err(error("line ending"));
    }
    if wanted.ends_with('\n') {
        before.pop();
        after.pop();
    }
    let start = before.iter().zip(&after).take_while(|(a, b)| a == b).count();
    let suffix = before[start..]
        .iter()
        .rev()
        .zip(after[start..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let end = before.len() - suffix;
    let new_end = after.len() - suffix;
    if start == end && start == new_end {
        return Err(error("unchanged"));
    }
    if end.max(new_end) - start > MAX_SPAN {
        return Err(error("span"));
    }
    // A pure insertion needs an existing anchor. At the beginning only the
    // following row is available. Elsewhere prefer the preceding context.
    let (anchor, right) = match (start == end, start) {
        (true, 0) => (0, 1),
        (true, _) => (start - 1, end),
        _ => (start, end),
    };
    let left = unique_start(&before, anchor, right)?;
    if start - left > MAX_SPAN {
        return Err(error("ambiguous"));
    }
    if before[left..right].iter().any(|s| s.trim() == "...") {
        return Err(error("reserved line"));
    }
    let mut payload = format!("@ {name}\n");
    for (sign, lines) in [
        ('=', &before[left..start]),
        ('-', &before[start..end]),
        ('+', &after[start..new_end]),
        ('=', &before[end..right]),
    ] {
        for line in lines {
            payload.push(sign);
            payload.push(' ');
            payload.push_str(line);
            payload.push('\n');
        }
    }
    let mut failures = Vec::new();
    let parts = read_changes(&payload, &mut failures);
    let [part] = parts.as_slice() else {
        return Err(error("target"));
    };
    if part.file != path || part.name.is_some() {
        return Err(error("target"));
    }
    change(&mut file, part, &mut Vec::new(), &mut failures);
    if !failures.is_empty() || file.text() != wanted {
        return Err(error("round trip"));
    }
    std::io::stdout().lock().write_all(payload.as_bytes())?;
    Ok(())
}
