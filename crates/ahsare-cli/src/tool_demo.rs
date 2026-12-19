//! `ahsare mcp --demo`: a small MCP server with made-up shop data, so that tool scripts can be
//! tried (and are tested) without any other server. Its data is the same on every start; the
//! notes a run adds live as long as the process.

use crate::commands::Result;
use serde_json::{json, Value as J};
use std::io::{BufRead, Write};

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

/// Serves the demo on stdin and stdout until stdin ends.
pub fn serve() -> Result<()> {
    let mut notes: Vec<(usize, String)> = Vec::new();
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout();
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
            "tools/call" => {
                let name = msg["params"]["name"].as_str().unwrap_or("");
                let args = msg["params"].get("arguments").cloned().unwrap_or(json!({}));
                match call(name, &args, &mut notes) {
                    Ok(value) => json!({"content": [{"type": "text", "text": value.to_string()}]}),
                    Err(e) => json!({"content": [{"type": "text", "text": e}], "isError": true}),
                }
            }
            _ => {
                let err = json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32601, "message": "Method not found"}});
                writeln!(stdout, "{err}")?;
                stdout.flush()?;
                continue;
            }
        };
        writeln!(
            stdout,
            "{}",
            json!({"jsonrpc": "2.0", "id": id, "result": result})
        )?;
        stdout.flush()?;
    }
    Ok(())
}
