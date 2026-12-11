//! Canonical source code formatter for the bilingual Ahsare language.

/// Formats Ahsare source code with canonical 4-space indentation, clean blank lines,
/// trimmed trailing whitespace, and a single trailing newline.
pub fn format_source(source: &str) -> String {
    let mut out_lines: Vec<String> = Vec::new();
    let mut raw_stack: Vec<usize> = vec![0];
    let mut expect_indent = false;
    let mut pending_blank = false;
    let mut paren_depth: usize = 0;
    let mut cont_base_indent: Option<usize> = None;

    for raw_line in source.split('\n') {
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        let trimmed_end = line.trim_end();
        let trimmed = trimmed_end.trim_start();

        if trimmed.is_empty() {
            if !out_lines.is_empty() {
                pending_blank = true;
            }
            continue;
        }

        if pending_blank {
            out_lines.push(String::new());
            pending_blank = false;
        }

        let raw_indent = measure_indent(trimmed_end);

        if paren_depth > 0 {
            let base = cont_base_indent.unwrap_or_else(|| (raw_stack.len() - 1) * 4);
            let norm_indent = if is_closing_delim_start(trimmed) {
                base
            } else {
                base + 4
            };
            out_lines.push(format!(
                "{}{}",
                " ".repeat(norm_indent),
                compact_numbers(trimmed)
            ));
            paren_depth = update_paren_depth(trimmed, paren_depth);
            if paren_depth == 0 {
                cont_base_indent = None;
                expect_indent = code_ends_with_colon(trimmed);
            }
            continue;
        }

        let is_comment = trimmed.starts_with('#') || trimmed.starts_with("//");
        let norm_level = if is_comment {
            if expect_indent && raw_indent > *raw_stack.last().unwrap_or(&0) {
                raw_stack.len()
            } else {
                find_comment_level(&raw_stack, raw_indent)
            }
        } else {
            if expect_indent {
                let top = *raw_stack.last().unwrap_or(&0);
                if raw_indent > top {
                    raw_stack.push(raw_indent);
                }
                expect_indent = false;
            }
            while raw_stack.len() > 1 && raw_indent < *raw_stack.last().unwrap_or(&0) {
                raw_stack.pop();
            }
            if raw_indent > *raw_stack.last().unwrap_or(&0) {
                raw_stack.push(raw_indent);
            }
            // Dedent `else:` / `değilse:` / `elif` / `else if` if raw indent equals current level
            if is_else_or_elif(trimmed)
                && raw_stack.len() > 1
                && raw_indent < *raw_stack.last().unwrap_or(&0)
            {
                raw_stack.pop();
            }
            raw_stack.len() - 1
        };

        let norm_indent = norm_level * 4;
        let text = if is_comment {
            trimmed.to_string()
        } else {
            compact_numbers(trimmed)
        };
        out_lines.push(format!("{}{}", " ".repeat(norm_indent), text));

        if !is_comment {
            let next_depth = update_paren_depth(trimmed, 0);
            if next_depth > 0 {
                paren_depth = next_depth;
                cont_base_indent = Some(norm_indent);
                expect_indent = false;
            } else {
                expect_indent = code_ends_with_colon(trimmed);
            }
        }
    }

    if out_lines.is_empty() {
        return String::new();
    }

    let mut result = out_lines.join("\n");
    result.push('\n');
    result
}

fn measure_indent(line: &str) -> usize {
    let mut indent = 0usize;
    for ch in line.chars() {
        match ch {
            ' ' => indent += 1,
            '\t' => indent += 4,
            _ => break,
        }
    }
    indent
}

fn find_comment_level(raw_stack: &[usize], raw_indent: usize) -> usize {
    for (idx, &level_indent) in raw_stack.iter().enumerate().rev() {
        if raw_indent >= level_indent {
            return idx;
        }
    }
    0
}

fn is_else_or_elif(trimmed: &str) -> bool {
    trimmed.starts_with("else:")
        || trimmed.starts_with("else ")
        || trimmed.starts_with("elif ")
        || trimmed.starts_with("değilse:")
        || trimmed.starts_with("değilse ")
}

fn is_closing_delim_start(trimmed: &str) -> bool {
    trimmed.starts_with(')') || trimmed.starts_with(']') || trimmed.starts_with('}')
}

/// Lexical state of the formatter's single-line scanner, mirroring the lexer's string rules.
#[derive(Copy, Clone)]
enum ScanState {
    Code,
    /// Inside a string literal, outside any `{...}` interpolation.
    Str,
    /// Inside a `{...}` interpolation of a string, with the current brace nesting.
    Interp(usize),
    /// Inside a nested string literal within an interpolation (braces and parentheses there are
    /// plain text); the payload is the enclosing interpolation's brace nesting.
    NestedStr(usize),
    /// Inside a single-quoted raw string (`'...'`, no escapes, no interpolation); the payload
    /// is the interpolation brace nesting to return to, `None` in plain code.
    Raw(Option<usize>),
}

/// Scans one source line, starting at bracket depth `depth`. Returns the bracket depth at the
/// end of the line (brackets inside strings and interpolations are ignored) and the byte offset
/// where a trailing `#` / `//` comment starts (or the line length if there is none).
fn scan_line(line: &str, mut depth: usize) -> (usize, usize) {
    let bytes = line.as_bytes();
    let mut state = ScanState::Code;
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        match state {
            ScanState::Code => match b {
                b'"' => state = ScanState::Str,
                b'\'' => state = ScanState::Raw(None),
                b'(' | b'[' | b'{' => depth += 1,
                b')' | b']' | b'}' => depth = depth.saturating_sub(1),
                b'#' => return (depth, i),
                b'/' if i + 1 < bytes.len() && bytes[i + 1] == b'/' => return (depth, i),
                _ => {}
            },
            ScanState::Str => match b {
                b'\\' => i += 1,
                b'"' => state = ScanState::Code,
                b'{' => state = ScanState::Interp(1),
                _ => {}
            },
            ScanState::Interp(braces) => match b {
                b'"' => state = ScanState::NestedStr(braces),
                b'\'' => state = ScanState::Raw(Some(braces)),
                b'{' => state = ScanState::Interp(braces + 1),
                b'}' => {
                    state = if braces <= 1 {
                        ScanState::Str
                    } else {
                        ScanState::Interp(braces - 1)
                    }
                }
                _ => {}
            },
            ScanState::NestedStr(braces) => match b {
                b'\\' => i += 1,
                b'"' => state = ScanState::Interp(braces),
                _ => {}
            },
            ScanState::Raw(back) => {
                if b == b'\'' {
                    state = back.map_or(ScanState::Code, ScanState::Interp);
                }
            }
        }
        i += 1;
    }
    (depth, line.len())
}

/// Drops the space between a comma and a number literal (`[5,2,9]`, `f(x,-1)`) in code,
/// strings and comments excepted. `o200k_base` and `cl100k_base` have no tokens that join a
/// space with a digit, so `, 5` costs one token more than `,5`.
fn compact_numbers(line: &str) -> String {
    let bytes = line.as_bytes();
    let code_end = scan_line(line, 0).1;
    let mut out = String::with_capacity(line.len());
    let mut state = ScanState::Code;
    let mut i = 0usize;
    let mut last = 0usize;
    while i < code_end {
        let b = bytes[i];
        let in_code = matches!(state, ScanState::Code | ScanState::Interp(_));
        if in_code && b == b',' && bytes.get(i + 1) == Some(&b' ') {
            let mut j = i + 2;
            if bytes.get(j) == Some(&b'-') {
                j += 1;
            }
            if bytes.get(j).is_some_and(u8::is_ascii_digit) {
                out.push_str(&line[last..=i]);
                last = i + 2;
            }
        }
        state = match state {
            ScanState::Code => match b {
                b'"' => ScanState::Str,
                b'\'' => ScanState::Raw(None),
                _ => ScanState::Code,
            },
            ScanState::Str => match b {
                b'\\' => {
                    i += 1;
                    ScanState::Str
                }
                b'"' => ScanState::Code,
                b'{' => ScanState::Interp(1),
                _ => ScanState::Str,
            },
            ScanState::Interp(braces) => match b {
                b'"' => ScanState::NestedStr(braces),
                b'\'' => ScanState::Raw(Some(braces)),
                b'{' => ScanState::Interp(braces + 1),
                b'}' if braces <= 1 => ScanState::Str,
                b'}' => ScanState::Interp(braces - 1),
                _ => ScanState::Interp(braces),
            },
            ScanState::NestedStr(braces) => match b {
                b'\\' => {
                    i += 1;
                    ScanState::NestedStr(braces)
                }
                b'"' => ScanState::Interp(braces),
                _ => ScanState::NestedStr(braces),
            },
            ScanState::Raw(back) if b == b'\'' => back.map_or(ScanState::Code, ScanState::Interp),
            raw @ ScanState::Raw(_) => raw,
        };
        i += 1;
    }
    out.push_str(&line[last..]);
    out
}

fn strip_trailing_comment(line: &str) -> &str {
    &line[..scan_line(line, 0).1]
}

/// `true` when the line opens an indented block: it ends with `:`, or it is a function head
/// `[fn] name(...) =` followed by a case list.
fn code_ends_with_colon(line: &str) -> bool {
    let code = strip_trailing_comment(line).trim_end();
    if code.ends_with(':') {
        return true;
    }
    let Some(head) = code.strip_suffix('=') else {
        return false;
    };
    if head.ends_with(['=', '!', '<', '>', '+', '-', '*', '/', '%']) {
        return false;
    }
    let head = head.trim_end();
    if head.starts_with("fn ") || head.starts_with("işlev ") {
        return true;
    }
    let Some(open) = head.find('(') else {
        return false;
    };
    let name = &head[..open];
    !name.is_empty()
        && name.chars().all(|c| c.is_alphanumeric() || c == '_')
        && (head.ends_with(')') || head.contains("->"))
}

fn update_paren_depth(line: &str, depth: usize) -> usize {
    scan_line(line, depth).0
}
