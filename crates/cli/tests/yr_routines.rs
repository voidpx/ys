//! Runtime regression tests for Y routines.

use std::process::Command;

/// Run a YS source program in a fresh `ys` process and return its exit code.
fn run_script(program: &str) -> i32 {
    let dir = std::env::temp_dir().join(format!(
        "ys_yr_{}_{}",
        std::process::id(),
        std::thread::current().name().unwrap_or("t").replace("::", "_")
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("prog.ys");
    std::fs::write(&file, program).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_ys"))
        .arg(&file)
        .output()
        .expect("failed to run ys");
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        out.status.code().is_some(),
        "ys terminated by signal: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    out.status.code().unwrap()
}

#[test]
fn yield_inside_call_func_keeps_routine_identity() {
    // `map` invokes a YS closure through call_func. If that closure yields
    // (sleep), only the call_func loop that suspended the routine may resume
    // it. A second routine becoming runnable meanwhile must run on its own
    // call stack; running it under the suspended routine's identity used to
    // push its frames onto the wrong routine and leave the new one stuck at
    // `Integer:map()`.
    let code = "
        let f = || (0).map(|a| { sleep(50); return a + 4 })
        let r1 = yr f()
        let r2 = yr f()
        let a = await r1
        let b = await r2
        if a == 4 { if b == 4 { return 1 } }
        return 0
    ";
    assert_eq!(run_script(code), 1);
}
