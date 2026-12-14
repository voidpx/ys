//! Debug Adapter Protocol (DAP) server.
//!
//! `ys dap` speaks DAP over stdin/stdout and is driven by the VS Code
//! extension. It reuses the interpreter's [`Debugger`] instruction hook: when
//! execution reaches a breakpoint or a step completes, the hook sends a
//! `stopped` event and reads DAP requests until the client resumes.

use std::collections::VecDeque;
use std::io::{self, BufRead, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Condvar, Mutex};

use serde_json::{Value as Json, json};

use ys_core::compiler;
use ys_core::module::{Function, Module};
use ys_core::rt::{Frame, Value, YsCallFrame};
use ys_core::vm::{DebugContext, Debugger, OutputSink, YsVM, YsVMConfig};

// ============================================================================
// Public entry point
// ============================================================================

/// Run the debug adapter until the client disconnects. Returns a process exit
/// code.
pub fn run(program_hint: Option<String>) -> i32 {
    let dap: &'static Dap = Box::leak(Box::new(Dap::new()));
    dap.start_input_reader();

    let mut launch_hint = program_hint;
    let mut configured = false;

    // ---- pre-run: initialize / launch / setBreakpoints / configurationDone ----
    while !configured {
        let Some(msg) = dap.next_message() else {
            return 1;
        };
        if msg["type"] != "request" {
            continue;
        }
        let seq = msg["seq"].as_i64().unwrap_or(0);
        let command = msg["command"].as_str().unwrap_or("").to_string();
        match command.as_str() {
            "initialize" => {
                dap.respond(seq, &command, true, capabilities());
                dap.event("initialized", json!({}));
            }
            "launch" => match dap.prepare_launch(&msg["arguments"]) {
                Ok(program) => {
                    launch_hint = Some(program);
                    dap.respond(seq, &command, true, json!({}));
                }
                Err(e) => dap.error(seq, &command, &e),
            },
            "attach" => dap.error(seq, &command, "attach is not supported"),
            "setBreakpoints" => dap.set_breakpoints(seq, &msg["arguments"], &command),
            "setExceptionBreakpoints" | "setFunctionBreakpoints" => {
                dap.respond(seq, &command, true, json!({}))
            }
            "threads" => dap.respond(seq, &command, true, json!({ "threads": main_thread() })),
            "configurationDone" => {
                dap.respond(seq, &command, true, json!({}));
                configured = true;
            }
            "disconnect" | "terminate" => {
                dap.respond(seq, &command, true, json!({}));
                return 0;
            }
            _ => dap.error(seq, &command, "unsupported request before launch"),
        }
    }

    // ---- run ----
    let module = { dap.inner.lock().unwrap().module };
    let Some(module) = module else {
        dap.event("terminated", json!({}));
        if launch_hint.is_none() {
            dap.error_event("no program to launch");
        }
        return 0;
    };

    // Prove the session attached: this line shows up in the Debug Console, so a
    // blank console means the client is not talking to this adapter.
    let (program, cwd) = {
        let inner = dap.inner.lock().unwrap();
        (inner.program.clone(), inner.cwd.clone())
    };
    if let Some(program) = &program {
        let path = resolve_program(program, cwd.as_deref());
        dap.event(
            "output",
            json!({
                "category": "console",
                "output": format!("YS debugger attached: {path}\n"),
            }),
        );
    }

    let mut config = YsVMConfig::new(false, true);
    config.debugger = Some(dap as &'static dyn Debugger);
    config.output_sink = Some(dap as &'static dyn OutputSink);
    let vm = YsVM::new(config);
    let code = vm.run_module(module);

    dap.event("exited", json!({ "exitCode": code as i64 }));
    dap.event("terminated", json!({}));

    // ---- post-run: wait for the client to say goodbye ----
    while let Some(msg) = dap.next_message() {
        if msg["type"] != "request" {
            continue;
        }
        let seq = msg["seq"].as_i64().unwrap_or(0);
        let command = msg["command"].as_str().unwrap_or("").to_string();
        match command.as_str() {
            "disconnect" | "terminate" => {
                dap.respond(seq, &command, true, json!({}));
                break;
            }
            // The threads view may refresh after the program ended; answer
            // with an empty list instead of failing the request.
            "threads" => dap.respond(seq, &command, true, json!({ "threads": [] })),
            _ => dap.error(seq, &command, "the program has terminated"),
        }
    }
    0
}

// ============================================================================
// State
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Continue,
    StepIn,
    StepOver,
    StepOut,
}

#[derive(Debug, Clone)]
struct Breakpoint {
    line: u32,
    source: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Site {
    module: String,
    func: usize,
    ip: usize,
}

#[derive(Debug, Clone)]
struct Anchor {
    yr: u64,
    depth: usize,
    line: Option<u32>,
    site: Site,
}

#[derive(Debug)]
struct Inner {
    program: Option<String>,
    cwd: Option<String>,
    module: Option<&'static Module>,
    breakpoints: Vec<Breakpoint>,
    mode: Mode,
    anchor: Option<Anchor>,
    stop_on_entry: bool,
    started: bool,
    /// Set by a `pause` request while the program is running.
    pause_requested: bool,
}

struct Dap {
    out: Mutex<io::Stdout>,
    seq: AtomicI64,
    inner: Mutex<Inner>,
    /// Held while a routine is stopped so only one routine serves DAP requests.
    /// Other routines reaching a breakpoint wait here instead of emitting a
    /// second `stopped` event (and interleaving requests/answers).
    stop_gate: Mutex<()>,
    /// Requests read from stdin by the reader thread. Holding them here lets
    /// the adapter answer requests (`pause`, `setBreakpoints`, `disconnect`)
    /// while the program is running, instead of only when it stops or exits.
    inbox: Mutex<VecDeque<Json>>,
    inbox_signal: Condvar,
    input_closed: AtomicBool,
}

impl std::fmt::Debug for Dap {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ys::dap::Dap")
    }
}

impl Dap {
    fn new() -> Self {
        Self {
            out: Mutex::new(io::stdout()),
            seq: AtomicI64::new(1),
            inner: Mutex::new(Inner {
                program: None,
                cwd: None,
                module: None,
                breakpoints: Vec::new(),
                mode: Mode::Continue,
                anchor: None,
                stop_on_entry: false,
                started: false,
                pause_requested: false,
            }),
            stop_gate: Mutex::new(()),
            inbox: Mutex::new(VecDeque::new()),
            inbox_signal: Condvar::new(),
            input_closed: AtomicBool::new(false),
        }
    }

    fn next_seq(&self) -> i64 {
        self.seq.fetch_add(1, Ordering::SeqCst)
    }

    fn handle_terminate(&self, msg: &serde_json::Value) {
        if msg["type"] == "request" {
            let seq = msg["seq"].as_i64().unwrap_or(0);
            let command = msg["command"].as_str().unwrap_or("").to_string();
            match command.as_str() {
                "disconnect" | "terminate" => { // process the terminate request immediately
                    self.respond(seq, &command, true, json!({}));
                    std::process::exit(0);
                }
                _ => {}
            }
        }

    }

    /// Read DAP messages on a background thread so the adapter can answer
    /// requests (pause, breakpoints, terminate) while the VM is running: the
    /// instruction hook drains [`Self::inbox`] instead of blocking on stdin.
    fn start_input_reader(&'static self) {
        std::thread::spawn(move || {
            while let Some(msg) = read_message() {
                self.handle_terminate(&msg);
                self.inbox.lock().unwrap().push_back(msg);
                self.inbox_signal.notify_all();
            }
            self.input_closed.store(true, Ordering::SeqCst);
            self.inbox_signal.notify_all();
        });
    }

    /// Block until the next message arrives (or the client disconnects).
    fn next_message(&self) -> Option<Json> {
        let mut inbox = self.inbox.lock().unwrap();
        loop {
            if let Some(msg) = inbox.pop_front() {
                return Some(msg);
            }
            if self.input_closed.load(Ordering::SeqCst) {
                return None;
            }
            inbox = self.inbox_signal.wait(inbox).unwrap();
        }
    }

    /// Take a queued message without blocking, if any.
    fn try_next_message(&self) -> Option<Json> {
        self.inbox.lock().unwrap().pop_front()
    }

    /// Service requests that arrive while the program runs. Only the routine
    /// holding the stop gate may do this, so a running program cannot steal
    /// requests that belong to a stopped routine.
    fn drain_requests(&self) {
        while let Some(msg) = self.try_next_message() {
            if msg["type"] != "request" {
                continue;
            }
            let seq = msg["seq"].as_i64().unwrap_or(0);
            let command = msg["command"].as_str().unwrap_or("").to_string();
            match command.as_str() {
                "setBreakpoints" => self.set_breakpoints(seq, &msg["arguments"], &command),
                "threads" => self.respond(seq, &command, true, json!({ "threads": main_thread() })),
                "pause" => {
                    self.inner.lock().unwrap().pause_requested = true;
                    self.respond(seq, &command, true, json!({}));
                }
                "setExceptionBreakpoints" | "setFunctionBreakpoints" => {
                    self.respond(seq, &command, true, json!({}))
                }
                "disconnect" | "terminate" => {
                    self.respond(seq, &command, true, json!({}));
                    std::process::exit(0);
                }
                _ => self.error(seq, &command, "the program is running"),
            }
        }
    }

    fn send(&self, msg: Json) {
        let body = match serde_json::to_vec(&msg) {
            Ok(b) => b,
            Err(_) => return,
        };
        let mut out = self.out.lock().unwrap();
        let _ = write!(out, "Content-Length: {}\r\n\r\n", body.len());
        let _ = out.write_all(&body);
        let _ = out.flush();
    }

    fn event(&self, event: &str, body: Json) {
        let seq = self.next_seq();
        self.send(json!({ "seq": seq, "type": "event", "event": event, "body": body }));
    }

    fn error_event(&self, message: &str) {
        self.event("output", json!({ "category": "stderr", "output": format!("{message}\n") }));
    }

    fn respond(&self, request_seq: i64, command: &str, success: bool, body: Json) {
        let seq = self.next_seq();
        self.send(json!({
            "seq": seq,
            "type": "response",
            "request_seq": request_seq,
            "success": success,
            "command": command,
            "body": body,
        }));
    }

    fn error(&self, request_seq: i64, command: &str, message: &str) {
        let seq = self.next_seq();
        self.send(json!({
            "seq": seq,
            "type": "response",
            "request_seq": request_seq,
            "success": false,
            "command": command,
            "message": message,
            "body": { "error": { "id": 1, "format": message } },
        }));
    }

    // ---- launch preparation ------------------------------------------------

    fn prepare_launch(&self, args: &Json) -> Result<String, String> {
        let cwd = args["cwd"].as_str().map(str::to_string);
        if let Some(cwd) = &cwd {
            let _ = std::env::set_current_dir(cwd);
        }
        let program = args["program"]
            .as_str()
            .ok_or_else(|| "launch requires a 'program' path".to_string())?;
        let path = resolve_program(program, cwd.as_deref());
        let source = std::fs::read_to_string(&path)
            .map_err(|e| format!("cannot read '{path}': {e}"))?;
        let module = compiler::compile_to_module(&path, &source)
            .map_err(|e| format!("compile error: {e}"))?;
        let leaked: &'static Module = Box::leak(Box::new(module));

        let mut inner = self.inner.lock().unwrap();
        // Breakpoints may arrive before `launch` (VS Code sends them right
        // after the `initialized` event), so snap them to executable lines now
        // that the module exists.
        for bp in inner.breakpoints.iter_mut() {
            if let Some(line) = resolve_line(leaked, &bp.source, bp.line) {
                bp.line = line;
            }
        }
        inner.program = Some(path.clone());
        inner.cwd = cwd;
        inner.module = Some(leaked);
        inner.stop_on_entry = args["stopOnEntry"].as_bool().unwrap_or(false);
        Ok(path)
    }

    // ---- breakpoints -------------------------------------------------------

    fn set_breakpoints(&self, seq: i64, args: &Json, command: &str) {
        let source = args["source"]["path"].as_str().unwrap_or("").to_string();
        let module = { self.inner.lock().unwrap().module };
        let mut new_bps = Vec::new();
        let mut results = Vec::new();
        if let Some(list) = args["breakpoints"].as_array() {
            for bp in list {
                let requested = bp["line"].as_u64().unwrap_or(0) as u32;
                // Line tables only contain lines that start an instruction; a
                // breakpoint on a declaration, brace or blank line would never
                // hit. Slide it forward to the next executable line.
                let (line, verified) = match module {
                    Some(m) => match resolve_line(m, &source, requested) {
                        Some(line) => (line, true),
                        None => (requested, false),
                    },
                    None => (requested, true),
                };
                new_bps.push(Breakpoint {
                    line,
                    source: source.clone(),
                });
                results.push(json!({ "verified": verified, "line": line }));
            }
        }
        {
            let mut inner = self.inner.lock().unwrap();
            inner.breakpoints.retain(|b| b.source != source);
            inner.breakpoints.extend(new_bps);
        }
        self.respond(seq, command, true, json!({ "breakpoints": results }));
    }

    // ---- stopped request handling -----------------------------------------

    fn serve_stopped(&self, ctx: &mut DebugContext<'_>, depth: usize, line: Option<u32>, site: &Site) {
        loop {
            let Some(msg) = self.next_message() else {
                std::process::exit(0);
            };
            if msg["type"] != "request" {
                continue;
            }
            let seq = msg["seq"].as_i64().unwrap_or(0);
            let command = msg["command"].as_str().unwrap_or("").to_string();
            match command.as_str() {
                "continue" => {
                    {
                        let mut inner = self.inner.lock().unwrap();
                        inner.mode = Mode::Continue;
                        inner.anchor = None;
                    }
                    self.respond(seq, &command, true, json!({ "allThreadsContinued": true }));
                    return;
                }
                "next" | "stepOver" | "stepIn" => {
                    {
                        let mut inner = self.inner.lock().unwrap();
                        inner.mode = if command == "stepIn" {
                            Mode::StepIn
                        } else {
                            Mode::StepOver
                        };
                        inner.anchor = Some(Anchor {
                            yr: ctx.yr.id,
                            depth,
                            line,
                            site: site.clone(),
                        });
                    }
                    self.respond(seq, &command, true, json!({}));
                    return;
                }
                "stepOut" => {
                    {
                        let mut inner = self.inner.lock().unwrap();
                        inner.mode = Mode::StepOut;
                        inner.anchor = Some(Anchor {
                            yr: ctx.yr.id,
                            depth,
                            line,
                            site: site.clone(),
                        });
                    }
                    self.respond(seq, &command, true, json!({}));
                    return;
                }
                "threads" => {
                    self.respond(seq, &command, true, json!({ "threads": main_thread() }));
                }
                "stackTrace" => self.stack_trace(ctx, seq),
                "scopes" => self.scopes(ctx, seq, &msg["arguments"], &command),
                "variables" => self.variables(ctx, seq, &msg["arguments"], &command),
                "evaluate" => self.evaluate(ctx, seq, &msg["arguments"], &command),
                "setBreakpoints" => self.set_breakpoints(seq, &msg["arguments"], &command),
                "setExceptionBreakpoints" | "pause" => {
                    self.respond(seq, &command, true, json!({}));
                }
                "disconnect" | "terminate" => {
                    self.respond(seq, &command, true, json!({}));
                    std::process::exit(0);
                }
                _ => self.error(seq, &command, "unsupported request while stopped"),
            }
        }
    }

    fn stack_trace(&self, ctx: &DebugContext<'_>, seq: i64) {
        let frames = &ctx.call_stack.frames;
        let n = frames.len();
        let mut out = Vec::with_capacity(n);
        for (i, cf) in frames.iter().enumerate().rev() {
            let index = n - 1 - i;
            let id = 100 + index as i64;
            match &cf.frame {
                Frame::YsCallFrame(f) => {
                    let line = f.func.line_at(f.ip).unwrap_or(1);
                    out.push(json!({
                        "id": id,
                        "name": f.function_name,
                        "line": line,
                        "column": 1,
                        "source": self.source_json(&f.module.name),
                    }));
                }
                Frame::NativeMethodFrame(f) => out.push(json!({
                    "id": id,
                    "name": f.func_name,
                    "line": 1,
                    "column": 1,
                })),
            }
        }
        self.respond(
            seq,
            "stackTrace",
            true,
            json!({ "stackFrames": out, "totalFrames": n }),
        );
    }

    fn scopes(&self, ctx: &DebugContext<'_>, seq: i64, args: &Json, command: &str) {
        let Some(index) = frame_index(args) else {
            self.error(seq, command, "invalid frameId");
            return;
        };
        if index >= ctx.call_stack.frames.len() {
            self.error(seq, command, "frameId out of range");
            return;
        }
        self.respond(
            seq,
            command,
            true,
            json!({
                "scopes": [
                    { "name": "Locals", "variablesReference": 1_000_000 + index as i64, "expensive": false },
                    { "name": "Upvalues", "variablesReference": 2_000_000 + index as i64, "expensive": false },
                ]
            }),
        );
    }

    fn variables(&self, ctx: &DebugContext<'_>, seq: i64, args: &Json, command: &str) {
        let reference = args["variablesReference"].as_i64().unwrap_or(0);
        let n = ctx.call_stack.frames.len();
        let (kind, index) = if reference >= 2_000_000 {
            (2, (reference - 2_000_000) as usize)
        } else if reference >= 1_000_000 {
            (1, (reference - 1_000_000) as usize)
        } else {
            (0, 0)
        };
        if kind == 0 || index >= n {
            self.respond(seq, command, true, json!({ "variables": [] }));
            return;
        }
        let cf = &ctx.call_stack.frames[n - 1 - index];
        let mut vars = Vec::new();
        if let Frame::YsCallFrame(f) = &cf.frame {
            if kind == 1 {
                for local in f.func.locals_at(f.ip) {
                    if let Some((v, _)) = cf.local_variables.get(local.slot as usize) {
                        vars.push(variable_json(&local.name, *v));
                    }
                }
            } else {
                for (i, name) in f.func.debug_info.upvalues.iter().enumerate() {
                    if let Some(v) = f.upvalues.get(i) {
                        vars.push(variable_json(name, *v));
                    }
                }
            }
        }
        self.respond(seq, command, true, json!({ "variables": vars }));
    }

    fn evaluate(&self, ctx: &DebugContext<'_>, seq: i64, args: &Json, command: &str) {
        let expr = args["expression"].as_str().unwrap_or("").trim();
        let Some(index) = frame_index(args) else {
            self.error(seq, command, "invalid frameId");
            return;
        };
        if index >= ctx.call_stack.frames.len() {
            self.error(seq, command, "frameId out of range");
            return;
        }
        if expr.is_empty() || !expr.chars().all(|c| c.is_alphanumeric() || c == '_') {
            self.error(seq, command, "only simple variable names can be evaluated");
            return;
        }
        let cf = &ctx.call_stack.frames[ctx.call_stack.frames.len() - 1 - index];
        let Frame::YsCallFrame(f) = &cf.frame else {
            self.error(seq, command, "frame has no variables");
            return;
        };
        let found = f
            .func
            .locals_at(f.ip)
            .into_iter()
            .filter(|l| l.name == expr)
            .max_by_key(|l| l.start_ip)
            .and_then(|l| cf.local_variables.get(l.slot as usize).map(|(v, _)| *v))
            .or_else(|| {
                f.func
                    .debug_info
                    .upvalues
                    .iter()
                    .position(|n| n == expr)
                    .and_then(|i| f.upvalues.get(i).copied())
            });
        match found {
            Some(v) => {
                let type_name = v
                    .get_obj_type()
                    .map(|t| t.name().to_string())
                    .unwrap_or_else(|_| "?".into());
                self.respond(
                    seq,
                    command,
                    true,
                    json!({
                        "result": v.format().unwrap_or_else(|_| "<value>".into()),
                        "type": type_name,
                        "variablesReference": 0,
                    }),
                );
            }
            None => self.error(seq, command, &format!("no variable named '{expr}'")),
        }
    }

    fn source_json(&self, module_name: &str) -> Json {
        let path = resolve_program(module_name, self.inner.lock().unwrap().cwd.as_deref());
        let name = Path::new(&path)
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| module_name.to_string());
        json!({ "name": name, "path": path })
    }
}

// ============================================================================
// Instruction hook
// ============================================================================

impl Debugger for Dap {
    fn before_instruction(&self, mut ctx: DebugContext<'_>) {
        // Answer queued requests while the program runs. Skipped while another
        // routine is stopped so that routine keeps ownership of the client.
        if let Ok(_gate) = self.stop_gate.try_lock() {
            self.drain_requests();
        }

        let Some((depth, line, site, module_name, yr, func, ip)) = ({
            let Some(f) = current_frame(&ctx) else {
                return;
            };
            Some((
                ctx.call_stack.frames.len(),
                f.func.line_at(f.ip),
                Site {
                    module: f.module.name.clone(),
                    func: f.func_index,
                    ip: f.ip,
                },
                f.module.name.clone(),
                ctx.yr.id,
                f.func,
                f.ip,
            ))
        }) else {
            return;
        };

        let reason = {
            let mut inner = self.inner.lock().unwrap();
            let first = !inner.started;
            inner.started = true;
            if std::mem::take(&mut inner.pause_requested) {
                Some("pause")
            } else if first && inner.stop_on_entry {
                Some("entry")
            } else if inner.breakpoint_at(&module_name, func, ip) {
                Some("breakpoint")
            } else if inner.step_should_stop(yr, depth, line, &site) {
                Some("step")
            } else {
                None
            }
        };

        let Some(reason) = reason else {
            return;
        };

        // Only one routine may talk to the debug client at a time; routines are
        // scheduled on their own threads, so without this two of them could
        // emit interleaved `stopped` events and answers.
        let _gate = self.stop_gate.lock().unwrap_or_else(|e| e.into_inner());
        self.event(
            "stopped",
            json!({ "reason": reason, "threadId": 1, "allThreadsStopped": true }),
        );
        self.serve_stopped(&mut ctx, depth, line, &site);
    }
}

impl OutputSink for Dap {
    fn write(&self, text: &str, newline: bool) {
        let mut output = String::from(text);
        if newline {
            output.push('\n');
        }
        self.event("output", json!({ "category": "stdout", "output": output }));
    }

    /// Runtime errors go to the debug console instead of the adapter's stderr,
    /// which editors do not surface.
    fn write_stderr(&self, text: &str) {
        self.event(
            "output",
            json!({ "category": "stderr", "output": text, "group": "start" }),
        );
    }
}

impl Inner {
    fn breakpoint_at(&self, module_name: &str, func: &Function, ip: usize) -> bool {
        self.breakpoints.iter().any(|bp| {
            same_source(module_name, &bp.source)
                && func
                    .line_table
                    .iter()
                    .any(|e| e.offset == ip as u32 && e.line == bp.line)
        })
    }

    fn step_should_stop(&self, yr: u64, depth: usize, line: Option<u32>, site: &Site) -> bool {
        if self.mode == Mode::Continue {
            return false;
        }
        let Some(anchor) = &self.anchor else {
            return true;
        };
        if anchor.yr != yr {
            return false;
        }
        let changed = match (anchor.line, line) {
            (Some(a), Some(b)) => a != b,
            _ => *site != anchor.site,
        };
        match self.mode {
            Mode::Continue => false,
            Mode::StepIn => depth != anchor.depth || changed,
            Mode::StepOver => {
                if depth < anchor.depth {
                    true
                } else {
                    depth == anchor.depth && changed
                }
            }
            Mode::StepOut => depth < anchor.depth,
        }
    }
}

// ============================================================================
// Helpers
// ============================================================================

fn capabilities() -> Json {
    json!({
        "supportsConfigurationDoneRequest": true,
        "supportsEvaluateForHovers": true,
        "supportsTerminateRequest": true,
        "supportsFunctionBreakpoints": false,
        "supportsConditionalBreakpoints": false,
        "supportsSetVariable": false,
        "supportsSingleThreadExecutionRequests": false,
    })
}

/// The single DAP thread the adapter reports to the client.
fn main_thread() -> Json {
    json!([{ "id": 1, "name": "main" }])
}

fn current_frame<'a>(ctx: &'a DebugContext<'_>) -> Option<&'a YsCallFrame> {    match &ctx.call_stack.frames.last()?.frame {
        Frame::YsCallFrame(f) => Some(f),
        _ => None,
    }
}

fn frame_index(args: &Json) -> Option<usize> {
    let id = args["frameId"].as_i64()?;
    if id < 100 {
        return None;
    }
    Some((id - 100) as usize)
}

fn variable_json(name: &str, v: Value) -> Json {
    let type_name = v
        .get_obj_type()
        .map(|t| t.name().to_string())
        .unwrap_or_else(|_| "?".into());
    json!({
        "name": name,
        "value": v.format().unwrap_or_else(|_| "<value>".into()),
        "type": type_name,
        "variablesReference": 0,
    })
}

fn resolve_program(program: &str, cwd: Option<&str>) -> String {
    let p = Path::new(program);
    if p.is_absolute() {
        return program.to_string();
    }
    match cwd {
        Some(cwd) => PathBuf::from(cwd).join(p).to_string_lossy().into_owned(),
        None => program.to_string(),
    }
}

fn same_source(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    let pa = Path::new(a);
    let pb = Path::new(b);
    if pa.file_name().is_some() && pa.file_name() == pb.file_name() {
        return true;
    }
    matches!(
        (std::fs::canonicalize(pa), std::fs::canonicalize(pb)),
        (Ok(x), Ok(y)) if x == y
    )
}

/// Map a requested breakpoint line to the first line in `module` that starts an
/// instruction at or after it. Returns `None` when the source is not part of the
/// module or no instruction is at/after the line.
fn resolve_line(module: &Module, source: &str, line: u32) -> Option<u32> {
    if !same_source(&module.name, source) {
        return None;
    }
    module
        .functions
        .iter()
        .flat_map(|f| f.line_table.iter())
        .map(|e| e.line)
        .filter(|&l| l >= line)
        .min()
}

// ============================================================================
// DAP framing
// ============================================================================

fn read_message() -> Option<Json> {
    let stdin = io::stdin();
    let mut reader = stdin.lock();
    let mut len: Option<usize> = None;
    loop {
        let mut line = String::new();
        let n = reader.read_line(&mut line).ok()?;
        if n == 0 {
            return None;
        }
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed.is_empty() {
            break;
        }
        if let Some(rest) = trimmed.strip_prefix("Content-Length:") {
            len = rest.trim().parse::<usize>().ok();
        }
    }
    let len = len?;
    let mut buf = vec![0u8; len];
    reader.read_exact(&mut buf).ok()?;
    serde_json::from_slice(&buf).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_source_matches_file_names() {
        assert!(same_source("/a/b/prog.ys", "prog.ys"));
        assert!(same_source("/a/b/prog.ys", "/a/b/prog.ys"));
        assert!(!same_source("a.ys", "b.ys"));
    }

    #[test]
    fn frame_index_roundtrip() {
        assert_eq!(frame_index(&json!({ "frameId": 100 })), Some(0));
        assert_eq!(frame_index(&json!({ "frameId": 102 })), Some(2));
        assert_eq!(frame_index(&json!({ "frameId": 1 })), None);
    }

    #[test]
    fn resolve_relative_to_cwd() {
        assert_eq!(resolve_program("p.ys", Some("/tmp")), "/tmp/p.ys");
        assert_eq!(resolve_program("/abs/p.ys", Some("/tmp")), "/abs/p.ys");
    }

    #[test]
    fn step_logic_steps_over_lines() {
        let inner = Inner {
            program: None,
            cwd: None,
            module: None,
            breakpoints: Vec::new(),
            mode: Mode::StepOver,
            anchor: Some(Anchor {
                yr: 1,
                depth: 2,
                line: Some(10),
                site: Site {
                    module: "m".into(),
                    func: 0,
                    ip: 5,
                },
            }),
            stop_on_entry: false,
            started: true,
            pause_requested: false,
        };
        // Same line: keep going.
        assert!(!inner.step_should_stop(
            1,
            2,
            Some(10),
            &Site {
                module: "m".into(),
                func: 0,
                ip: 9
            }
        ));
        // New line at the same depth: stop.
        assert!(inner.step_should_stop(
            1,
            2,
            Some(11),
            &Site {
                module: "m".into(),
                func: 0,
                ip: 20
            }
        ));
        // Caller depth: stop.
        assert!(inner.step_should_stop(
            1,
            1,
            Some(3),
            &Site {
                module: "m".into(),
                func: 1,
                ip: 0
            }
        ));
    }
}
