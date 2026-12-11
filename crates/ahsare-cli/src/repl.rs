//! Interactive general-purpose Ahsare REPL.

use std::io::{self, BufRead, Write};

use ahsare_lang::{AhsareInterpreter, Value};

/// Outcome of processing a single REPL input or meta-command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReplOutcome {
    /// Continue the REPL loop, optionally printing output text.
    Output(Option<String>),
    /// Diagnostic error text (already formatted), without crashing the session.
    Error(String),
    /// Exit the REPL session (`:quit` / `:exit`).
    Exit,
}

/// Stateful interactive session for evaluating Ahsare definitions, statements, and expressions.
pub struct ReplSession {
    definitions: Vec<String>,
    interp: AhsareInterpreter,
    last_log_idx: usize,
}

impl ReplSession {
    /// Creates a new empty [`ReplSession`].
    pub fn new() -> Result<Self, String> {
        let interp =
            AhsareInterpreter::from_source("").map_err(|e| e.format_diagnostic("<repl>", ""))?;
        Ok(Self {
            definitions: Vec::new(),
            interp,
            last_log_idx: 0,
        })
    }

    /// Evaluates one complete input snippet (single line or multi-line block) or `:command`.
    pub fn eval_input(&mut self, input: &str) -> ReplOutcome {
        let trimmed = input.trim();
        if trimmed.is_empty() {
            return ReplOutcome::Output(None);
        }

        if let Some(cmd) = trimmed.strip_prefix(':') {
            return self.handle_meta_command(cmd.trim());
        }

        if is_top_level_decl(trimmed) {
            return self.eval_top_level_decl(trimmed);
        }

        self.eval_expr_or_stmt(trimmed)
    }

    fn handle_meta_command(&mut self, cmd: &str) -> ReplOutcome {
        match cmd {
            "quit" | "exit" | "q" => ReplOutcome::Exit,
            "help" | "h" => ReplOutcome::Output(Some(
                [
                    "Ahsare REPL commands:",
                    "  :help, :h          Show this help message",
                    "  :vars              List all live session variables",
                    "  :clear             Reset session definitions and state",
                    "  :quit, :exit, :q   Exit the REPL",
                    "",
                    "Tips:",
                    "  - Define variables with `let x = 10` or `var count = 0`",
                    "  - Define functions/models across lines (end header with `:` and finish with an empty line)",
                    "  - Evaluate expressions directly, e.g. `1 + 2 * 3`, `count += 1`, `print(\"hi\")`",
                ]
                .join("\n"),
            )),
            "clear" => match AhsareInterpreter::from_source("") {
                Ok(fresh) => {
                    self.definitions.clear();
                    self.interp = fresh;
                    self.last_log_idx = 0;
                    ReplOutcome::Output(Some("Session cleared.".to_string()))
                }
                Err(e) => ReplOutcome::Error(e.format_diagnostic("<repl>", "")),
            },
            "vars" => {
                let vars = self.interp.vars();
                if vars.is_empty() {
                    return ReplOutcome::Output(Some("(no variables defined)".to_string()));
                }
                let mut lines = Vec::with_capacity(vars.len());
                for (name, val) in vars {
                    let rendered = format_repl_value(val);
                    lines.push(format!("  {name} = {rendered}"));
                }
                ReplOutcome::Output(Some(lines.join("\n")))
            }
            other => ReplOutcome::Error(format!(
                "Unknown REPL command ':{other}'. Type :help for available commands."
            )),
        }
    }

    fn eval_top_level_decl(&mut self, decl: &str) -> ReplOutcome {
        let mut candidate = self.accumulated_source();
        if !candidate.is_empty() {
            candidate.push('\n');
        }
        candidate.push_str(decl);

        if let Err(err) = self.interp.hot_reload_source(&candidate) {
            return ReplOutcome::Error(err.format_diagnostic("<repl>", &candidate));
        }

        self.definitions.push(decl.to_string());

        if let Some(var_name) = extract_declared_var_name(decl) {
            if let Some(val) = self.interp.get_var(&var_name) {
                return ReplOutcome::Output(Some(format!(
                    "{var_name} = {}",
                    format_repl_value(val)
                )));
            }
        }
        ReplOutcome::Output(None)
    }

    fn eval_expr_or_stmt(&mut self, snippet: &str) -> ReplOutcome {
        let mut candidate = self.accumulated_source();
        if !candidate.is_empty() {
            candidate.push_str("\n\n");
        }
        // A one-line expression becomes a value function, so its value is reported as `=> v`
        // (in a block, a value line would print itself instead). Statements such as `y += 8`
        // are not expressions and run in a block.
        let mut as_value = candidate.clone();
        as_value.push_str("fn __repl_eval__() = ");
        as_value.push_str(snippet.trim());
        as_value.push('\n');
        candidate.push_str("fn __repl_eval__():\n");
        for line in snippet.lines() {
            candidate.push_str("    ");
            candidate.push_str(line);
            candidate.push('\n');
        }

        let one_line = snippet.trim().lines().count() == 1;
        if !(one_line && self.interp.hot_reload_source(&as_value).is_ok()) {
            if let Err(err) = self.interp.hot_reload_source(&candidate) {
                return ReplOutcome::Error(err.format_diagnostic("<repl>", &candidate));
            }
        }

        let res = self.interp.eval_fn("__repl_eval__", &[]);
        let new_logs = self.drain_new_logs();

        match res {
            Ok(val) => {
                let mut out_lines = new_logs;
                if val != Value::Unit {
                    out_lines.push(format!("=> {}", format_repl_value(&val)));
                }
                if out_lines.is_empty() {
                    ReplOutcome::Output(None)
                } else {
                    ReplOutcome::Output(Some(out_lines.join("\n")))
                }
            }
            Err(err) => {
                let mut msg = String::new();
                if !new_logs.is_empty() {
                    msg.push_str(&new_logs.join("\n"));
                    msg.push('\n');
                }
                msg.push_str(&err.format_diagnostic("<repl>", &candidate));
                ReplOutcome::Error(msg)
            }
        }
    }

    fn accumulated_source(&self) -> String {
        self.definitions.join("\n")
    }

    fn drain_new_logs(&mut self) -> Vec<String> {
        let logs = self.interp.logs();
        if self.last_log_idx >= logs.len() {
            return Vec::new();
        }
        let slice = logs[self.last_log_idx..].to_vec();
        self.last_log_idx = logs.len();
        slice
    }
}

/// Runs the interactive Ahsare REPL on `stdin`/`stdout`.
pub fn run_repl() -> io::Result<()> {
    let mut session = match ReplSession::new() {
        Ok(s) => s,
        Err(msg) => {
            eprintln!("{msg}");
            return Ok(());
        }
    };

    println!(
        "Ahsare {} REPL (type :help for commands, :quit to exit)",
        env!("CARGO_PKG_VERSION")
    );

    let stdin = io::stdin();
    let mut reader = stdin.lock();
    let mut stdout = io::stdout();

    let mut buffer = String::new();
    let mut in_block = false;

    loop {
        if in_block {
            print!("   ...> ");
        } else {
            print!("ahsare> ");
        }
        stdout.flush()?;

        let mut line = String::new();
        let bytes = reader.read_line(&mut line)?;
        if bytes == 0 {
            if !buffer.trim().is_empty() && handle_outcome(session.eval_input(&buffer)) {
                break;
            }
            println!();
            break;
        }

        let trimmed_end = line.trim_end_matches(['\r', '\n']);

        if in_block {
            if trimmed_end.trim().is_empty() {
                in_block = false;
                let snippet = std::mem::take(&mut buffer);
                if handle_outcome(session.eval_input(&snippet)) {
                    break;
                }
            } else {
                buffer.push_str(trimmed_end);
                buffer.push('\n');
            }
            continue;
        }

        let trimmed = trimmed_end.trim();
        if trimmed.is_empty() {
            continue;
        }

        if trimmed.ends_with(':') && !trimmed.starts_with(':') {
            in_block = true;
            buffer.push_str(trimmed_end);
            buffer.push('\n');
            continue;
        }

        if handle_outcome(session.eval_input(trimmed)) {
            break;
        }
    }

    Ok(())
}

fn handle_outcome(outcome: ReplOutcome) -> bool {
    match outcome {
        ReplOutcome::Output(Some(text)) => {
            println!("{text}");
            false
        }
        ReplOutcome::Output(None) => false,
        ReplOutcome::Error(err) => {
            eprintln!("{err}");
            false
        }
        ReplOutcome::Exit => true,
    }
}

fn format_repl_value(val: &Value) -> String {
    if val.contains_secret() {
        "<secret>".to_string()
    } else {
        val.to_string()
    }
}

fn is_top_level_decl(trimmed: &str) -> bool {
    const PREFIXES: &[&str] = &[
        "fn ",
        "işlev ",
        "islev ",
        "model ",
        "yapı ",
        "yapi ",
        "var ",
        "let ",
        "mut ",
        "sync ",
        "değişken ",
        "degisken ",
        "sabit ",
        "view ",
        "ekran ",
        "sayfa ",
        "page ",
        "route ",
        "rota ",
    ];
    PREFIXES.iter().any(|p| trimmed.starts_with(p))
}

fn extract_declared_var_name(decl: &str) -> Option<String> {
    let mut parts = decl.split_whitespace();
    let first = parts.next()?;
    let ident_part = match first {
        "sync" => {
            let second = parts.next()?;
            if matches!(
                second,
                "var" | "let" | "mut" | "değişken" | "degisken" | "sabit"
            ) {
                parts.next()?
            } else {
                second
            }
        }
        "var" | "let" | "mut" | "değişken" | "degisken" | "sabit" => parts.next()?,
        _ => return None,
    };
    let name = ident_part
        .split([':', '='])
        .next()
        .map(str::trim)
        .filter(|s| !s.is_empty())?;
    Some(name.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repl_session_handles_vars_fns_errors_and_meta_commands() {
        let mut session = ReplSession::new().unwrap();

        assert_eq!(
            session.eval_input("let x = 10"),
            ReplOutcome::Output(Some("x = 10".to_string()))
        );
        assert_eq!(
            session.eval_input("var y = 32"),
            ReplOutcome::Output(Some("y = 32".to_string()))
        );
        assert_eq!(
            session.eval_input("x + y"),
            ReplOutcome::Output(Some("=> 42".to_string()))
        );

        // Mutating live `var` persists across evaluations
        assert_eq!(session.eval_input("y += 8"), ReplOutcome::Output(None));
        assert_eq!(
            session.eval_input("y"),
            ReplOutcome::Output(Some("=> 40".to_string()))
        );

        // Function definition and invocation
        assert_eq!(
            session.eval_input("fn double(n: Int64) -> Int64:\n    return n * 2"),
            ReplOutcome::Output(None)
        );
        assert_eq!(
            session.eval_input("double(21)"),
            ReplOutcome::Output(Some("=> 42".to_string()))
        );

        // :vars lists live variables
        match session.eval_input(":vars") {
            ReplOutcome::Output(Some(text)) => {
                assert!(text.contains("x = 10"));
                assert!(text.contains("y = 40"));
            }
            other => panic!("expected :vars output, got {other:?}"),
        }

        // :help works
        assert!(matches!(
            session.eval_input(":help"),
            ReplOutcome::Output(Some(ref s)) if s.contains(":vars") && s.contains(":clear")
        ));

        // Errors do not crash or corrupt session state
        assert!(matches!(
            session.eval_input("unknown_symbol + 1"),
            ReplOutcome::Error(_)
        ));
        assert_eq!(
            session.eval_input("double(5)"),
            ReplOutcome::Output(Some("=> 10".to_string()))
        );

        // :clear resets state
        assert_eq!(
            session.eval_input(":clear"),
            ReplOutcome::Output(Some("Session cleared.".to_string()))
        );
        assert_eq!(
            session.eval_input(":vars"),
            ReplOutcome::Output(Some("(no variables defined)".to_string()))
        );

        // :quit and :exit return Exit
        assert_eq!(session.eval_input(":quit"), ReplOutcome::Exit);
        assert_eq!(session.eval_input(":exit"), ReplOutcome::Exit);
    }
}
