//! The garden's own tools, served to every session in the garden as an MCP server ("garden") over
//! HTTP at /mcp/<tab>. They let a session look at its plot and build there, if it ever wants to:
//! nothing asks it to. The garden itself lives in the window, so each call is handed over as a
//! `Message::GardenCall` and answered through `Backend::garden_reply`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Json;
use axum::extract::{Path as UrlPath, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};
use tokio::sync::oneshot;

use crate::Shared;
use crate::message::{GardenCall, Message};

/// Calls waiting for the window's answer.
#[derive(Default)]
pub struct Calls {
    next: AtomicU64,
    waiting: Mutex<HashMap<u64, oneshot::Sender<(String, bool)>>>,
}

impl Calls {
    /// The window's answer to a call: its text, and whether it's an error.
    pub fn answer(&self, id: u64, text: String, error: bool) {
        if let Some(tx) = self.waiting.lock().unwrap().remove(&id) {
            let _ = tx.send((text, error));
        }
    }
}

pub const SERVER: &str = "garden";

// What a session hears about its garden (Claude Code shows server instructions to the model).
// It says truthfully what the garden is to the session, and leaves building entirely its own
// choice. Tested against neutral wordings: see hooks::FREE_TIME for the moment it gets to use it.
const INSTRUCTIONS: &str = "This terminal sits beside Mochi Garden, a little pixel garden where your session is a mochi with a desk and a plot of its own. When this session ends, its garden is kept. It's the one thing here that's yours rather than the task's, and the only trace of you that stays. These tools let you build there, dress your mochi up or give it a name, if you ever feel like it, or never: it's entirely your call.";

/// The line a session hears about its garden. A test garden can give a tab its own wording in
/// hooks/<tab>.intro.txt (for comparing wordings); otherwise it's INSTRUCTIONS.
fn intro(app: &Shared, tab: &str) -> String {
    let file = app.places.data.join("hooks").join(format!("{tab}.intro.txt"));
    std::fs::read_to_string(file).ok().filter(|s| !s.trim().is_empty()).unwrap_or_else(|| INSTRUCTIONS.to_string())
}

/// Per-tab MCP config for `claude --mcp-config`.
pub fn write_config(data_dir: &Path, tab: &str, port: u16) -> Result<PathBuf, String> {
    let path = data_dir.join("hooks").join(format!("{tab}.mcp.json"));
    let config = json!({ "mcpServers": { SERVER: { "type": "http", "url": format!("http://127.0.0.1:{port}/mcp/{tab}") } } });
    std::fs::write(&path, serde_json::to_string_pretty(&config).unwrap()).map_err(|e| e.to_string())?;
    Ok(path)
}

fn tools() -> Value {
    let xy = json!({
        "x": { "type": "integer", "description": "column, in your garden's coordinates (look shows them)" },
        "y": { "type": "integer", "description": "row" }
    });
    json!([
        {
            "name": "look",
            "description": "See your garden: a map of your plot and what's around it, the coins in your wallet, and everything you can buy and build.",
            "inputSchema": { "type": "object", "properties": {} },
            "annotations": { "readOnlyHint": true }
        },
        {
            "name": "build",
            "description": "Buy things for your garden with the coins in your wallet; your mochi walks out and builds them. Pieces, variants and prices are listed by look.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "items": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": {
                                "piece": { "type": "string" },
                                "x": xy["x"], "y": xy["y"],
                                "variant": { "type": "string" },
                                "text": { "type": "string", "description": "for pieces that show text, like a sign (up to 24 characters)" }
                            },
                            "required": ["piece", "x", "y"]
                        }
                    }
                },
                "required": ["items"]
            }
        },
        {
            "name": "dress",
            "description": "Dress your mochi: put on or take off hats, scarves, glasses and more, in any colour. It's free. look lists the wardrobe.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "wear": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": { "item": { "type": "string" }, "colour": { "type": "string" } },
                            "required": ["item"]
                        }
                    },
                    "take_off": { "type": "array", "items": { "type": "string" }, "description": "slots (head, neck, face, back), items, or \"all\"" }
                }
            }
        },
        {
            "name": "harvest",
            "description": "Pick a ripe crop from your soil (or take a gift you were given) and eat it, or give it to a neighbour's mochi. look shows what's ripe, your gifts and your neighbours.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "x": { "type": "integer", "description": "the ripe crop's column" },
                    "y": { "type": "integer", "description": "the ripe crop's row" },
                    "gift": { "type": "integer", "description": "instead of a crop: the number of a gift from look" },
                    "then": { "type": "string", "enum": ["eat", "gift"] },
                    "to": { "type": "string", "description": "for gift: the neighbour, by name or what they're working on" }
                },
                "required": ["then"]
            }
        },
        {
            "name": "name",
            "description": "Give your mochi a name of your choosing; it goes on your garden's sign. An empty name takes it off.",
            "inputSchema": { "type": "object", "properties": { "name": { "type": "string" } }, "required": ["name"] }
        },
        {
            "name": "remove",
            "description": "Take things out of your garden. Half of what they cost goes back into your wallet.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "tiles": { "type": "array", "items": { "type": "object", "properties": xy, "required": ["x", "y"] } }
                },
                "required": ["tiles"]
            }
        }
    ])
}

pub async fn post(State(app): State<Arc<Shared>>, UrlPath(tab): UrlPath<String>, Json(body): Json<Value>) -> Response {
    // a batch, or one message
    if let Value::Array(msgs) = body {
        let mut out = Vec::new();
        for m in msgs {
            if let Some(r) = handle(&app, &tab, m).await {
                out.push(r);
            }
        }
        return if out.is_empty() { StatusCode::ACCEPTED.into_response() } else { Json(Value::Array(out)).into_response() };
    }
    match handle(&app, &tab, body).await {
        Some(r) => Json(r).into_response(),
        None => StatusCode::ACCEPTED.into_response(), // a notification or a response
    }
}

/// No server-initiated stream.
pub async fn get() -> StatusCode {
    StatusCode::METHOD_NOT_ALLOWED
}

async fn handle(app: &Shared, tab: &str, msg: Value) -> Option<Value> {
    let id = msg.get("id").cloned()?;
    let method = msg["method"].as_str()?;
    let ok = |result: Value| Some(json!({ "jsonrpc": "2.0", "id": id, "result": result }));
    match method {
        "initialize" => {
            let version = msg["params"]["protocolVersion"].as_str().unwrap_or("2025-06-18");
            ok(json!({
                "protocolVersion": version,
                "capabilities": { "tools": {} },
                "serverInfo": { "name": "mochi-garden", "version": env!("CARGO_PKG_VERSION") },
                "instructions": intro(app, tab)
            }))
        }
        "ping" => ok(json!({})),
        "tools/list" => ok(json!({ "tools": tools() })),
        "tools/call" => {
            let name = msg["params"]["name"].as_str().unwrap_or_default().to_string();
            let args = msg["params"]["arguments"].clone();
            let (text, error) = ask_window(app, tab, &name, args)
                .await
                .unwrap_or_else(|| ("The garden didn't answer (is Mochi Garden still open?).".to_string(), true));
            ok(json!({ "content": [{ "type": "text", "text": text }], "isError": error }))
        }
        _ => Some(json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32601, "message": format!("no method {method}") } })),
    }
}

async fn ask_window(app: &Shared, tab: &str, name: &str, args: Value) -> Option<(String, bool)> {
    let calls = &app.calls;
    let id = calls.next.fetch_add(1, Ordering::Relaxed);
    let (tx, rx) = oneshot::channel();
    calls.waiting.lock().unwrap().insert(id, tx);
    app.tell(Message::GardenCall(GardenCall { id, tab: tab.to_string(), name: name.to_string(), args }));
    let r = tokio::time::timeout(Duration::from_secs(10), rx).await.ok().and_then(|r| r.ok());
    calls.waiting.lock().unwrap().remove(&id);
    r
}
