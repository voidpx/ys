//! End-to-end test for `ys dap`: spawn the adapter and speak DAP over stdio.

use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::Duration;

use serde_json::{Value, json};

/// How long a response may take before the adapter is considered hung.
const RESPONSE_TIMEOUT: Duration = Duration::from_secs(30);

struct Client {
    child: Child,
    stdin: ChildStdin,
    rx: Receiver<Value>,
    seq: i64,
}

impl Client {
    fn start() -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_ys"))
            .arg("dap")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .expect("spawn ys dap");
        let stdin = child.stdin.take().unwrap();
        let mut stdout = BufReader::new(child.stdout.take().unwrap());
        // Read frames on their own thread so a missing response fails the test
        // instead of blocking it forever.
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            loop {
                let Some(msg) = read_frame(&mut stdout) else {
                    return;
                };
                if tx.send(msg).is_err() {
                    return;
                }
            }
        });
        Self {
            child,
            stdin,
            rx,
            seq: 1,
        }
    }

    fn send(&mut self, mut msg: Value) {
        msg["seq"] = json!(self.seq);
        self.seq += 1;
        let body = serde_json::to_vec(&msg).unwrap();
        write!(self.stdin, "Content-Length: {}\r\n\r\n", body.len()).unwrap();
        self.stdin.write_all(&body).unwrap();
        self.stdin.flush().unwrap();
    }

    fn recv(&mut self) -> Value {
        match self.rx.recv_timeout(RESPONSE_TIMEOUT) {
            Ok(msg) => msg,
            Err(RecvTimeoutError::Timeout) => panic!("timed out waiting for the adapter"),
            Err(RecvTimeoutError::Disconnected) => panic!("adapter closed the connection"),
        }
    }

    /// Send a request and wait for its response, buffering any events seen.
    fn request(&mut self, msg: Value) -> (Value, Vec<Value>) {
        self.request_within(msg, RESPONSE_TIMEOUT)
    }

    fn request_within(&mut self, msg: Value, timeout: Duration) -> (Value, Vec<Value>) {
        let request_seq = self.seq;
        self.send(msg);
        let mut events = Vec::new();
        loop {
            let m = match self.rx.recv_timeout(timeout) {
                Ok(msg) => msg,
                Err(RecvTimeoutError::Timeout) => {
                    panic!("no response to request {request_seq} within {timeout:?}")
                }
                Err(RecvTimeoutError::Disconnected) => panic!("adapter closed the connection"),
            };
            if m["type"] == "response" && m["request_seq"] == json!(request_seq) {
                return (m, events);
            }
            events.push(m);
        }
    }

    /// Read messages until an event with `name` arrives; returns (event, others).
    fn wait_event(&mut self, name: &str) -> (Value, Vec<Value>) {
        let mut others = Vec::new();
        loop {
            let m = self.recv();
            if m["type"] == "event" && m["event"] == name {
                return (m, others);
            }
            others.push(m);
        }
    }
}

fn read_frame(stdout: &mut BufReader<std::process::ChildStdout>) -> Option<Value> {
    let mut len = None;
    loop {
        let mut line = String::new();
        if stdout.read_line(&mut line).ok()? == 0 {
            return None;
        }
        let t = line.trim_end_matches(['\r', '\n']);
        if t.is_empty() {
            break;
        }
        if let Some(v) = t.strip_prefix("Content-Length:") {
            len = v.trim().parse().ok();
        }
    }
    let mut buf = vec![0u8; len?];
    stdout.read_exact(&mut buf).ok()?;
    serde_json::from_slice(&buf).ok()
}

fn temp_program() -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("ys_dap_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("prog.ys");
    std::fs::write(
        &path,
        "fn add(a, b) {\n    let s = a + b\n    return s\n}\nprintln(add(2, 3))\n",
    )
    .unwrap();
    path
}

#[test]
fn dap_breaks_steps_inspects_and_exits() {
    let program = temp_program();
    let program_str = program.to_string_lossy().into_owned();
    let cwd = program.parent().unwrap().to_string_lossy().into_owned();
    let mut c = Client::start();

    // initialize -> response + initialized event
    let (init, _) = c.request(json!({"type":"request","command":"initialize","arguments":{"clientID":"test","adapterID":"ys"}}));
    assert_eq!(init["success"], true, "{init}");
    // The DAP spec defines InitializeResponse.body as `Capabilities`, i.e. the
    // flags sit at the top level. Wrapping them in a "capabilities" object hides
    // them from clients such as VS Code, which then never sends
    // `configurationDone` and the program never starts.
    assert_eq!(init["body"]["supportsConfigurationDoneRequest"], true, "{init}");
    assert!(init["body"]["capabilities"].is_null(), "{init}");
    let (initialized, _) = c.wait_event("initialized");
    assert_eq!(initialized["event"], "initialized");

    // launch
    let (launch, _) = c.request(json!({
        "type":"request","command":"launch",
        "arguments":{"program": program_str, "cwd": cwd, "stopOnEntry": false}
    }));
    assert_eq!(launch["success"], true, "{launch}");

    // breakpoint on line 2 (first statement of `add`)
    let (bp, _) = c.request(json!({
        "type":"request","command":"setBreakpoints",
        "arguments":{"source":{"path": program_str}, "breakpoints":[{"line":2}]}
    }));
    assert_eq!(bp["success"], true, "{bp}");
    assert_eq!(bp["body"]["breakpoints"][0]["verified"], true, "{bp}");

    // configurationDone then run to the breakpoint
    let (done, _) = c.request(json!({"type":"request","command":"configurationDone","arguments":{}}));
    assert_eq!(done["success"], true);
    let (stopped, _) = c.wait_event("stopped");
    assert_eq!(stopped["body"]["reason"], "breakpoint", "{stopped}");
    assert_eq!(stopped["body"]["threadId"], 1);

    // stackTrace: innermost frame is `add` on line 2
    let (st, _) = c.request(json!({"type":"request","command":"stackTrace","arguments":{"threadId":1}}));
    let frames = st["body"]["stackFrames"].as_array().unwrap();
    assert!(frames.len() >= 2, "{st}");
    assert_eq!(frames[0]["name"], "add", "{st}");
    assert_eq!(frames[0]["line"], 2, "{st}");
    assert_eq!(frames[0]["source"]["path"], program_str, "{st}");
    let frame_id = frames[0]["id"].as_i64().unwrap();

    // scopes -> locals reference
    let (sc, _) = c.request(json!({"type":"request","command":"scopes","arguments":{"frameId":frame_id}}));
    let scopes = sc["body"]["scopes"].as_array().unwrap();
    assert_eq!(scopes[0]["name"], "Locals", "{sc}");
    let locals_ref = scopes[0]["variablesReference"].as_i64().unwrap();

    // variables includes parameters a and b
    let (vars, _) = c.request(json!({"type":"request","command":"variables","arguments":{"variablesReference":locals_ref}}));
    let names: Vec<&str> = vars["body"]["variables"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v["name"].as_str().unwrap())
        .collect();
    assert!(names.contains(&"a"), "{vars}");
    assert!(names.contains(&"b"), "{vars}");

    // evaluate a parameter
    let (ev, _) = c.request(json!({"type":"request","command":"evaluate","arguments":{"expression":"a","frameId":frame_id}}));
    assert_eq!(ev["success"], true, "{ev}");
    assert_eq!(ev["body"]["result"], "2", "{ev}");

    // continue to completion
    let (cont, _) = c.request(json!({"type":"request","command":"continue","arguments":{"threadId":1}}));
    assert_eq!(cont["success"], true, "{cont}");
    let (exited, _) = c.wait_event("exited");
    assert_eq!(exited["body"]["exitCode"], 0, "{exited}");
    let (_terminated, _) = c.wait_event("terminated");

    let (dis, _) = c.request(json!({"type":"request","command":"disconnect","arguments":{}}));
    assert_eq!(dis["success"], true);
    let status = c.child.wait().unwrap();
    assert!(status.success(), "{status:?}");

    let _ = std::fs::remove_dir_all(program.parent().unwrap());
}

#[test]
fn dap_reports_program_output_as_events() {
    let dir = std::env::temp_dir().join(format!("ys_dap_out_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let program = dir.join("out.ys");
    std::fs::write(&program, "println(\"hello from ys\")\n").unwrap();
    let program_str = program.to_string_lossy().into_owned();
    let cwd = dir.to_string_lossy().into_owned();

    let mut c = Client::start();
    c.request(json!({"type":"request","command":"initialize","arguments":{}}));
    c.request(json!({
        "type":"request","command":"launch",
        "arguments":{"program": program_str, "cwd": cwd}
    }));
    c.request(json!({"type":"request","command":"configurationDone","arguments":{}}));

    // Collect events until terminated, looking for the program output.
    let mut saw_output = false;
    loop {
        let m = c.recv();
        if m["type"] == "event" && m["event"] == "output" {
            if m["body"]["output"].as_str().unwrap_or("").contains("hello from ys") {
                saw_output = true;
            }
        }
        if m["type"] == "event" && m["event"] == "terminated" {
            break;
        }
    }
    assert!(saw_output, "program output was not forwarded as a DAP output event");

    c.request(json!({"type":"request","command":"disconnect","arguments":{}}));
    let _ = c.child.wait();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn dap_stops_on_entry() {
    let program = temp_program();
    let program_str = program.to_string_lossy().into_owned();
    let cwd = program.parent().unwrap().to_string_lossy().into_owned();
    let mut c = Client::start();
    c.request(json!({"type":"request","command":"initialize","arguments":{}}));
    let (launch, _) = c.request(json!({
        "type":"request","command":"launch",
        "arguments":{"program": program_str, "cwd": cwd, "stopOnEntry": true}
    }));
    assert_eq!(launch["success"], true, "{launch}");
    c.request(json!({"type":"request","command":"configurationDone","arguments":{}}));

    let (stopped, _) = c.wait_event("stopped");
    assert_eq!(stopped["body"]["reason"], "entry", "{stopped}");

    c.request(json!({"type":"request","command":"continue","arguments":{"threadId":1}}));
    let _ = c.wait_event("terminated");
    c.request(json!({"type":"request","command":"disconnect","arguments":{}}));
    let _ = c.child.wait();
    let _ = std::fs::remove_dir_all(program.parent().unwrap());
}

#[test]
fn dap_step_in_and_over() {
    let dir = std::env::temp_dir().join(format!("ys_dap_step_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let program = dir.join("step.ys");
    std::fs::write(
        &program,
        "fn add(a, b) {\n    let s = a + b\n    return s\n}\nlet r = add(2, 3)\nprintln(r)\n",
    )
    .unwrap();
    let program_str = program.to_string_lossy().into_owned();
    let cwd = dir.to_string_lossy().into_owned();

    let mut c = Client::start();
    c.request(json!({"type":"request","command":"initialize","arguments":{}}));
    c.request(json!({
        "type":"request","command":"launch",
        "arguments":{"program": program_str, "cwd": cwd}
    }));
    // Break on the `let r = add(2, 3)` statement in __init__.
    c.request(json!({
        "type":"request","command":"setBreakpoints",
        "arguments":{"source":{"path": program_str}, "breakpoints":[{"line":5}]}
    }));
    c.request(json!({"type":"request","command":"configurationDone","arguments":{}}));
    let (stopped, _) = c.wait_event("stopped");
    assert_eq!(stopped["body"]["reason"], "breakpoint", "{stopped}");

    // Step into the call: land in `add` at its first statement (line 2).
    let (si, _) = c.request(json!({"type":"request","command":"stepIn","arguments":{"threadId":1}}));
    assert_eq!(si["success"], true, "{si}");
    let (stopped, _) = c.wait_event("stopped");
    assert_eq!(stopped["body"]["reason"], "step", "{stopped}");

    let (st, _) = c.request(json!({"type":"request","command":"stackTrace","arguments":{"threadId":1}}));
    let frames = st["body"]["stackFrames"].as_array().unwrap();
    assert_eq!(frames[0]["name"], "add", "{st}");
    assert_eq!(frames[0]["line"], 2, "{st}");

    // Step over: advance to `return s` (line 3) in the same frame.
    let (so, _) = c.request(json!({"type":"request","command":"next","arguments":{"threadId":1}}));
    assert_eq!(so["success"], true, "{so}");
    let (stopped, _) = c.wait_event("stopped");
    assert_eq!(stopped["body"]["reason"], "step", "{stopped}");
    let (st, _) = c.request(json!({"type":"request","command":"stackTrace","arguments":{"threadId":1}}));
    let frames = st["body"]["stackFrames"].as_array().unwrap();
    assert_eq!(frames[0]["name"], "add", "{st}");
    assert_eq!(frames[0]["line"], 3, "{st}");

    c.request(json!({"type":"request","command":"continue","arguments":{"threadId":1}}));
    let _ = c.wait_event("terminated");
    c.request(json!({"type":"request","command":"disconnect","arguments":{}}));
    let _ = c.child.wait();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn dap_slides_breakpoint_on_declaration_line_to_next_statement() {
    let dir = std::env::temp_dir().join(format!("ys_dap_slide_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let program = dir.join("slide.ys");
    // Line 3 is the closing brace of `greet` and starts no instruction, so the
    // breakpoint slides to line 4 (the `println` statement).
    std::fs::write(&program, "fn greet() {\n    return 42\n}\nprintln(greet())\n").unwrap();
    let program_str = program.to_string_lossy().into_owned();
    let cwd = dir.to_string_lossy().into_owned();

    let mut c = Client::start();
    c.request(json!({"type":"request","command":"initialize","arguments":{}}));
    c.request(json!({
        "type":"request","command":"launch",
        "arguments":{"program": program_str, "cwd": cwd}
    }));
    let (bp, _) = c.request(json!({
        "type":"request","command":"setBreakpoints",
        "arguments":{"source":{"path": program_str}, "breakpoints":[{"line":3}]}
    }));
    assert_eq!(bp["body"]["breakpoints"][0]["verified"], true, "{bp}");
    assert_eq!(bp["body"]["breakpoints"][0]["line"], 4, "{bp}");

    c.request(json!({"type":"request","command":"configurationDone","arguments":{}}));
    let (stopped, _) = c.wait_event("stopped");
    assert_eq!(stopped["body"]["reason"], "breakpoint", "{stopped}");
    let (st, _) = c.request(json!({"type":"request","command":"stackTrace","arguments":{"threadId":1}}));
    assert_eq!(st["body"]["stackFrames"][0]["line"], 4, "{st}");

    c.request(json!({"type":"request","command":"continue","arguments":{"threadId":1}}));
    let _ = c.wait_event("terminated");
    c.request(json!({"type":"request","command":"disconnect","arguments":{}}));
    let _ = c.child.wait();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn dap_unverified_breakpoint_past_end_of_source() {
    let program = temp_program();
    let program_str = program.to_string_lossy().into_owned();
    let cwd = program.parent().unwrap().to_string_lossy().into_owned();
    let mut c = Client::start();
    c.request(json!({"type":"request","command":"initialize","arguments":{}}));
    c.request(json!({
        "type":"request","command":"launch",
        "arguments":{"program": program_str, "cwd": cwd}
    }));
    let (bp, _) = c.request(json!({
        "type":"request","command":"setBreakpoints",
        "arguments":{"source":{"path": program_str}, "breakpoints":[{"line":999}]}
    }));
    assert_eq!(bp["body"]["breakpoints"][0]["verified"], false, "{bp}");
    c.request(json!({"type":"request","command":"disconnect","arguments":{}}));
    let _ = c.child.wait();
    let _ = std::fs::remove_dir_all(program.parent().unwrap());
}

/// A blank Debug Console is ambiguous, so the adapter announces itself: this
/// event is what tells the user (and us) that the session is attached.
#[test]
fn dap_announces_attachment() {
    let program = temp_program();
    let program_str = program.to_string_lossy().into_owned();
    let cwd = program.parent().unwrap().to_string_lossy().into_owned();
    let mut c = Client::start();
    c.request(json!({"type":"request","command":"initialize","arguments":{}}));
    c.request(json!({
        "type":"request","command":"launch",
        "arguments":{"program": program_str, "cwd": cwd}
    }));
    c.request(json!({"type":"request","command":"configurationDone","arguments":{}}));

    let mut banner = String::new();
    loop {
        let m = c.recv();
        if m["type"] == "event" && m["event"] == "output" && m["body"]["category"] == "console" {
            banner.push_str(m["body"]["output"].as_str().unwrap_or(""));
        }
        if m["type"] == "event" && m["event"] == "terminated" {
            break;
        }
    }
    assert!(banner.contains("YS debugger attached"), "{banner:?}");
    assert!(banner.contains("prog.ys"), "{banner:?}");

    c.request(json!({"type":"request","command":"disconnect","arguments":{}}));
    let _ = c.child.wait();
    let _ = std::fs::remove_dir_all(program.parent().unwrap());
}

#[test]
fn dap_answers_threads_before_launch() {
    let mut c = Client::start();
    c.request(json!({"type":"request","command":"initialize","arguments":{}}));
    c.wait_event("initialized");

    // Editors refresh the threads view as soon as `initialized` arrives, i.e.
    // before `launch`; the request must not fail.
    let (threads, _) = c.request(json!({"type":"request","command":"threads","arguments":{}}));
    assert_eq!(threads["success"], true, "{threads}");
    assert_eq!(threads["body"]["threads"][0]["id"], 1, "{threads}");

    c.request(json!({"type":"request","command":"disconnect","arguments":{}}));
    let _ = c.child.wait();
}

#[test]
fn dap_reports_runtime_errors_to_the_client() {
    let dir = std::env::temp_dir().join(format!("ys_dap_err_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let program = dir.join("err.ys");
    std::fs::write(&program, "println(\"hello\")\nthrow \"boom\"\n").unwrap();
    let program_str = program.to_string_lossy().into_owned();
    let cwd = dir.to_string_lossy().into_owned();

    let mut c = Client::start();
    c.request(json!({"type":"request","command":"initialize","arguments":{}}));
    c.request(json!({
        "type":"request","command":"launch",
        "arguments":{"program": program_str, "cwd": cwd}
    }));
    c.request(json!({"type":"request","command":"configurationDone","arguments":{}}));

    let mut stderr_output = String::new();
    loop {
        let m = c.recv();
        if m["type"] == "event" && m["event"] == "output" && m["body"]["category"] == "stderr" {
            stderr_output.push_str(m["body"]["output"].as_str().unwrap_or(""));
        }
        if m["type"] == "event" && m["event"] == "terminated" {
            break;
        }
    }
    assert!(
        stderr_output.contains("boom"),
        "runtime error was not forwarded to the client: {stderr_output:?}"
    );

    c.request(json!({"type":"request","command":"disconnect","arguments":{}}));
    let _ = c.child.wait();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn dap_serves_requests_while_the_program_runs() {
    let dir = std::env::temp_dir().join(format!("ys_dap_run_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let program = dir.join("spin.ys");
    std::fs::write(&program, "let n = 0\nfor {\n\tn = n + 1\n}\n").unwrap();
    let program_str = program.to_string_lossy().into_owned();
    let cwd = dir.to_string_lossy().into_owned();

    let mut c = Client::start();
    c.request(json!({"type":"request","command":"initialize","arguments":{}}));
    c.request(json!({
        "type":"request","command":"launch",
        "arguments":{"program": program_str, "cwd": cwd}
    }));
    c.request(json!({"type":"request","command":"configurationDone","arguments":{}}));

    // The program loops forever; these requests must still be answered.
    let (threads, _) = c.request_within(
        json!({"type":"request","command":"threads","arguments":{}}),
        Duration::from_secs(5),
    );
    assert_eq!(threads["success"], true, "{threads}");

    let (pause, _) = c.request_within(
        json!({"type":"request","command":"pause","arguments":{"threadId":1}}),
        Duration::from_secs(5),
    );
    assert_eq!(pause["success"], true, "{pause}");
    let (stopped, _) = c.wait_event("stopped");
    assert_eq!(stopped["body"]["reason"], "pause", "{stopped}");

    // Resuming and terminating also work while the loop keeps spinning.
    c.request(json!({"type":"request","command":"continue","arguments":{"threadId":1}}));
    let (dis, _) = c.request_within(
        json!({"type":"request","command":"disconnect","arguments":{}}),
        Duration::from_secs(5),
    );
    assert_eq!(dis["success"], true, "{dis}");
    let _ = c.child.wait();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn dap_routes_vm_dumps_to_the_client() {
    let dir = std::env::temp_dir().join(format!("ys_dap_dump_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let program = dir.join("dump.ys");
    std::fs::write(&program, "let a = 1\nprintHeapDump()\nprintVmDump()\n").unwrap();
    let program_str = program.to_string_lossy().into_owned();
    let cwd = dir.to_string_lossy().into_owned();

    let mut c = Client::start();
    c.request(json!({"type":"request","command":"initialize","arguments":{}}));
    c.request(json!({
        "type":"request","command":"launch",
        "arguments":{"program": program_str, "cwd": cwd}
    }));
    c.request(json!({"type":"request","command":"configurationDone","arguments":{}}));

    // The dumps used to be written straight to stdout, i.e. the protocol
    // channel; now they must arrive as output events and keep the stream valid.
    let mut output = String::new();
    loop {
        let m = c.recv();
        if m["type"] == "event" && m["event"] == "output" {
            output.push_str(m["body"]["output"].as_str().unwrap_or(""));
        }
        if m["type"] == "event" && m["event"] == "terminated" {
            break;
        }
    }
    assert!(output.contains("Number of heap objects"), "{output:?}");
    assert!(output.contains("VM STATE"), "{output:?}");

    c.request(json!({"type":"request","command":"disconnect","arguments":{}}));
    let _ = c.child.wait();
    let _ = std::fs::remove_dir_all(&dir);
}
