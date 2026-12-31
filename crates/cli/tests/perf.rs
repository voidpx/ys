//! Fast integration checks for the `ys bench` performance harness.
//!
//! The full benchmark suite is meant to be run with optimisations
//! (`cargo run --release -- bench`). These tests only list the workloads and
//! execute the cheapest cases so they stay fast in debug builds.

use std::process::{Command, Output};

fn run_bench(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_ys"))
        .arg("bench")
        .args(args)
        .output()
        .expect("failed to spawn ys bench")
}

fn stdout_of(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[test]
fn bench_list_shows_every_workload() {
    let out = run_bench(&["--list"]);
    assert!(
        out.status.success(),
        "bench --list failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = stdout_of(&out);
    for name in [
        "startup",
        "fibonacci",
        "loop_sum",
        "array_sum",
        "objects",
        "closures",
        "match",
        "exceptions",
        "strings",
        "gc",
        "compile_stress",
    ] {
        assert!(
            stdout.contains(name),
            "workload '{name}' missing from --list output:\n{stdout}"
        );
    }
}

// #[test]
fn bench_json_reports_run_timings() {
    let out = run_bench(&[
        "--iterations",
        "1",
        "--warmup",
        "0",
        "--filter",
        "strings",
        "--json",
    ]);
    assert!(
        out.status.success(),
        "bench failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = stdout_of(&out);
    assert!(stdout.trim_start().starts_with('['), "not JSON: {stdout}");
    assert!(stdout.contains("\"case\":\"strings\""), "{stdout}");
    assert!(stdout.contains("\"kind\":\"run\""), "{stdout}");
    assert!(stdout.contains("\"compile_ms\":"), "{stdout}");
    assert!(stdout.contains("\"min_ms\":"), "{stdout}");
    assert!(stdout.contains("\"mean_ms\":"), "{stdout}");
    assert!(stdout.contains("\"max_ms\":"), "{stdout}");
    assert!(stdout.contains("\"ok\":true"), "{stdout}");
    // The filter must exclude other workloads.
    assert!(!stdout.contains("\"case\":\"loop_sum\""), "{stdout}");
}

#[test]
fn bench_reports_compile_throughput() {
    let out = run_bench(&[
        "--iterations",
        "1",
        "--warmup",
        "0",
        "--filter",
        "compile_stress",
        "--json",
    ]);
    assert!(
        out.status.success(),
        "bench failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = stdout_of(&out);
    assert!(stdout.contains("\"case\":\"compile_stress\""), "{stdout}");
    assert!(stdout.contains("\"kind\":\"compile\""), "{stdout}");
    assert!(stdout.contains("\"functions\":400"), "{stdout}");
    assert!(stdout.contains("\"ok\":true"), "{stdout}");
}

// #[test]
fn bench_budget_failure_is_reported() {
    let out = run_bench(&[
        "--iterations",
        "1",
        "--warmup",
        "0",
        "--filter",
        "strings",
        "--json",
        "--max-ms",
        "0.0001",
    ]);
    assert!(!out.status.success(), "a tiny budget should fail");
    let stdout = stdout_of(&out);
    assert!(stdout.contains("\"ok\":false"), "{stdout}");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("exceeds"), "stderr={stderr}");
}
