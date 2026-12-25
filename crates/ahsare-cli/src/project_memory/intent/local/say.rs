use super::{err, intent, project_key, root, CliError, Project, Result, Value};
use crate::project_memory::directory;
use serde::Deserialize;
use std::io::Write;
use std::process::{Command, Stdio};

#[derive(Deserialize)]
pub(super) struct Step {
    pub target: String,
    scope: Option<String>,
    goal: String,
    pub new: i64,
    revision: String,
}
#[derive(Deserialize)]
pub(super) struct Translation {
    pub question: Option<Value>,
    pub steps: Vec<Step>,
    pub glossary: String,
}

pub(super) fn translate(p: &Project, requests: &[&str]) -> Result<Translation> {
    let state = directory()?.join(project_key(&root()?)).join("agent.db");
    let mut child = Command::new(if cfg!(windows) { "python" } else { "python3" })
        .args(["-I", "-S", "-B", "-X", "utf8", "-"])
        .arg(std::env::current_exe()?)
        .arg(state)
        .args(requests)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| CliError::Diagnostic(format!("E_LOCAL Python 3.11+ {e}")))?;
    let source = concat!(
        include_str!("../../request.py"),
        "\n",
        include_str!("say.py")
    );
    let sent = child.stdin.take().unwrap().write_all(source.as_bytes());
    let out = child.wait_with_output()?;
    sent?;
    if !out.status.success() {
        return Err(err(String::from_utf8_lossy(&out.stderr).trim()));
    }
    let mut decoded: Translation =
        serde_json::from_slice(&out.stdout).map_err(|_| err("E_LOCAL reply"))?;
    if decoded.question.is_none() && decoded.steps.len() != requests.len() {
        return Err(err("E_LOCAL count"));
    }
    for step in &mut decoded.steps {
        let goal = format!("goal {} {}", step.target, step.goal);
        if intent::revision(&p.files, p.policy.as_deref(), &goal, true) != step.revision {
            return Err(err("E_STALE translation"));
        }
        if let Some(flag) = &step.scope {
            step.target.push_str(&format!("[{flag}]"));
        }
    }
    Ok(decoded)
}
