//! Account for a full paired editing trial. Never print task content or diagnostics.
use crate::commands::{CliError, Result};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::io::Read;

const USAGE: &str = "cost report FILE|- [--json]";

fn error(code: &str) -> CliError {
    CliError::Diagnostic(format!("E_COST {code}"))
}

#[derive(Default)]
struct Totals {
    passed: usize,
    input: u64,
    output: u64,
    turns: u64,
    usd: f64,
    failed_usd: f64,
}

fn add(total: &mut u64, value: &Value) -> Result<()> {
    let n = value.as_u64().ok_or_else(|| error("count"))?;
    *total = total.checked_add(n).ok_or_else(|| error("overflow"))?;
    Ok(())
}

impl Totals {
    fn record(&mut self, data: &Value) -> Result<()> {
        let passed = data["ok"].as_bool().ok_or_else(|| error("ok"))?;
        let usd = data["cost"]
            .as_f64()
            .filter(|v| *v >= 0.0)
            .ok_or_else(|| error("cost"))?;
        add(&mut self.input, data.get("read").unwrap_or(&data["ctx"]))?;
        add(&mut self.output, &data["out"])?;
        add(&mut self.turns, &data["turns"])?;
        self.usd += usd;
        if !self.usd.is_finite() {
            return Err(error("overflow"));
        }
        if passed {
            self.passed += 1;
        } else {
            self.failed_usd += usd;
        }
        Ok(())
    }

    fn summary(&self, attempts: usize) -> Result<Value> {
        let tokens = self
            .input
            .checked_add(self.output)
            .ok_or_else(|| error("overflow"))?;
        let unit = match self.passed {
            0 => None,
            n => Some(self.usd / n as f64),
        };
        Ok(json!({
            "attempts": attempts, "passed": self.passed, "input": self.input,
            "output": self.output, "tokens": tokens, "turns": self.turns,
            "usd": self.usd, "failed_usd": self.failed_usd, "usd_per_pass": unit
        }))
    }
}

fn compare(data: &Value) -> Result<Value> {
    let rows = data
        .as_array()
        .filter(|v| !v.is_empty())
        .ok_or_else(|| error("empty"))?;
    let mut arms = [Totals::default(), Totals::default()];
    let mut seen = BTreeSet::new();
    let mut tasks = BTreeSet::new();
    let mut repeats = 0;
    for row in rows {
        let Some([run, arm, task, values]) = row.as_array().map(Vec::as_slice) else {
            return Err(error("row"));
        };
        let run = run.as_u64().ok_or_else(|| error("run"))?;
        let task = task
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| error("task"))?;
        let index = match arm.as_str() {
            Some("plain") => 0,
            Some("ahsare" | "skill") => 1,
            _ => return Err(error("arm")),
        };
        if !seen.insert((run, task, index)) {
            return Err(error("duplicate"));
        }
        tasks.insert(task);
        repeats = repeats.max(run.checked_add(1).ok_or_else(|| error("run"))?);
        arms[index].record(values)?;
    }
    // A dense grid 0..repeats × tasks × arms, with each cell unique.
    let expected = repeats
        .checked_mul(tasks.len() as u64)
        .and_then(|n| n.checked_mul(2));
    if expected != Some(rows.len() as u64) {
        return Err(error("incomplete"));
    }
    let change = if arms[0].usd > 0.0 {
        let percent = (arms[1].usd / arms[0].usd - 1.0) * 100.0;
        if !percent.is_finite() {
            return Err(error("overflow"));
        }
        Some(percent)
    } else {
        None
    };
    Ok(json!({
        "schema":"ahsare.cost.v1", "tasks":tasks.len(), "repeats":repeats,
        "plain":arms[0].summary(rows.len()/2)?, "ahsare":arms[1].summary(rows.len()/2)?,
        "usd_change_pct":change
    }))
}

pub fn command(args: &[String]) -> Result<()> {
    let (path, machine) = match args {
        [cmd, file] if cmd == "report" => (file, false),
        [cmd, file, flag] if cmd == "report" && flag == "--json" => (file, true),
        _ => return Err(CliError::InvalidArgs(USAGE.into())),
    };
    let input: Box<dyn Read> = if path == "-" {
        Box::new(std::io::stdin())
    } else {
        Box::new(std::fs::File::open(path)?)
    };
    let mut bytes = Vec::new();
    const MAX: u64 = 32 * 1024 * 1024;
    input.take(MAX + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX {
        return Err(error("size"));
    }
    let report = compare(&serde_json::from_slice(&bytes).map_err(|_| error("json"))?)?;
    if machine {
        println!("{report}");
    } else {
        println!("arm pass input output turns USD failed_USD USD/pass");
        for name in ["plain", "ahsare"] {
            let r = &report[name];
            let price = |k: &str| {
                r[k].as_f64()
                    .map_or_else(|| "-".into(), |n| format!("{n:.4}"))
            };
            println!(
                "{name} {}/{} {} {} {} {} {} {}",
                r["passed"],
                r["attempts"],
                r["input"],
                r["output"],
                r["turns"],
                price("usd"),
                price("failed_usd"),
                price("usd_per_pass")
            );
        }
        if let Some(n) = report["usd_change_pct"].as_f64() {
            println!("USD {n:+.1}%");
        }
    }
    Ok(())
}
