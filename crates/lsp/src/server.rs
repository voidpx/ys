//! LSP request/notification handling.

use std::collections::HashMap;

use serde_json::{Value, json};

use crate::analysis::{self, LineIndex};

struct Document {
    text: String,
    version: i64,
}

pub struct Server {
    docs: HashMap<String, Document>,
    shutdown: bool,
    exit: bool,
}

impl Server {
    pub fn new() -> Self {
        Self {
            docs: HashMap::new(),
            shutdown: false,
            exit: false,
        }
    }

    pub fn should_exit(&self) -> bool {
        self.exit
    }

    /// Handle one incoming message, returning the messages to send back.
    pub fn handle(&mut self, msg: Value) -> Vec<Value> {
        let method = msg
            .get("method")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let id = msg.get("id").cloned();
        let params = msg.get("params").cloned().unwrap_or(Value::Null);

        match method.as_str() {
            "initialize" => vec![ok(id, initialize_result())],
            "initialized" => Vec::new(),
            "shutdown" => {
                self.shutdown = true;
                vec![ok(id, Value::Null)]
            }
            "exit" => {
                self.exit = true;
                Vec::new()
            }
            "textDocument/didOpen" => self.did_open(&params),
            "textDocument/didChange" => self.did_change(&params),
            "textDocument/didSave" => self.did_save(&params),
            "textDocument/didClose" => self.did_close(&params),
            "textDocument/hover" => vec![self.hover(&params, id)],
            "textDocument/completion" => vec![self.completion(&params, id)],
            "textDocument/definition" => vec![self.definition(&params, id)],
            "textDocument/documentSymbol" => vec![self.document_symbol(&params, id)],
            // Notifications we intentionally ignore.
            "$/cancelRequest"
            | "$/setTrace"
            | "workspace/didChangeConfiguration"
            | "workspace/didChangeWatchedFiles" => Vec::new(),
            _ => {
                if let Some(id) = id {
                    vec![err(id, -32601, format!("method not found: {method}"))]
                } else {
                    Vec::new()
                }
            }
        }
    }

    pub fn shutdown_received(&self) -> bool {
        self.shutdown
    }

    // ---- document lifecycle ------------------------------------------------

    fn did_open(&mut self, params: &Value) -> Vec<Value> {
        let Some(doc) = params.get("textDocument") else {
            return Vec::new();
        };
        let Some(uri) = doc.get("uri").and_then(Value::as_str) else {
            return Vec::new();
        };
        let text = doc
            .get("text")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let version = doc.get("version").and_then(Value::as_i64).unwrap_or(0);
        let uri = uri.to_string();
        self.docs.insert(uri.clone(), Document { text, version });
        self.publish(&uri)
    }

    fn did_change(&mut self, params: &Value) -> Vec<Value> {
        let Some(doc) = params.get("textDocument") else {
            return Vec::new();
        };
        let Some(uri) = doc.get("uri").and_then(Value::as_str) else {
            return Vec::new();
        };
        let version = doc.get("version").and_then(Value::as_i64).unwrap_or(0);
        let Some(change_doc) = self.docs.get_mut(uri) else {
            return Vec::new();
        };
        if let Some(changes) = params.get("contentChanges").and_then(Value::as_array) {
            for change in changes {
                match change.get("range") {
                    Some(range) => {
                        let index = LineIndex::new(&change_doc.text);
                        let start = range_start(&index, &change_doc.text, range);
                        let end = range_end(&index, &change_doc.text, range);
                        let new_text = change.get("text").and_then(Value::as_str).unwrap_or("");
                        if start <= end && end <= change_doc.text.len() {
                            change_doc.text.replace_range(start..end, new_text);
                        }
                    }
                    None => {
                        if let Some(text) = change.get("text").and_then(Value::as_str) {
                            change_doc.text = text.to_string();
                        }
                    }
                }
            }
        }
        change_doc.version = version;
        let uri = uri.to_string();
        self.publish(&uri)
    }

    fn did_save(&mut self, params: &Value) -> Vec<Value> {
        let Some(doc) = params.get("textDocument") else {
            return Vec::new();
        };
        let Some(uri) = doc.get("uri").and_then(Value::as_str) else {
            return Vec::new();
        };
        if let (Some(text), Some(stored)) = (
            params.get("text").and_then(Value::as_str),
            self.docs.get_mut(uri),
        ) {
            stored.text = text.to_string();
        }
        let uri = uri.to_string();
        self.publish(&uri)
    }

    fn did_close(&mut self, params: &Value) -> Vec<Value> {
        let Some(uri) = params
            .get("textDocument")
            .and_then(|d| d.get("uri"))
            .and_then(Value::as_str)
        else {
            return Vec::new();
        };
        self.docs.remove(uri);
        // Clear any diagnostics the client is still showing for this file.
        vec![publish_diagnostics(uri, None, Vec::new())]
    }

    fn publish(&self, uri: &str) -> Vec<Value> {
        let Some(doc) = self.docs.get(uri) else {
            return Vec::new();
        };
        let diags = analysis::diagnostics(&doc.text);
        vec![publish_diagnostics(uri, Some(doc.version), diags)]
    }

    // ---- requests ----------------------------------------------------------

    fn hover(&self, params: &Value, id: Option<Value>) -> Value {
        let Some((uri, doc)) = self.locate(params) else {
            return ok(id, Value::Null);
        };
        let offset = position_offset(&doc.text, params);
        let a = analysis::analyze(&doc.text);
        let result = a.hover(&doc.text, offset);
        let _ = uri;
        ok(id, result)
    }

    fn completion(&self, params: &Value, id: Option<Value>) -> Value {
        let Some((_, doc)) = self.locate(params) else {
            return ok(id, json!({"isIncomplete": false, "items": []}));
        };
        let offset = position_offset(&doc.text, params);
        let a = analysis::analyze(&doc.text);
        ok(id, a.completion(&doc.text, offset))
    }

    fn definition(&self, params: &Value, id: Option<Value>) -> Value {
        let Some((uri, doc)) = self.locate(params) else {
            return ok(id, Value::Null);
        };
        let offset = position_offset(&doc.text, params);
        let a = analysis::analyze(&doc.text);
        ok(id, a.definition(&doc.text, uri, offset))
    }

    fn document_symbol(&self, params: &Value, id: Option<Value>) -> Value {
        let Some((_, doc)) = self.locate(params) else {
            return ok(id, Value::Array(Vec::new()));
        };
        let a = analysis::analyze(&doc.text);
        ok(id, a.symbols(&doc.text))
    }

    fn locate<'a>(&'a self, params: &'a Value) -> Option<(&'a str, &'a Document)> {
        let uri = params.get("textDocument")?.get("uri")?.as_str()?;
        let doc = self.docs.get(uri)?;
        Some((uri, doc))
    }
}

fn initialize_result() -> Value {
    json!({
        "capabilities": {
            "positionEncoding": "utf-16",
            "textDocumentSync": {
                "openClose": true,
                "change": 2,
                "save": { "includeText": true }
            },
            "hoverProvider": true,
            "completionProvider": {
                "triggerCharacters": ["."],
                "resolveProvider": false
            },
            "definitionProvider": true,
            "documentSymbolProvider": true
        },
        "serverInfo": { "name": "ys-lsp", "version": env!("CARGO_PKG_VERSION") }
    })
}

fn position_offset(text: &str, params: &Value) -> usize {
    let index = LineIndex::new(text);
    let line = params
        .get("position")
        .and_then(|p| p.get("line"))
        .and_then(Value::as_u64)
        .unwrap_or(0) as u32;
    let character = params
        .get("position")
        .and_then(|p| p.get("character"))
        .and_then(Value::as_u64)
        .unwrap_or(0) as u32;
    index.offset(text, line, character)
}

fn range_start(index: &LineIndex, text: &str, range: &Value) -> usize {
    let line = range["start"]["line"].as_u64().unwrap_or(0) as u32;
    let character = range["start"]["character"].as_u64().unwrap_or(0) as u32;
    index.offset(text, line, character)
}

fn range_end(index: &LineIndex, text: &str, range: &Value) -> usize {
    let line = range["end"]["line"].as_u64().unwrap_or(0) as u32;
    let character = range["end"]["character"].as_u64().unwrap_or(0) as u32;
    index.offset(text, line, character)
}

// ---- message constructors -------------------------------------------------

fn ok(id: Option<Value>, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id.unwrap_or(Value::Null), "result": result })
}

fn err(id: Value, code: i64, message: String) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

fn publish_diagnostics(uri: &str, version: Option<i64>, diagnostics: Vec<Value>) -> Value {
    let mut params = json!({ "uri": uri, "diagnostics": diagnostics });
    if let Some(v) = version {
        params["version"] = json!(v);
    }
    json!({ "jsonrpc": "2.0", "method": "textDocument/publishDiagnostics", "params": params })
}
