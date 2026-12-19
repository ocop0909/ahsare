//! `ahsare mcp --demo`: a small MCP server with made-up shop data, so that tool scripts can be
//! tried (and are tested) without any other server. Its data is the same on every start; the
//! notes a run adds live as long as the process.

use crate::commands::Result;
use serde_json::{json, Value as J};
use std::io::{BufRead, Write};
use std::sync::{Arc, Mutex};

const CITIES: [&str; 4] = ["Izmir", "Ankara", "Bursa", "Adana"];
const NAMES: [&str; 12] = [
    "Ada", "Can", "Ece", "Deniz", "Efe", "Lale", "Mert", "Naz", "Ozan", "Pelin", "Sarp", "Zeynep",
];

fn customers() -> Vec<J> {
    (0..24usize)
        .map(|i| {
            json!({
                "id": format!("C{}", i + 1),
                "name": format!("{} {}", NAMES[i % 12], (b'A' + (i / 12) as u8) as char),
                "city": CITIES[(i * 7 + i / 5) % 4],
            })
        })
        .collect()
}

fn orders(customer: usize) -> Vec<J> {
    let count = (customer * 5 + 3) % 6;
    (0..count)
        .map(|k| {
            let n = customer * 31 + k * 17;
            let status = ["paid", "open", "paid", "refunded"][n % 4];
            json!({
                "id": format!("O{}-{}", customer, k + 1),
                "customer": format!("C{customer}"),
                "total": ((n * 37) % 900) as f64 + ((n % 4) as f64) * 0.25 + 10.0,
                "status": status,
                "month": 1 + n % 12,
            })
        })
        .collect()
}

fn tools() -> J {
    json!({"tools": [
        {"name": "list_customers",
         "description": "Lists the customers, optionally of one city. Each has id, name and city.",
         "inputSchema": {"type": "object", "additionalProperties": false, "properties": {
             "city": {"type": "string", "description": "Izmir, Ankara, Bursa or Adana"}}},
         "annotations": {"readOnlyHint": true}},
        {"name": "list_orders",
         "description": "Lists the orders of one customer. Each has id, customer, total, status and month (1 to 12).",
         "inputSchema": {"type": "object", "additionalProperties": false, "required": ["customer"], "properties": {
             "customer": {"type": "string", "description": "A customer id such as C7"},
             "status": {"type": "string", "enum": ["paid", "open", "refunded"]}}},
         "annotations": {"readOnlyHint": true}},
        {"name": "get_notes",
         "description": "The notes written on a customer, oldest first.",
         "inputSchema": {"type": "object", "additionalProperties": false, "required": ["customer"], "properties": {
             "customer": {"type": "string"}}},
         "annotations": {"readOnlyHint": true}},
        {"name": "add_note",
         "description": "Writes a note on a customer. Answers the number of notes the customer then has.",
         "inputSchema": {"type": "object", "additionalProperties": false, "required": ["customer", "text"], "properties": {
             "customer": {"type": "string"}, "text": {"type": "string"}}}}
    ]})
}

fn customer_number(args: &J) -> std::result::Result<usize, String> {
    let id = args.get("customer").and_then(J::as_str).unwrap_or("");
    id.strip_prefix('C')
        .and_then(|n| n.parse::<usize>().ok())
        .filter(|n| (1..=24).contains(n))
        .ok_or_else(|| format!("no customer `{id}`"))
}

fn call(name: &str, args: &J, notes: &mut Vec<(usize, String)>) -> std::result::Result<J, String> {
    match name {
        "list_customers" => {
            let city = args.get("city").and_then(J::as_str);
            Ok(J::Array(
                customers()
                    .into_iter()
                    .filter(|c| city.is_none_or(|want| c["city"] == want))
                    .collect(),
            ))
        }
        "list_orders" => {
            let n = customer_number(args)?;
            let status = args.get("status").and_then(J::as_str);
            Ok(J::Array(
                orders(n)
                    .into_iter()
                    .filter(|o| status.is_none_or(|want| o["status"] == want))
                    .collect(),
            ))
        }
        "get_notes" => {
            let n = customer_number(args)?;
            Ok(J::Array(
                notes
                    .iter()
                    .filter(|(c, _)| *c == n)
                    .map(|(_, t)| J::String(t.clone()))
                    .collect(),
            ))
        }
        "add_note" => {
            let n = customer_number(args)?;
            let text = args
                .get("text")
                .and_then(J::as_str)
                .unwrap_or("")
                .to_string();
            notes.push((n, text));
            Ok(json!(notes.iter().filter(|(c, _)| *c == n).count()))
        }
        other => Err(format!("no tool `{other}`")),
    }
}

/// How the demo answers: `ahsare mcp --demo [--delay-ms N] [--log FILE]`.
#[derive(Clone, Debug, Default)]
pub struct DemoOptions {
    /// Every tool call takes this long, as a call that goes over a network does. Calls that
    /// come in meanwhile are answered side by side, as a server with several workers does.
    pub delay_ms: u64,
    /// Where each call is written down: one line when it comes in (`start`, with how many
    /// calls are in the works) and one when its answer leaves (`end`).
    pub log: Option<std::path::PathBuf>,
}

impl DemoOptions {
    /// Reads the words after `--demo`.
    pub fn parse(args: &[String]) -> std::result::Result<Self, String> {
        let mut out = Self::default();
        let mut i = 0;
        while i < args.len() {
            match (args[i].as_str(), args.get(i + 1)) {
                ("--delay-ms", Some(n)) => {
                    out.delay_ms = n
                        .parse()
                        .map_err(|_| format!("`--delay-ms` takes a whole number, found `{n}`"))?;
                }
                ("--log", Some(path)) => out.log = Some(path.into()),
                (other, _) => {
                    return Err(format!(
                    "`ahsare mcp --demo` takes `--delay-ms <n>` and `--log <file>`, found `{other}`"
                ))
                }
            }
            i += 2;
        }
        Ok(out)
    }
}

struct Shared {
    notes: Vec<(usize, String)>,
    in_works: usize,
    log: Option<std::fs::File>,
}

impl Shared {
    fn note(&mut self, line: String) {
        if let Some(log) = &mut self.log {
            let _ = writeln!(log, "{line}");
            let _ = log.flush();
        }
    }
}

fn answer_call(msg: &J, id: &J, shared: &Mutex<Shared>, delay_ms: u64) -> String {
    let name = msg["params"]["name"].as_str().unwrap_or("");
    let args = msg["params"].get("arguments").cloned().unwrap_or(json!({}));
    {
        let mut s = shared.lock().unwrap_or_else(|e| e.into_inner());
        s.in_works += 1;
        let n = s.in_works;
        s.note(format!("start {n} {name} {args}"));
    }
    if delay_ms > 0 {
        std::thread::sleep(std::time::Duration::from_millis(delay_ms));
    }
    let mut s = shared.lock().unwrap_or_else(|e| e.into_inner());
    let result = match call(name, &args, &mut s.notes) {
        Ok(value) => json!({"content": [{"type": "text", "text": value.to_string()}]}),
        Err(e) => json!({"content": [{"type": "text", "text": e}], "isError": true}),
    };
    s.in_works -= 1;
    s.note(format!("end {name} {args}"));
    json!({"jsonrpc": "2.0", "id": id, "result": result}).to_string()
}

/// Serves the demo on stdin and stdout until stdin ends.
pub fn serve(options: &DemoOptions) -> Result<()> {
    let log = match &options.log {
        Some(path) => Some(std::fs::File::create(path)?),
        None => None,
    };
    let shared = Arc::new(Mutex::new(Shared {
        notes: Vec::new(),
        in_works: 0,
        log,
    }));
    let out = Arc::new(Mutex::new(std::io::stdout()));
    let write = |out: &Mutex<std::io::Stdout>, line: &str| -> std::io::Result<()> {
        let mut stdout = out.lock().unwrap_or_else(|e| e.into_inner());
        writeln!(stdout, "{line}")?;
        stdout.flush()
    };
    let mut workers = Vec::new();
    let stdin = std::io::stdin();
    for line in stdin.lock().lines() {
        let line = line?;
        let Ok(msg) = serde_json::from_str::<J>(&line) else {
            continue;
        };
        let (Some(method), Some(id)) = (msg.get("method").and_then(J::as_str), msg.get("id"))
        else {
            continue;
        };
        let result = match method {
            "initialize" => json!({
                "protocolVersion": msg["params"]["protocolVersion"].as_str().unwrap_or("2025-06-18"),
                "capabilities": {"tools": {}},
                "serverInfo": {"name": "ahsare-demo-shop", "version": env!("CARGO_PKG_VERSION")}}),
            "ping" => json!({}),
            "tools/list" => tools(),
            "tools/call" if options.delay_ms > 0 => {
                // A call that takes time is answered by a worker of its own, so the calls
                // that come in meanwhile are not kept waiting.
                let (msg, id) = (msg.clone(), id.clone());
                let (shared, out, delay) = (shared.clone(), out.clone(), options.delay_ms);
                workers.push(std::thread::spawn(move || {
                    let answer = answer_call(&msg, &id, &shared, delay);
                    let mut stdout = out.lock().unwrap_or_else(|e| e.into_inner());
                    let _ = writeln!(stdout, "{answer}");
                    let _ = stdout.flush();
                }));
                continue;
            }
            "tools/call" => {
                write(&out, &answer_call(&msg, id, &shared, 0))?;
                continue;
            }
            _ => {
                let err = json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32601, "message": "Method not found"}});
                write(&out, &err.to_string())?;
                continue;
            }
        };
        write(
            &out,
            &json!({"jsonrpc": "2.0", "id": id, "result": result}).to_string(),
        )?;
    }
    for worker in workers {
        let _ = worker.join();
    }
    Ok(())
}
