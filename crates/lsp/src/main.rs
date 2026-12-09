//! `ys-lsp` — a Language Server Protocol implementation for the YS language.

mod analysis;
mod protocol;
mod server;

use std::io::{self, BufWriter};

use server::Server;

fn main() {
    let mut reader = io::stdin().lock();
    let mut writer = BufWriter::new(io::stdout().lock());
    let mut server = Server::new();

    loop {
        let msg = match protocol::read_message(&mut reader) {
            Ok(Some(msg)) => msg,
            Ok(None) => break,
            Err(e) => {
                eprintln!("ys-lsp: read error: {e}");
                break;
            }
        };

        for out in server.handle(msg) {
            if let Err(e) = protocol::write_message(&mut writer, &out) {
                eprintln!("ys-lsp: write error: {e}");
                return;
            }
        }

        if server.should_exit() {
            break;
        }
    }

    // Per the LSP spec, exit with an error unless `shutdown` was received.
    let code = if server.shutdown_received() { 0 } else { 1 };
    std::process::exit(code);
}
