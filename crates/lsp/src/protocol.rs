//! Minimal JSON-RPC framing for the Language Server Protocol.
//!
//! LSP messages are `Content-Length`-framed JSON objects over stdin/stdout.

use std::io::{self, BufRead, Write};

use serde_json::Value;

/// Read one LSP message. Returns `Ok(None)` on clean EOF.
pub fn read_message(r: &mut impl BufRead) -> io::Result<Option<Value>> {
    let mut content_length: Option<usize> = None;
    loop {
        let mut line = String::new();
        let n = r.read_line(&mut line)?;
        if n == 0 {
            return Ok(None);
        }
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed.is_empty() {
            break;
        }
        if let Some(rest) = trimmed.strip_prefix("Content-Length:") {
            content_length = Some(rest.trim().parse::<usize>().map_err(|_| {
                io::Error::new(io::ErrorKind::InvalidData, "invalid Content-Length")
            })?);
        }
        // Ignore other headers (e.g. Content-Type).
    }

    let Some(len) = content_length else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "message without Content-Length",
        ));
    };
    let mut buf = vec![0u8; len];
    r.read_exact(&mut buf)?;
    let value = serde_json::from_slice(&buf)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, format!("invalid JSON: {e}")))?;
    Ok(Some(value))
}

/// Write one LSP message, framed with its byte length.
pub fn write_message(w: &mut impl Write, msg: &Value) -> io::Result<()> {
    let body = serde_json::to_vec(msg)?;
    write!(w, "Content-Length: {}\r\n\r\n", body.len())?;
    w.write_all(&body)?;
    w.flush()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn frames_roundtrip() {
        let mut out = Vec::new();
        write_message(
            &mut out,
            &json!({"jsonrpc":"2.0","id":1,"method":"x","params":{}}),
        )
        .unwrap();
        let mut reader = io::Cursor::new(out);
        let msg = read_message(&mut reader).unwrap().unwrap();
        assert_eq!(msg["method"], "x");
        assert_eq!(msg["id"], 1);
        // A second read hits EOF.
        assert!(read_message(&mut reader).unwrap().is_none());
    }
}
