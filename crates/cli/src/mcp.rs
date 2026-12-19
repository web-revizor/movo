//! The Model Context Protocol over stdin and stdout: one JSON-RPC message a line. Both kinds of clients are answered:
//! those that start with `initialize`, and those of 2026-07-28 that name their version in every request's `_meta`.

use std::io::{BufRead, Write};
use std::path::Path;

use serde_json::{Map, Value, json};

use crate::tools::{ABOUT, Kind, TOOLS, Tool, call};

const NEW: &str = "2026-07-28";
/// The versions that start with `initialize`, the newest first.
const OLD: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];
const VERSION_KEY: &str = "io.modelcontextprotocol/protocolVersion";

/// Answers until the client closes stdin.
pub fn serve(root: &Path, input: impl BufRead, mut output: impl Write) -> std::io::Result<()> {
    for line in input.split(b'\n') {
        let line = line?;
        if line.iter().all(u8::is_ascii_whitespace) {
            continue;
        }
        if let Some(a) = answer(root, &line) {
            writeln!(output, "{a}")?;
            output.flush()?;
        }
    }
    Ok(())
}

struct Refusal {
    code: i32,
    message: String,
    data: Option<Value>,
}

fn refusal(code: i32, message: impl Into<String>) -> Refusal {
    Refusal { code, message: message.into(), data: None }
}

fn answer(root: &Path, line: &[u8]) -> Option<Value> {
    let error = |id: &Value, r: Refusal| {
        let mut e = json!({ "code": r.code, "message": r.message });
        if let Some(d) = r.data {
            e["data"] = d;
        }
        json!({ "jsonrpc": "2.0", "id": id, "error": e })
    };
    let Ok(m) = serde_json::from_slice::<Value>(line) else {
        return Some(error(&Value::Null, refusal(-32700, "not JSON")));
    };
    let Some(method) = m["method"].as_str() else {
        // an answer to something never asked is nothing to answer
        let reply = m.get("result").is_some() || m.get("error").is_some();
        return (!reply).then(|| error(&Value::Null, refusal(-32600, "not a request")));
    };
    // a notification is not answered
    let id = m.get("id").filter(|i| i.is_string() || i.is_number())?;
    Some(match handle(root, method, &m["params"]) {
        Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
        Err(r) => error(id, r),
    })
}

fn handle(root: &Path, method: &str, params: &Value) -> Result<Value, Refusal> {
    let me = json!({ "name": "movo", "title": "Movo", "version": env!("CARGO_PKG_VERSION") });
    let asked = params["_meta"][VERSION_KEY].as_str();
    if let Some(v) = asked.filter(|v| *v != NEW) {
        let supported: Vec<&str> = std::iter::once(NEW).chain(OLD).collect();
        return Err(Refusal { code: -32022, message: "Unsupported protocol version".into(), data: Some(json!({ "supported": supported, "requested": v })) });
    }
    let mut result = match method {
        "initialize" => {
            let v = params["protocolVersion"].as_str();
            let version = OLD.into_iter().find(|o| v == Some(o)).unwrap_or(OLD[0]);
            return Ok(json!({ "protocolVersion": version, "capabilities": { "tools": {} }, "serverInfo": me, "instructions": ABOUT }));
        }
        "ping" => json!({}),
        // asked without `_meta` by nobody who knows it: `initialize` is then the way
        "server/discover" if asked.is_some() => {
            json!({ "supportedVersions": [NEW], "capabilities": { "tools": {} }, "instructions": ABOUT, "ttlMs": 3_600_000, "cacheScope": "public" })
        }
        "tools/list" => {
            let mut r = json!({ "tools": TOOLS.iter().map(described).collect::<Vec<_>>() });
            if asked.is_some() {
                r["ttlMs"] = 3_600_000.into();
                r["cacheScope"] = "public".into();
            }
            r
        }
        "tools/call" => {
            let name = params["name"].as_str().unwrap_or_default();
            let tool = TOOLS.iter().find(|t| t.name == name).ok_or_else(|| refusal(-32602, format!("unknown tool: {name}")))?;
            let none = Map::new();
            let args = match params.get("arguments") {
                None | Some(Value::Null) => &none,
                Some(a) => a.as_object().ok_or_else(|| refusal(-32602, "arguments must be an object"))?,
            };
            let (text, failed) = match call(root, tool, args) {
                Ok(t) => (t, false),
                Err(t) => (t, true),
            };
            json!({ "content": [{ "type": "text", "text": text }], "isError": failed })
        }
        _ => return Err(refusal(-32601, format!("unknown method: {method}"))),
    };
    if asked.is_some() {
        result["resultType"] = "complete".into();
        result["_meta"] = json!({ "io.modelcontextprotocol/serverInfo": me });
    }
    Ok(result)
}

fn described(t: &Tool) -> Value {
    let properties: Map<String, Value> = t
        .params
        .iter()
        .map(|p| {
            let mut v = json!({ "description": p.about });
            v["type"] = match p.kind {
                Kind::Text | Kind::Date => "string",
                Kind::Number => "integer",
                Kind::Flag => "boolean",
            }
            .into();
            match p.kind {
                Kind::Date => v["pattern"] = r"^\d{4}-\d{2}-\d{2}$".into(),
                Kind::Number => v["minimum"] = 0.into(),
                _ => {}
            }
            (p.name.to_string(), v)
        })
        .collect();
    let required: Vec<&str> = t.params.iter().filter(|p| p.required).map(|p| p.name).collect();
    json!({
        "name": t.name,
        "title": t.title,
        "description": t.about,
        "inputSchema": { "type": "object", "properties": properties, "required": required, "additionalProperties": false },
        "annotations": { "title": t.title, "readOnlyHint": !t.writes, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false },
    })
}
