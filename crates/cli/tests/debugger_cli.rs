//! End-to-end smoke test for `ys debug`: breakpoints, named locals, `set`,
//! and resuming to program completion.

use std::{
    io::Write,
    process::{Command, Stdio},
};

#[test]
fn debugger_stops_prints_names_and_mutates_locals() {
    let dir = std::env::temp_dir().join(format!("ys_debugger_cli_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("prog.ys");
    std::fs::write(
        &file,
        "fn add(a, b) {\n    let s = a + b\n    println(\"before-return\")\n    return s\n}\nlet z = add(2, 3)\nprintln(z)\n",
    )
    .unwrap();

    let mut child = Command::new(env!("CARGO_BIN_EXE_ys"))
        .arg("debug")
        .arg("--no-stop")
        .arg("-b")
        .arg("3")
        .arg(&file)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();

    {
        let mut stdin = child.stdin.take().unwrap();
        // An invalid command, followed by a blank line, must leave the
        // debugger at the prompt rather than silently resuming.
        writeln!(stdin, "not-a-command").unwrap();
        writeln!(stdin).unwrap();
        writeln!(stdin, "info locals").unwrap();
        writeln!(stdin, "print a").unwrap();
        writeln!(stdin, "print/x a").unwrap();
        writeln!(stdin, "print/t b").unwrap();
        writeln!(stdin, "p/q a").unwrap();
        writeln!(stdin, "set s = 40").unwrap();
        writeln!(stdin, "next").unwrap();
        writeln!(stdin, "continue").unwrap();
        writeln!(stdin, "quit").unwrap();
    }

    let out = child.wait_with_output().unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stdout.contains("Breakpoint 1 hit"),
        "missing breakpoint stop; stdout={stdout}\nstderr={stderr}"
    );
    assert!(
        stdout.contains("Unknown command"),
        "invalid command was not reported; stdout={stdout}"
    );
    // Exactly one step is requested explicitly; a blank line after the error
    // must not add another (which would silently resume execution).
    assert_eq!(
        stdout.matches("Stepped to").count(),
        1,
        "blank line after an error must not resume execution; stdout={stdout}"
    );
    assert!(
        !stdout.contains("type 'h' for help"),
        "help hint must only appear for invalid commands; stdout={stdout}"
    );
    assert!(stdout.contains("a = 2"), "missing named param a; stdout={stdout}");
    assert!(stdout.contains("b = 3"), "missing named param b; stdout={stdout}");
    assert!(stdout.contains("a = 0x2"), "p/x did not print hex; stdout={stdout}");
    assert!(stdout.contains("b = 0b11"), "p/t did not print binary; stdout={stdout}");
    assert!(
        stdout.contains("Unknown print format"),
        "invalid print format was not reported; stdout={stdout}"
    );
    assert!(stdout.contains("s = 40"), "set did not take effect; stdout={stdout}");
    assert!(
        stdout.contains("before-return"),
        "YS println output was not shown while stepping; stdout={stdout}"
    );
    assert!(
        stdout.contains("\n40\n") || stdout.trim_end().ends_with("40"),
        "program should print the mutated value 40; stdout={stdout}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn debugger_frame_command_selects_outer_frames() {
    let dir = std::env::temp_dir().join(format!("ys_debugger_frames_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("prog.ys");
    std::fs::write(
        &file,
        "fn inner(z) {\n    let zz = z + 1\n    return zz\n}\nfn outer(y) {\n    let yy = y + 2\n    return inner(yy)\n}\nprintln(outer(10))\n",
    )
    .unwrap();

    let mut child = Command::new(env!("CARGO_BIN_EXE_ys"))
        .arg("debug")
        .arg("--no-stop")
        .arg("-b")
        .arg("2")
        .arg(&file)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();

    {
        let mut stdin = child.stdin.take().unwrap();
        // Bare `frame` shows the current frame plus the stack.
        writeln!(stdin, "frame").unwrap();
        // Select the caller and inspect its locals, then the callee again.
        writeln!(stdin, "frame 1").unwrap();
        writeln!(stdin, "print y").unwrap();
        writeln!(stdin, "f #2").unwrap();
        writeln!(stdin, "f 0").unwrap();
        writeln!(stdin, "print z").unwrap();
        writeln!(stdin, "f 99").unwrap();
        writeln!(stdin, "quit").unwrap();
    }

    let out = child.wait_with_output().unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stdout.contains("Breakpoint 1 hit"), "stdout={stdout}");
    // Bare `frame` prints the backtrace exactly once, marking the selection.
    assert!(stdout.contains(">#0"), "bare frame should mark the selected frame; stdout={stdout}");
    assert!(stdout.contains("#1  "), "bare frame should show the stack; stdout={stdout}");
    // Frame 1 is the caller `outer`, whose parameter is `y`.
    assert!(stdout.contains("y = 10"), "stdout={stdout}\nstderr={stderr}");
    // `f #2` selects `__init__`, `f 0` returns to `inner`, whose parameter is `z`.
    assert!(stdout.contains("z = 12"), "stdout={stdout}");
    assert!(
        stdout.contains("No frame 99"),
        "out-of-range frame should be reported; stdout={stdout}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn debugger_si_stack_and_breakpoint_forms() {
    let dir = std::env::temp_dir().join(format!("ys_debugger_si_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("prog.ys");
    let path = file.to_string_lossy().into_owned();
    std::fs::write(
        &file,
        "fn add(a, b) {\n    let s = a + b\n    return s\n}\nfn main() {\n    let r = add(2, 3)\n    return r\n}\nprintln(main())\n",
    )
    .unwrap();

    let mut child = Command::new(env!("CARGO_BIN_EXE_ys"))
        .arg("debug")
        .arg("--no-stop")
        .arg("-b")
        .arg("2")
        .arg(&file)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();

    {
        let mut stdin = child.stdin.take().unwrap();
        writeln!(stdin, "si").unwrap();
        writeln!(stdin, "si").unwrap();
        writeln!(stdin, "stack").unwrap();
        writeln!(stdin, "b add").unwrap();
        writeln!(stdin, "b main+0x10").unwrap();
        writeln!(stdin, "b add:0x10").unwrap();
        writeln!(stdin, "b {path}:7").unwrap();
        writeln!(stdin, "b 0x0").unwrap();
        writeln!(stdin, "b nosuchfn").unwrap();
        writeln!(stdin, "bl").unwrap();
        writeln!(stdin, "quit").unwrap();
    }

    let out = child.wait_with_output().unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);

    assert!(
        stdout.contains("Stepped instruction at"),
        "si did not step an instruction; stdout={stdout}\nstderr={stderr}"
    );
    assert!(
        stdout.contains("operand stack"),
        "stack command produced no output; stdout={stdout}"
    );
    assert!(stdout.contains("at function add() entry"), "stdout={stdout}");
    assert!(stdout.contains("at main+0x10"), "stdout={stdout}");
    assert!(stdout.contains("at add+0x10"), "stdout={stdout}");
    assert!(
        stdout.contains(&format!("at line 7 in {path}")),
        "file:line breakpoint not parsed; stdout={stdout}"
    );
    assert!(
        stdout.contains("at __init__@0+0x0") || stdout.contains("+0x0"),
        "address breakpoint not scoped to current function; stdout={stdout}"
    );
    assert!(
        stdout.contains("no function named 'nosuchfn'"),
        "unknown function should warn; stdout={stdout}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}
