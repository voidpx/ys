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
