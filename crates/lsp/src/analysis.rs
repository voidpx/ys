//! Lightweight, position-aware analysis of YS source for editor features.
//!
//! The compiler's own lexer only records line numbers, so the language server
//! keeps a small byte-offset tokenizer here. It is used for symbols, hover,
//! completion and go-to-definition; diagnostics reuse the real compiler
//! (`ys_core::compiler`) so they match what `ys build` would report.

use std::sync::LazyLock;

use serde_json::{Value, json};
use ys_core::builtin::BUILTIN_FUNCTIONS;
use ys_core::rt::YS_TYPES;

// ============================================================================
// Line index (byte offsets <-> LSP positions, UTF-16 columns)
// ============================================================================

#[derive(Debug, Clone)]
pub struct LineIndex {
    /// Byte offset of the first character of each line.
    starts: Vec<usize>,
}

impl LineIndex {
    pub fn new(text: &str) -> Self {
        let mut starts = vec![0usize];
        for (i, b) in text.bytes().enumerate() {
            if b == b'\n' {
                starts.push(i + 1);
            }
        }
        Self { starts }
    }

    pub fn line_count(&self) -> usize {
        self.starts.len()
    }

    fn line_of(&self, offset: usize) -> usize {
        match self.starts.binary_search(&offset) {
            Ok(i) => i,
            Err(i) => i.saturating_sub(1),
        }
    }

    /// Convert a byte offset into an LSP `Position` (line, UTF-16 column).
    pub fn position(&self, text: &str, offset: usize) -> (u32, u32) {
        let offset = offset.min(text.len());
        let line = self.line_of(offset);
        let start = self.starts[line];
        let character = text
            .get(start..offset)
            .map(|s| s.encode_utf16().count())
            .unwrap_or(0);
        (line as u32, character as u32)
    }

    /// Convert an LSP `Position` into a byte offset.
    pub fn offset(&self, text: &str, line: u32, character: u32) -> usize {
        let line = line as usize;
        let Some(&start) = self.starts.get(line) else {
            return text.len();
        };
        let end = self.starts.get(line + 1).copied().unwrap_or(text.len());
        let Some(slice) = text.get(start..end) else {
            return start;
        };
        let mut units = 0u32;
        let mut byte = start;
        for ch in slice.chars() {
            if units >= character {
                break;
            }
            units += ch.len_utf16() as u32;
            byte += ch.len_utf8();
        }
        byte
    }

    /// Text of a 0-based line, excluding the trailing newline.
    pub fn line_text<'a>(&self, text: &'a str, line: usize) -> &'a str {
        let Some(&start) = self.starts.get(line) else {
            return "";
        };
        let end = self
            .starts
            .get(line + 1)
            .map(|&e| e.saturating_sub(1))
            .unwrap_or(text.len());
        text.get(start..end).unwrap_or("")
    }
}

/// Build an LSP `Range` JSON value for the byte span `[start, end)`.
pub fn span_json(index: &LineIndex, text: &str, start: usize, end: usize) -> Value {
    let (sl, sc) = index.position(text, start);
    let (el, ec) = index.position(text, end);
    json!({
        "start": { "line": sl, "character": sc },
        "end": { "line": el, "character": ec },
    })
}

// ============================================================================
// Tokenizer
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokKind {
    Ident,
    Keyword,
    Number,
    Str,
    Char,
    Punct,
}

#[derive(Debug, Clone)]
pub struct Tok {
    pub kind: TokKind,
    pub text: String,
    /// Byte offset of the first byte.
    pub start: usize,
    /// Byte offset one past the last byte.
    pub end: usize,
}

pub const KEYWORDS: &[&str] = &[
    "let", "const", "if", "else", "for", "continue", "break", "return", "fn", "try", "catch",
    "throw", "finally", "import", "export", "as", "yr", "await", "match", "null", "true", "false",
];

fn is_keyword(s: &str) -> bool {
    KEYWORDS.contains(&s)
}

fn is_ident_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_'
}

fn is_ident_continue(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// Multi-character operators, longest first.
const OPERATORS: &[&str] = &[
    "..=", ">>>", ">>=", "<<=", "..", "->", ">>", "<<", "<=", ">=", "==", "!=", "+=", "-=", "*=",
    "/=", "%=", "&=", "|=", "^=", "&&", "||",
];

/// Tokenize `src` into spans. Comments and whitespace are skipped.
pub fn tokenize(src: &str) -> Vec<Tok> {
    let b = src.as_bytes();
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < b.len() {
        let c = b[i];
        if c.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if c == b'/' && i + 1 < b.len() && b[i + 1] == b'/' {
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if is_ident_start(c) {
            let start = i;
            i += 1;
            while i < b.len() && is_ident_continue(b[i]) {
                i += 1;
            }
            let text = &src[start..i];
            let kind = if is_keyword(text) {
                TokKind::Keyword
            } else {
                TokKind::Ident
            };
            out.push(Tok {
                kind,
                text: text.to_string(),
                start,
                end: i,
            });
            continue;
        }
        if c.is_ascii_digit() {
            let start = i;
            i += 1;
            let radix =
                b[i - 1] == b'0' && i < b.len() && matches!(b[i], b'x' | b'X' | b'b' | b'B');
            if radix {
                i += 1;
                while i < b.len() && (b[i].is_ascii_hexdigit() || b[i] == b'_') {
                    i += 1;
                }
            } else {
                let mut is_float = false;
                while i < b.len() {
                    if b[i].is_ascii_digit() {
                        i += 1;
                    } else if b[i] == b'.' && !is_float && !(i + 1 < b.len() && b[i + 1] == b'.') {
                        is_float = true;
                        i += 1;
                    } else {
                        break;
                    }
                }
                if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
                    let mut j = i + 1;
                    if j < b.len() && (b[j] == b'+' || b[j] == b'-') {
                        j += 1;
                    }
                    let digits = j;
                    while j < b.len() && b[j].is_ascii_digit() {
                        j += 1;
                    }
                    if j > digits {
                        i = j;
                    }
                }
            }
            out.push(Tok {
                kind: TokKind::Number,
                text: src[start..i].to_string(),
                start,
                end: i,
            });
            continue;
        }
        if c == b'"' || c == b'\'' {
            let quote = c;
            let start = i;
            i += 1;
            while i < b.len() {
                if b[i] == b'\\' {
                    i = (i + 2).min(b.len());
                    continue;
                }
                if b[i] == quote {
                    i += 1;
                    break;
                }
                i += 1;
            }
            out.push(Tok {
                kind: if quote == b'"' {
                    TokKind::Str
                } else {
                    TokKind::Char
                },
                text: src[start..i].to_string(),
                start,
                end: i,
            });
            continue;
        }
        let rest = &src[i..];
        let len = OPERATORS
            .iter()
            .find(|op| rest.starts_with(**op))
            .map(|op| op.len())
            .unwrap_or_else(|| rest.chars().next().map(char::len_utf8).unwrap_or(1));
        out.push(Tok {
            kind: TokKind::Punct,
            text: src[i..i + len].to_string(),
            start: i,
            end: i + len,
        });
        i += len;
    }
    out
}

// ============================================================================
// Declarations
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeclKind {
    Fn,
    Let,
    Const,
    Import,
    ForVar,
    CatchVar,
}

#[derive(Debug, Clone)]
pub struct Decl {
    pub name: String,
    pub kind: DeclKind,
    pub start: usize,
    pub end: usize,
    pub params: Vec<String>,
    /// Brace nesting depth where the declaration appears (0 = module level).
    pub depth: usize,
}

fn punct(t: Option<&Tok>, text: &str) -> bool {
    t.is_some_and(|t| t.kind == TokKind::Punct && t.text == text)
}

fn collect_decls(tokens: &[Tok]) -> Vec<Decl> {
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut i = 0usize;
    while i < tokens.len() {
        let t = &tokens[i];
        if punct(Some(t), "{") {
            depth += 1;
        } else if punct(Some(t), "}") {
            depth = depth.saturating_sub(1);
        }
        if t.kind == TokKind::Keyword {
            match t.text.as_str() {
                "fn" => {
                    if let Some(name) = tokens.get(i + 1).filter(|n| n.kind == TokKind::Ident) {
                        out.push(Decl {
                            name: name.text.clone(),
                            kind: DeclKind::Fn,
                            start: name.start,
                            end: name.end,
                            params: parse_params(tokens, i + 2),
                            depth,
                        });
                        i += 2;
                        continue;
                    }
                }
                "let" | "const" => {
                    let kind = if t.text == "let" {
                        DeclKind::Let
                    } else {
                        DeclKind::Const
                    };
                    let mut j = i + 1;
                    while let Some(id) = tokens.get(j) {
                        if id.kind != TokKind::Ident {
                            break;
                        }
                        out.push(Decl {
                            name: id.text.clone(),
                            kind,
                            start: id.start,
                            end: id.end,
                            params: Vec::new(),
                            depth,
                        });
                        if punct(tokens.get(j + 1), ",") {
                            j += 2;
                        } else {
                            break;
                        }
                    }
                }
                "import" => collect_import(tokens, i, depth, &mut out),
                "for" => {
                    // `for k, v in iterable {`: `in` is a plain identifier in
                    // the lexer, so stop on its text as well as on `{`.
                    let mut j = i + 1;
                    while let Some(id) = tokens.get(j) {
                        if id.kind == TokKind::Ident && id.text == "in" {
                            break;
                        }
                        if punct(Some(id), "{") {
                            break;
                        }
                        if id.kind == TokKind::Ident {
                            out.push(Decl {
                                name: id.text.clone(),
                                kind: DeclKind::ForVar,
                                start: id.start,
                                end: id.end,
                                params: Vec::new(),
                                depth,
                            });
                        }
                        j += 1;
                    }
                }
                "catch" => {
                    if punct(tokens.get(i + 1), "(")
                        && let Some(id) = tokens.get(i + 2).filter(|n| n.kind == TokKind::Ident)
                    {
                        out.push(Decl {
                            name: id.text.clone(),
                            kind: DeclKind::CatchVar,
                            start: id.start,
                            end: id.end,
                            params: Vec::new(),
                            depth,
                        });
                    }
                }
                _ => {}
            }
        }
        i += 1;
    }
    out
}

fn parse_params(tokens: &[Tok], mut j: usize) -> Vec<String> {
    let mut params = Vec::new();
    if !punct(tokens.get(j), "(") {
        return params;
    }
    j += 1;
    while let Some(t) = tokens.get(j) {
        if punct(Some(t), ")") {
            break;
        }
        if t.kind == TokKind::Ident {
            params.push(t.text.clone());
        }
        j += 1;
    }
    params
}

fn collect_import(tokens: &[Tok], i: usize, depth: usize, out: &mut Vec<Decl>) {
    let mut j = i + 1;
    if punct(tokens.get(j), "{") {
        j += 1;
        while let Some(t) = tokens.get(j) {
            if punct(Some(t), "}") {
                return;
            }
            if t.kind == TokKind::Ident {
                out.push(Decl {
                    name: t.text.clone(),
                    kind: DeclKind::Import,
                    start: t.start,
                    end: t.end,
                    params: Vec::new(),
                    depth,
                });
            }
            j += 1;
        }
        return;
    }
    // `import "mod" as alias`
    while let Some(t) = tokens.get(j) {
        if t.kind == TokKind::Keyword && t.text == "as" {
            if let Some(alias) = tokens.get(j + 1).filter(|a| a.kind == TokKind::Ident) {
                out.push(Decl {
                    name: alias.text.clone(),
                    kind: DeclKind::Import,
                    start: alias.start,
                    end: alias.end,
                    params: Vec::new(),
                    depth,
                });
            }
            return;
        }
        if punct(Some(t), "{") || punct(Some(t), "}") || punct(Some(t), ";") {
            return;
        }
        j += 1;
    }
}

// ============================================================================
// Builtins, methods, and keyword docs
// ============================================================================

fn builtin_names() -> impl Iterator<Item = &'static str> {
    BUILTIN_FUNCTIONS.keys().copied()
}

fn native_modules() -> impl Iterator<Item = &'static str> {
    ys_core::net::NET_FUNCTIONS.keys().copied()
    .chain(ys_core::net::NET_TCP_FUNCTIONS.keys().copied())
    .chain(ys_core::net::NET_UDP_FUNCTIONS.keys().copied())
    .chain(ys_core::sync::SYNC_FUNCTIONS.keys().copied())
    
}

fn member_names() -> &'static [String] {
    static NAMES: LazyLock<Vec<String>> = LazyLock::new(|| {
        let mut names: Vec<String> = YS_TYPES
            .iter()
            .flat_map(|t| t.methods_ref.keys())
            .filter(|k| k.starts_with(|c: char| c.is_alphabetic() || c == '_'))
            .map(|k| (*k).to_string())
            .collect();
        names.sort();
        names.dedup();
        names
    });
    &NAMES
}

fn keyword_doc(kw: &str) -> Option<&'static str> {
    Some(match kw {
        "let" => "`let` — declare a mutable variable",
        "const" => "`const` — declare an immutable binding",
        "fn" => "`fn` — declare a function",
        "if" => "`if` — conditional branch",
        "else" => "`else` — alternative branch",
        "for" => "`for` — loop over an iterable (or forever)",
        "break" => "`break` — exit the enclosing loop",
        "continue" => "`continue` — next loop iteration",
        "return" => "`return` — return from the current function",
        "try" => "`try` — begin a protected block",
        "catch" => "`catch` — handle a thrown value",
        "finally" => "`finally` — always-run cleanup block",
        "throw" => "`throw` — raise an exception",
        "import" => "`import` — bring names from another module",
        "export" => "`export` — expose a declaration from this module",
        "as" => "`as` — alias in an import",
        "yr" => "`yr` — start a Y routine (cooperative task)",
        "await" => "`await` — wait for a Y routine's value",
        "match" => "`match` — pattern-match a value",
        "null" => "`null` — the null value",
        "true" => "`true` — boolean true",
        "false" => "`false` — boolean false",
        _ => return None,
    })
}

fn decl_signature(d: &Decl) -> String {
    match d.kind {
        DeclKind::Fn => format!("fn {}({})", d.name, d.params.join(", ")),
        DeclKind::Let => format!("let {}", d.name),
        DeclKind::Const => format!("const {}", d.name),
        DeclKind::Import => format!("import {}", d.name),
        DeclKind::ForVar => format!("for {}", d.name),
        DeclKind::CatchVar => format!("catch {}", d.name),
    }
}

// ============================================================================
// Analysis
// ============================================================================

pub struct Analysis {
    pub tokens: Vec<Tok>,
    pub decls: Vec<Decl>,
    pub index: LineIndex,
}

pub fn analyze(text: &str) -> Analysis {
    let tokens = tokenize(text);
    let decls = collect_decls(&tokens);
    Analysis {
        index: LineIndex::new(text),
        tokens,
        decls,
    }
}

impl Analysis {
    fn token_at(&self, offset: usize) -> Option<&Tok> {
        self.tokens.iter().find(|t| {
            (matches!(t.kind, TokKind::Ident | TokKind::Keyword)
                && t.start <= offset
                && offset <= t.end)
                || (t.start <= offset && offset < t.end)
        })
    }

    fn ident_at(&self, offset: usize) -> Option<&Tok> {
        self.tokens
            .iter()
            .find(|t| matches!(t.kind, TokKind::Ident) && t.start <= offset && offset <= t.end)
    }

    fn decl_defining(&self, name: &str, at: usize) -> Option<&Decl> {
        self.decls
            .iter()
            .filter(|d| d.name == name)
            .min_by_key(|d| {
                // Prefer the closest preceding declaration; otherwise the first.
                if d.start <= at {
                    (0usize, at - d.start)
                } else {
                    (1usize, d.start - at)
                }
            })
    }

    /// Word immediately before (or containing) `offset`, plus its start offset.
    fn word_before<'a>(&self, text: &'a str, offset: usize) -> (usize, &'a str) {
        let mut start = offset;
        for (i, ch) in text.get(..offset).unwrap_or("").char_indices().rev() {
            if ch.is_alphanumeric() || ch == '_' {
                start = i;
            } else {
                break;
            }
        }
        (start, text.get(start..offset).unwrap_or(""))
    }

    fn member_context(&self, text: &str, word_start: usize) -> bool {
        text.get(..word_start)
            .unwrap_or("")
            .trim_end()
            .ends_with('.')
    }

    /// `textDocument/documentSymbol` result.
    pub fn symbols(&self, text: &str) -> Value {
        let items: Vec<Value> = self
            .decls
            .iter()
            // Keep every function, but avoid outlining locals and loop vars.
            .filter(|d| match d.kind {
                DeclKind::Fn => true,
                DeclKind::Let | DeclKind::Const | DeclKind::Import => d.depth == 0,
                _ => false,
            })
            .map(|d| {
                let range = span_json(&self.index, text, d.start, d.end);
                let kind = match d.kind {
                    DeclKind::Fn => 12,     // Function
                    DeclKind::Const => 14,  // Constant
                    DeclKind::Import => 13, // Variable
                    _ => 13,                // Variable
                };
                json!({
                    "name": d.name,
                    "kind": kind,
                    "detail": decl_signature(d),
                    "range": range,
                    "selectionRange": range,
                })
            })
            .collect();
        Value::Array(items)
    }

    /// `textDocument/hover` result (or `Value::Null`).
    pub fn hover(&self, text: &str, offset: usize) -> Value {
        let Some(tok) = self.token_at(offset) else {
            return Value::Null;
        };
        let range = span_json(&self.index, text, tok.start, tok.end);
        let (value, is_code) = if tok.kind == TokKind::Keyword {
            match keyword_doc(&tok.text) {
                Some(doc) => (doc.to_string(), false),
                None => return Value::Null,
            }
        } else if tok.kind != TokKind::Ident {
            return Value::Null;
        } else if let Some(d) = self
            .decls
            .iter()
            .find(|d| d.start == tok.start && d.name == tok.text)
            .or_else(|| self.decl_defining(&tok.text, tok.start))
        {
            (decl_signature(d), true)
        } else if BUILTIN_FUNCTIONS.contains_key(tok.text.as_str()) {
            (format!("fn {}(...)", tok.text), true)
        } else if member_names().iter().any(|m| m == &tok.text) {
            (format!("fn {}(...)", tok.text), true)
        } else {
            return Value::Null;
        };

        let mut md = String::new();
        if is_code {
            md.push_str("```ys\n");
            md.push_str(&value);
            md.push_str("\n```");
        } else {
            md.push_str(&value);
        }
        if let Some(d) = self.decl_defining(&tok.text, tok.start)
            && d.kind == DeclKind::Fn
            && !d.params.is_empty()
        {
            md.push_str(&format!("\n\nparameters: `{}`", d.params.join(", ")));
        }

        json!({
            "contents": { "kind": "markdown", "value": md },
            "range": range,
        })
    }

    /// `textDocument/completion` result.
    pub fn completion(&self, text: &str, offset: usize) -> Value {
        let (word_start, prefix) = self.word_before(text, offset);
        let member = self.member_context(text, word_start);

        let mut items: Vec<Value> = Vec::new();
        let mut seen = std::collections::HashSet::new();

        let mut push = |label: &str, kind: u32, detail: &str, items: &mut Vec<Value>| {
            if !label.starts_with(prefix) || !seen.insert(label.to_string()) {
                return;
            }
            items.push(json!({
                "label": label,
                "kind": kind,
                "detail": detail,
            }));
        };

        if member {
            for name in member_names() {
                push(name, 2 /* Method */, "method", &mut items);
            }
        } else {
            for kw in KEYWORDS {
                push(kw, 14 /* Keyword */, "keyword", &mut items);
            }
            for name in builtin_names() {
                push(name, 3 /* Function */, "builtin", &mut items);
            }
            for name in native_modules() {
                push(name, 3 /* Function */, "native", &mut items);
            }
            for d in &self.decls {
                let kind = match d.kind {
                    DeclKind::Fn => 3,
                    DeclKind::Const => 21,
                    DeclKind::Import => 9,
                    _ => 6,
                };
                let detail = decl_signature(d);
                push(&d.name, kind, &detail, &mut items);
            }
        }

        json!({ "isIncomplete": false, "items": items })
    }

    /// `textDocument/definition` result: a single `Location`, or `Value::Null`.
    pub fn definition(&self, text: &str, uri: &str, offset: usize) -> Value {
        let Some(tok) = self.ident_at(offset) else {
            return Value::Null;
        };
        let Some(d) = self.decl_defining(&tok.text, tok.start) else {
            return Value::Null;
        };
        let range = span_json(&self.index, text, d.start, d.end);
        json!({ "uri": uri, "range": range })
    }
}

// ============================================================================
// Diagnostics (delegated to the real compiler)
// ============================================================================

/// Extract the first `line N` / `line[N]` number from a compiler message.
pub fn extract_line(msg: &str) -> Option<u32> {
    let mut i = 0usize;
    while i < msg.len() {
        let Some(rest) = msg.get(i..) else {
            return None;
        };
        if rest.starts_with("line") {
            let mut j = i + 4;
            while j < msg.len() && !msg.as_bytes()[j].is_ascii_digit() {
                if msg.as_bytes()[j] == b'\n' {
                    break;
                }
                j += 1;
            }
            let digits = j;
            while j < msg.len() && msg.as_bytes()[j].is_ascii_digit() {
                j += 1;
            }
            if j > digits
                && let Ok(n) = msg[digits..j].parse::<u32>()
            {
                return Some(n);
            }
        }
        i += rest.chars().next().map(char::len_utf8).unwrap_or(1);
    }
    None
}

fn line_range(text: &str, index: &LineIndex, line_1based: u32) -> Value {
    let lines = index.line_count();
    let line = (line_1based.max(1) as usize - 1).min(lines.saturating_sub(1));
    let content = index.line_text(text, line);
    let end_char = content.encode_utf16().count().max(1) as u32;
    json!({
        "start": { "line": line as u32, "character": 0 },
        "end": { "line": line as u32, "character": end_char },
    })
}

/// Diagnostics for `text`, using the real YS compiler.
pub fn diagnostics(text: &str) -> Vec<Value> {
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        ys_core::compiler::compile_to_module("buffer.ys", text)
    }));
    match result {
        Ok(Ok(_)) => Vec::new(),
        Ok(Err(msg)) => {
            let index = LineIndex::new(text);
            let line = extract_line(&msg).unwrap_or(1);
            vec![json!({
                "range": line_range(text, &index, line),
                "severity": 1,
                "source": "ys",
                "message": msg,
            })]
        }
        Err(_) => {
            let index = LineIndex::new(text);
            vec![json!({
                "range": line_range(text, &index, 1),
                "severity": 1,
                "source": "ys",
                "message": "internal compiler error while analysing the document",
            })]
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "\
fn add(a, b) {
    let s = a + b
    return s
}
let total = add(2, 3)
println(total)
";

    #[test]
    fn tokenizer_matches_basic_kinds() {
        let toks = tokenize("let x = 1 + 2 // hi\nfn f(a) { }");
        let idents: Vec<&str> = toks
            .iter()
            .filter(|t| t.kind == TokKind::Ident)
            .map(|t| t.text.as_str())
            .collect();
        assert_eq!(idents, vec!["x", "f", "a"]);
        assert!(
            toks.iter()
                .any(|t| t.kind == TokKind::Keyword && t.text == "let")
        );
        assert!(
            toks.iter()
                .any(|t| t.kind == TokKind::Number && t.text == "1")
        );
        // Comments are skipped.
        assert!(!toks.iter().any(|t| t.text.contains("hi")));
    }

    #[test]
    fn declarations_are_collected() {
        let a = analyze(SAMPLE);
        let names: Vec<&str> = a.decls.iter().map(|d| d.name.as_str()).collect();
        assert!(names.contains(&"add"));
        assert!(names.contains(&"total"));
        let add = a.decls.iter().find(|d| d.name == "add").unwrap();
        assert_eq!(add.kind, DeclKind::Fn);
        assert_eq!(add.params, vec!["a".to_string(), "b".to_string()]);
    }

    #[test]
    fn symbols_include_functions() {
        let a = analyze(SAMPLE);
        let syms = a.symbols(SAMPLE);
        let arr = syms.as_array().unwrap();
        assert!(arr.iter().any(|s| s["name"] == "add" && s["kind"] == 12));
        assert!(arr.iter().any(|s| s["name"] == "total"));
    }

    #[test]
    fn hover_on_function_and_local() {
        let a = analyze(SAMPLE);
        let add_off = SAMPLE.find("fn add").unwrap() + 3;
        let h = a.hover(SAMPLE, add_off);
        assert!(
            h["contents"]["value"]
                .as_str()
                .unwrap()
                .contains("fn add(a, b)")
        );

        let total_use = SAMPLE.rfind("total").unwrap();
        let h = a.hover(SAMPLE, total_use);
        assert!(
            h["contents"]["value"]
                .as_str()
                .unwrap()
                .contains("let total")
        );
    }

    #[test]
    fn completion_has_builtins_and_decls() {
        let a = analyze(SAMPLE);
        let off = SAMPLE.len();
        let c = a.completion(SAMPLE, off);
        let labels: Vec<&str> = c["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| i["label"].as_str().unwrap())
            .collect();
        assert!(labels.contains(&"println"));
        assert!(labels.contains(&"add"));
        assert!(labels.contains(&"let"));
    }

    #[test]
    fn member_completion_after_dot() {
        let text = "let s = \"hi\"\ns.";
        let a = analyze(text);
        let c = a.completion(text, text.len());
        let labels: Vec<&str> = c["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| i["label"].as_str().unwrap())
            .collect();
        assert!(labels.contains(&"len"));
        assert!(!labels.contains(&"let"));
    }

    #[test]
    fn definition_points_at_declaration() {
        let a = analyze(SAMPLE);
        let use_off = SAMPLE.rfind("add").unwrap();
        let d = a.definition(SAMPLE, "file:///x.ys", use_off);
        assert_eq!(d["uri"], "file:///x.ys");
        let decl = &a.decls.iter().find(|d| d.name == "add").unwrap();
        assert_eq!(d["range"]["start"]["line"], 0);
        assert_eq!(d["range"]["start"]["character"], decl.start as u32 - 0);
    }

    #[test]
    fn extract_line_variants() {
        assert_eq!(extract_line("boom on line 7"), Some(7));
        assert_eq!(extract_line("loop at line[12]"), Some(12));
        assert_eq!(extract_line("no position here"), None);
    }

    #[test]
    fn diagnostics_report_errors_and_clear() {
        assert!(diagnostics(SAMPLE).is_empty());
        let bad = "fn f() {\n    let = 1\n}\n";
        let d = diagnostics(bad);
        assert!(!d.is_empty());
        assert_eq!(d[0]["severity"], 1);
    }

    #[test]
    fn for_loop_declares_only_loop_variables() {
        let text = "for k, v in obj {\n    print(k, v)\n}\n";
        let a = analyze(text);
        let names: Vec<&str> = a.decls.iter().map(|d| d.name.as_str()).collect();
        assert_eq!(names, vec!["k", "v"]);
    }

    #[test]
    fn member_completion_excludes_operators() {
        let text = "let s = \"hi\"\ns.";
        let a = analyze(text);
        let c = a.completion(text, text.len());
        let labels: Vec<&str> = c["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| i["label"].as_str().unwrap())
            .collect();
        assert!(labels.contains(&"len"));
        assert!(!labels.contains(&"+"));
        assert!(!labels.contains(&"$next"));
    }

    #[test]
    fn line_index_roundtrip() {
        let text = "abc\ndef\n";
        let idx = LineIndex::new(text);
        let off = text.find('d').unwrap();
        assert_eq!(idx.position(text, off), (1, 0));
        let off2 = idx.offset(text, 1, 1);
        assert_eq!(&text[off2..off2 + 1], "e");
    }
}
