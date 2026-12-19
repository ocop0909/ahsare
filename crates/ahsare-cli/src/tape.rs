//! Tapes: the tool calls of a run with their answers, kept in a file (docs/DESIGN_V17.md).
//!
//! `ahsare run --tools t.json --record run.tape s.ahs` writes every call the script made and
//! what came back. `ahsare run --replay run.tape s.ahs` runs a script against those answers
//! with no server at all: a reworked script costs no live call, and a script has a test with
//! fixed answers. With `--tools` as well, only the calls the tape does not hold go to the
//! servers.
//!
//! A tape holds the tools of the servers the run started (name, description, arguments,
//! whether it reads), so a replay checks a script against the tools as a live run does, and
//! the calls in the order the script made them. It holds nothing of the tools file: no
//! command, no key from `env`.
//!
//! The file is JSON with one call on a line:
//!
//! ```text
//! {"ahsare_tape":1,"writes":"plan","tools":[{"name":"shop.list_orders","read":true,..}],"calls":[
//! {"tool":"shop.list_orders","args":{"customer":"C1"},"result":[..]},
//! {"tool":"shop.get_notes","args":{"customer":"C99"},"error":"no such customer"}
//! ]}
//! ```

use crate::tools::{Tool, Writes};
use serde_json::{json, Value as J};
use std::collections::HashMap;
use std::path::Path;

/// One call a run made and what it got: the result as JSON, or the message of a call that
/// failed (a failure the script may handle; a run that was stopped records nothing for the
/// call that stopped it).
#[derive(Clone, Debug, PartialEq)]
pub struct TapeCall {
    /// The tool's full name, `server.tool`.
    pub tool: String,
    pub args: J,
    pub answer: Result<J, String>,
}

/// What a tape file holds.
#[derive(Clone, Debug, Default)]
pub struct Tape {
    pub tools: Vec<Tool>,
    pub calls: Vec<TapeCall>,
    /// What the recorded run did with changes; a replay without a tools file does the same
    /// unless `--writes` says otherwise.
    pub writes: Option<Writes>,
}

const FORMAT: u64 = 1;

impl Tape {
    pub fn read(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| format!("cannot read the tape `{}`: {e}", path.display()))?;
        Self::from_text(&text).map_err(|e| format!("tape `{}`: {e}", path.display()))
    }

    pub fn from_text(text: &str) -> Result<Self, String> {
        let root: J = serde_json::from_str(text).map_err(|e| format!("not JSON: {e}"))?;
        match root.get("ahsare_tape").and_then(J::as_u64) {
            Some(FORMAT) => {}
            Some(other) => {
                return Err(format!(
                    "it is format {other}, and this ahsare reads format {FORMAT}; record it again"
                ))
            }
            None => return Err("it is not a tape (`ahsare run --record <file>` writes one)".into()),
        }
        let mut tools = Vec::new();
        for t in root
            .get("tools")
            .and_then(J::as_array)
            .into_iter()
            .flatten()
        {
            let Some((server, name)) = t
                .get("name")
                .and_then(J::as_str)
                .and_then(|n| n.split_once('.'))
            else {
                return Err("a tool in it has no `server.tool` name".into());
            };
            tools.push(Tool {
                server: server.to_string(),
                name: name.to_string(),
                description: t
                    .get("description")
                    .and_then(J::as_str)
                    .unwrap_or("")
                    .to_string(),
                schema: t.get("schema").cloned().unwrap_or(json!({})),
                output: t.get("output").cloned().filter(|o| !o.is_null()),
                read_only: t.get("read").and_then(J::as_bool).unwrap_or(false),
            });
        }
        let mut calls = Vec::new();
        for (at, c) in root
            .get("calls")
            .and_then(J::as_array)
            .into_iter()
            .flatten()
            .enumerate()
        {
            let (Some(tool), Some(args)) = (c.get("tool").and_then(J::as_str), c.get("args"))
            else {
                return Err(format!("call {} in it has no `tool` or no `args`", at + 1));
            };
            let answer = match c.get("error").and_then(J::as_str) {
                Some(message) => Err(message.to_string()),
                None => Ok(c.get("result").cloned().unwrap_or(J::Null)),
            };
            calls.push(TapeCall {
                tool: tool.to_string(),
                args: args.clone(),
                answer,
            });
        }
        let writes = root
            .get("writes")
            .and_then(J::as_str)
            .and_then(Writes::parse);
        Ok(Self {
            tools,
            calls,
            writes,
        })
    }

    /// The file's text: one call on a line, so two tapes compare line by line.
    pub fn to_text(&self) -> String {
        let tools: Vec<J> = self
            .tools
            .iter()
            .map(|t| {
                let mut entry = json!({
                    "name": t.full_name(),
                    "read": t.read_only,
                    "description": t.description,
                    "schema": t.schema,
                });
                if let Some(output) = &t.output {
                    entry["output"] = output.clone();
                }
                entry
            })
            .collect();
        let writes = match self.writes {
            Some(Writes::Allow) => "allow",
            Some(Writes::Deny) => "deny",
            _ => "plan",
        };
        let mut text = format!(
            "{{\"ahsare_tape\":{FORMAT},\"writes\":\"{writes}\",\"tools\":{},\"calls\":[",
            J::Array(tools)
        );
        for (at, call) in self.calls.iter().enumerate() {
            text.push_str(if at == 0 { "\n" } else { ",\n" });
            let line = match &call.answer {
                Ok(result) => json!({"tool": call.tool, "args": call.args, "result": result}),
                Err(message) => json!({"tool": call.tool, "args": call.args, "error": message}),
            };
            text.push_str(&line.to_string());
        }
        text.push_str("\n]}\n");
        text
    }

    pub fn write(&self, path: &Path) -> Result<(), String> {
        std::fs::write(path, self.to_text())
            .map_err(|e| format!("cannot write the tape `{}`: {e}", path.display()))
    }
}

/// The answers of a tape as a running script takes them.
///
/// A call is matched by the tool's full name and its exact arguments, not by its place in
/// the run, so a script that was reworked finds its answers in whatever order it asks. When
/// the tape holds the same call several times (a read, a change, the read again), they are
/// given out in the tape's order, and the last one again to every call after that.
pub struct Replay {
    calls: Vec<TapeCall>,
    /// For a tool and its arguments (canonical JSON text): where its answers are in `calls`,
    /// and how many of them were given out.
    index: HashMap<(String, String), (Vec<usize>, usize)>,
    /// What to call the tape in a message.
    pub name: String,
}

impl Replay {
    pub fn new(tape: &Tape, name: String) -> Self {
        let mut index: HashMap<(String, String), (Vec<usize>, usize)> = HashMap::new();
        for (at, call) in tape.calls.iter().enumerate() {
            index
                .entry((call.tool.clone(), call.args.to_string()))
                .or_default()
                .0
                .push(at);
        }
        Self {
            calls: tape.calls.clone(),
            index,
            name,
        }
    }

    /// Whether the tape answers this call.
    pub fn has(&self, tool: &str, key: &str) -> bool {
        self.index
            .contains_key(&(tool.to_string(), key.to_string()))
    }

    /// The next answer for this call.
    pub fn take(&mut self, tool: &str, key: &str) -> Option<&Result<J, String>> {
        let (places, given) = self.index.get_mut(&(tool.to_string(), key.to_string()))?;
        let at = places[(*given).min(places.len() - 1)];
        *given += 1;
        Some(&self.calls[at].answer)
    }

    /// The sentence for a call the tape does not hold.
    pub fn missing(&self, tool: &str, args: &J) -> String {
        let of_tool = self.calls.iter().filter(|c| c.tool == tool).count();
        let held = match (self.calls.len(), of_tool) {
            (0, _) => "it holds no calls".to_string(),
            (n, 0) => format!("it holds {n} call(s), none of this tool"),
            (n, k) => format!("it holds {n} call(s), {k} of this tool with other arguments"),
        };
        format!(
            "`{tool}` with {args} is not on the tape `{}` ({held}); to ask the servers for what is missing, run with `--tools <config.json> --replay {} --record {}`",
            self.name, self.name, self.name
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tape() -> Tape {
        Tape {
            tools: vec![Tool {
                server: "shop".into(),
                name: "get".into(),
                description: "Gets one.".into(),
                schema: json!({"type": "object", "properties": {"id": {"type": "integer"}}}),
                output: None,
                read_only: true,
            }],
            calls: vec![
                TapeCall {
                    tool: "shop.get".into(),
                    args: json!({"id": 1}),
                    answer: Ok(json!({"n": 1.5, "big": 9007199254740993u64})),
                },
                TapeCall {
                    tool: "shop.get".into(),
                    args: json!({"id": 2}),
                    answer: Err("no such id".into()),
                },
                TapeCall {
                    tool: "shop.get".into(),
                    args: json!({"id": 1}),
                    answer: Ok(json!("later")),
                },
            ],
            writes: Some(Writes::Allow),
        }
    }

    #[test]
    fn a_tape_reads_back_what_was_written() {
        let text = tape().to_text();
        assert_eq!(text.lines().count(), 5, "one call on a line:\n{text}");
        let back = Tape::from_text(&text).unwrap();
        assert_eq!(back.calls, tape().calls);
        assert_eq!(back.writes, Some(Writes::Allow));
        assert_eq!(back.tools.len(), 1);
        assert!(back.tools[0].read_only);
        assert_eq!(back.tools[0].full_name(), "shop.get");
        assert_eq!(back.to_text(), text);
    }

    #[test]
    fn answers_are_found_by_tool_and_arguments_in_the_tapes_order() {
        let mut replay = Replay::new(&tape(), "t.tape".into());
        let key = json!({"id": 1}).to_string();
        assert!(replay.has("shop.get", &key));
        assert_eq!(
            replay.take("shop.get", &json!({"id": 2}).to_string()),
            Some(&Err("no such id".into()))
        );
        let first = replay.take("shop.get", &key).cloned();
        assert!(matches!(first, Some(Ok(J::Object(_)))), "{first:?}");
        assert_eq!(replay.take("shop.get", &key), Some(&Ok(json!("later"))));
        // After the last one, the last one again.
        assert_eq!(replay.take("shop.get", &key), Some(&Ok(json!("later"))));
        assert_eq!(replay.take("shop.get", &json!({"id": 3}).to_string()), None);
        let missing = replay.missing("shop.get", &json!({"id": 3}));
        assert!(
            missing.contains("3 call(s), 3 of this tool with other arguments"),
            "{missing}"
        );
    }

    #[test]
    fn what_is_not_a_tape_is_refused_with_a_reason() {
        assert!(Tape::from_text("{}").unwrap_err().contains("not a tape"));
        assert!(Tape::from_text("[").unwrap_err().contains("not JSON"));
        assert!(Tape::from_text(r#"{"ahsare_tape": 9}"#)
            .unwrap_err()
            .contains("format 9"));
    }
}
