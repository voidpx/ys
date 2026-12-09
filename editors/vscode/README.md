# YS for VS Code

A VS Code extension for the YS language: TextMate syntax highlighting, the
`ys-lsp` language server (diagnostics, hover, completion, go-to-definition,
document symbols), and a debugger driven by the real YS VM (`ys dap`).

## Prerequisites

Build the language server once:

```bash
cd ../..            # ys-lsp
cargo build --release
# produces ../target/release/ys-lsp
```

The extension auto-detects the binary from the workspace
(`target/release/ys-lsp`, `ys-lsp/target/release/ys-lsp`,
`../ys-lsp/target/release/ys-lsp`) or `PATH`. Override it with the
**`ys.serverPath`** setting if needed.

## Try it (Extension Development Host)

```bash
cd editors/vscode
npm install
npm run compile
```

Then open this folder (`editors/vscode`) in VS Code and press **F5**
(“Run Extension”). In the new window open any `.ys` file.

## Install into VS Code

Build a VSIX and install it:

```bash
cd editors/vscode
npm install
npx @vscode/vsce package --out ys-lang.vsix
code --install-extension ys-lang.vsix
```

Alternatively, link the folder instead of packaging:

```bash
ln -s "$PWD" ~/.vscode/extensions/ys-lang-0.1.0
```

(Keep `node_modules/` and a compiled `out/` in place.)

## Debugging

The extension registers a debugger of type `ys`. It launches `ys dap`
(a Debug Adapter Protocol server in the interpreter) and forwards the program's
`print`/`println` output to the Debug Console.

- **F5** with a `.ys` file open, or the console’s run button, starts a session.
  A `launch.json` uses `"type": "ys"`:

```jsonc
{
  "type": "ys",
  "request": "launch",
  "name": "Debug YS file",
  "program": "${file}",
  "cwd": "${workspaceFolder}",
  "stopOnEntry": false
}
```

- **Command palette:** *YS: Debug Current File*.
- Breakpoints, step over / step in / step out, call stack, locals and upvalues,
  and evaluate (hover/REPL) for simple variable names are supported.
- Program `print`/`println` output is streamed to the **Debug Console** (not the
  Terminal) as it runs; interpretation errors appear there in red.

The debugger uses the release or debug build of `ys` found in the workspace
(`target/release/ys`, `target/debug/ys`) or `PATH`; set `ys.executablePath`
to override.

## Configuration

| Setting | Description |
|---|---|
| `ys.serverPath` | Absolute path to `ys-lsp`. Empty = auto-detect. |
| `ys.executablePath` | Absolute path to `ys` (used as `ys dap`). Empty = auto-detect. |
| `ys.trace.server` | `off` \| `messages` \| `verbose` LSP tracing. |
| `ys.trace.dap` | `off` \| `messages` — log DAP traffic with `ys dap` to the output channel. |

Command palette: **YS: Restart Language Server** (`ys.restartServer`).

## What you get

- **Syntax highlighting** for keywords, functions, strings, chars, numbers
  (dec/hex/bin/float), operators and comments.
- **Diagnostics** from the real YS compiler (lexer/parser/codegen).
- **Hover** with signatures and keyword documentation.
- **Completion** for keywords, builtins, declarations and `.`-members.
- **Go to definition** and **document symbols**.
- **Debugging** (breakpoints, stepping, stack, variables, output).
- Bracket matching, auto-closing pairs, and block indentation.

## Troubleshooting

- **The Debug Console is empty.** Program `print`/`println` output is written
  there, but only as the program executes. A `ys` session always starts with
  `YS debugger attached: <path>`. If that line is missing, the console you are
  looking at belongs to a different session — pick the `ys` session in the
  Debug Console's session dropdown (or check you are not looking at the
  **Terminal** panel). If a breakpoint sits on the first `print` statement
  (e.g. `test/channel.ys` line 9), the session pauses *before* it runs, so the
  console stays empty until you press **F5** to continue. `channel.ys` also
  `sleep`s 5 s per iteration.
- **Nothing happens at all on F5.** Make sure the selected configuration is
  **Debug YS file** (`"type": "ys"`), not the `lldb` configuration, which
  launches the Rust interpreter itself (and the interpreter then starts the
  REPL, since no script argument is passed).
- **Still stuck?** Set `"ys.trace.dap": "messages"` and run the session again:
  every DAP request, response and event is logged to the **YS Language Server**
  output channel (`[dap] --> launch …`, `[dap] <-- event output …`). An empty
  trace means VS Code never started the adapter.
- “Failed to start the YS language server” → build `ys-lsp` (release) or set
  `ys.serverPath`. The server’s stderr and messages appear in the
  **YS Language Server** output channel.
- If a language server process is stuck, run **YS: Restart Language Server**.

## Layout

```
package.json               extension manifest (language, grammar, settings)
language-configuration.json brackets / comments / indentation
syntaxes/ys.tmLanguage.json TextMate grammar
src/extension.ts           language client bootstrap
out/                       compiled extension (npm run compile)
```
