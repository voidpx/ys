//! Built-in performance workloads, exposed through `ys bench`.
//!
//! Each workload is a real YS program that checks its own result and returns a
//! small exit code (0 on success). The harness compiles it once, warms up, then
//! runs it in a fresh VM per iteration and reports compile/run timings.
//!
//! Run benchmarks with optimisations enabled:
//!
//! ```text
//! cargo run --release -- bench
//! cargo run --release -- bench --iterations 10 --filter array --json
//! ```

use std::time::{Duration, Instant};

use crate::{
    compiler,
    vm::{YsVM, YsVMConfig},
};

pub struct RunCase {
    pub name: &'static str,
    pub description: &'static str,
    pub source: &'static str,
    /// Exit value the program returns when its internal checks pass.
    pub expected_exit: u8,
}

pub const RUN_CASES: &[RunCase] = &[
    RunCase {
        name: "startup",
        description: "VM startup and module-load baseline",
        source: include_str!("../test/perf/startup.ys"),
        expected_exit: 0,
    },
    RunCase {
        name: "fibonacci",
        description: "recursive calls and integer arithmetic",
        source: include_str!("../test/perf/fibonacci.ys"),
        expected_exit: 0,
    },
    RunCase {
        name: "loop_sum",
        description: "tight numeric loop and local access",
        source: include_str!("../test/perf/loop_sum.ys"),
        expected_exit: 0,
    },
    RunCase {
        name: "array_sum",
        description: "array growth, push and iteration",
        source: include_str!("../test/perf/array_sum.ys"),
        expected_exit: 0,
    },
    RunCase {
        name: "objects",
        description: "object allocation and attribute access",
        source: include_str!("../test/perf/objects.ys"),
        expected_exit: 0,
    },
    RunCase {
        name: "closures",
        description: "closure creation and upvalue access",
        source: include_str!("../test/perf/closures.ys"),
        expected_exit: 0,
    },
    RunCase {
        name: "match",
        description: "match dispatch (literal arms + wildcard)",
        source: include_str!("../test/perf/match.ys"),
        expected_exit: 0,
    },
    RunCase {
        name: "exceptions",
        description: "try/catch and throw overhead",
        source: include_str!("../test/perf/exceptions.ys"),
        expected_exit: 0,
    },
    RunCase {
        name: "strings",
        description: "string concatenation and length",
        source: include_str!("../test/perf/strings.ys"),
        expected_exit: 0,
    },
    RunCase {
        name: "gc",
        description: "allocation followed by a collection cycle",
        source: include_str!("../test/perf/gc.ys"),
        expected_exit: 0,
    },
];

/// Number of functions generated for the compile-throughput workload.
pub const COMPILE_STRESS_FUNCTIONS: usize = 400;

/// Generate a synthetic program with many small functions, used to measure
/// compiler throughput without shipping a giant checked-in source file.
pub fn compile_stress_source(funcs: usize) -> String {
    let funcs = funcs.max(1);
    let mut src = String::with_capacity(funcs * 96);
    src.push_str("let acc = 0\n");
    for i in 0..funcs {
        src.push_str(&format!(
            "fn f{i}(a) {{\n    let x = a + {i}\n    if x > 0 {{ return x }}\n    return 0\n}}\nacc += f{i}(1)\n"
        ));
    }
    src.push_str("return acc % 256\n");
    src
}

pub fn compile_stress_expected_exit(funcs: usize) -> u8 {
    let funcs = funcs as i64;
    ((funcs * (funcs + 1) / 2) % 256) as u8
}

#[derive(Debug, Clone)]
pub struct Samples {
    pub count: usize,
    pub min: f64,
    pub mean: f64,
    pub max: f64,
}

impl Samples {
    fn new(mut values: Vec<f64>) -> Self {
        values.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let count = values.len();
        let min = values.first().copied().unwrap_or(0.0);
        let max = values.last().copied().unwrap_or(0.0);
        let mean = if count == 0 {
            0.0
        } else {
            values.iter().sum::<f64>() / count as f64
        };
        Self {
            count,
            min,
            mean,
            max,
        }
    }
}

struct RunResult {
    name: &'static str,
    compile_ms: f64,
    run: Samples,
    ok: bool,
}

struct CompileResult {
    functions: usize,
    compile: Samples,
    ok: bool,
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

/// Run a compiled module in a fresh VM and return its exit value.
fn run_once(bytecode: &[u8]) -> Result<u8, String> {
    let mut config = YsVMConfig::new(false, true);
    // Avoid leaking a poller thread per iteration.
    config.event_poller = false;
    let vm = YsVM::new(config);
    vm.try_run_bc(bytecode).map_err(|e| e.to_string())
}

/// Entry point for `ys bench`.
pub fn run(
    iterations: u32,
    warmup: u32,
    filter: Option<&str>,
    json: bool,
    list: bool,
    max_run_ms: Option<f64>,
    max_compile_ms: Option<f64>,
) -> Result<(), String> {
    let matches = |name: &str| match filter {
        Some(f) => name.to_lowercase().contains(&f.to_lowercase()),
        None => true,
    };

    if list {
        for case in RUN_CASES.iter().filter(|c| matches(c.name)) {
            println!("{:<16} {}", case.name, case.description);
        }
        if matches("compile_stress") {
            println!(
                "{:<16} compile {} generated functions",
                "compile_stress", COMPILE_STRESS_FUNCTIONS
            );
        }
        return Ok(());
    }

    let iterations = iterations.max(1);

    let mut run_results = Vec::new();
    for case in RUN_CASES.iter().filter(|c| matches(c.name)) {
        let start = Instant::now();
        let bytecode = compiler::compile(case.name, case.source)
            .map_err(|e| format!("{}: compile error: {e}", case.name))?;
        let compile_ms = ms(start.elapsed());

        let mut samples = Vec::with_capacity(iterations as usize);
        for i in 0..(warmup + iterations) {
            let start = Instant::now();
            let exit = run_once(&bytecode)
                .map_err(|e| format!("{}: runtime error: {e}", case.name))?;
            let elapsed = ms(start.elapsed());
            if exit != case.expected_exit {
                return Err(format!(
                    "{}: returned {exit}, expected {}",
                    case.name, case.expected_exit
                ));
            }
            if i >= warmup {
                samples.push(elapsed);
            }
        }
        let run = Samples::new(samples);
        let ok = max_run_ms.is_none_or(|limit| run.mean <= limit);
        run_results.push(RunResult {
            name: case.name,
            compile_ms,
            run,
            ok,
        });
    }

    let mut compile_result = None;
    if matches("compile_stress") {
        let source = compile_stress_source(COMPILE_STRESS_FUNCTIONS);
        let expected = compile_stress_expected_exit(COMPILE_STRESS_FUNCTIONS);
        let mut samples = Vec::with_capacity(iterations as usize);
        let mut last_bytecode = None;
        for i in 0..(warmup + iterations) {
            let start = Instant::now();
            let bytecode = compiler::compile("compile_stress", &source)
                .map_err(|e| format!("compile_stress: compile error: {e}"))?;
            let elapsed = ms(start.elapsed());
            if i >= warmup {
                samples.push(elapsed);
            }
            last_bytecode = Some(bytecode);
        }
        if let Some(bytecode) = last_bytecode {
            let exit = run_once(&bytecode)
                .map_err(|e| format!("compile_stress: runtime error: {e}"))?;
            if exit != expected {
                return Err(format!(
                    "compile_stress: returned {exit}, expected {expected}"
                ));
            }
        }
        let compile = Samples::new(samples);
        let ok = max_compile_ms.is_none_or(|limit| compile.mean <= limit);
        compile_result = Some(CompileResult {
            functions: COMPILE_STRESS_FUNCTIONS,
            compile,
            ok,
        });
    }

    if json {
        print_json(&run_results, compile_result.as_ref());
    } else {
        print_table(&run_results, compile_result.as_ref(), iterations, warmup);
    }

    let mut violations = Vec::new();
    for r in &run_results {
        if !r.ok {
            violations.push(format!(
                "{}: mean {:.3} ms exceeds --max-ms {:.3}",
                r.name,
                r.run.mean,
                max_run_ms.unwrap_or(0.0)
            ));
        }
    }
    if let Some(c) = &compile_result
        && !c.ok
    {
        violations.push(format!(
            "compile_stress: mean {:.3} ms exceeds --max-compile-ms {:.3}",
            c.compile.mean,
            max_compile_ms.unwrap_or(0.0)
        ));
    }
    if violations.is_empty() {
        Ok(())
    } else {
        Err(violations.join("; "))
    }
}

fn print_table(
    runs: &[RunResult],
    compile: Option<&CompileResult>,
    iterations: u32,
    warmup: u32,
) {
    println!("iterations: {iterations}, warmup: {warmup}");
    if !runs.is_empty() {
        println!(
            "{:<16} {:>12} {:>12} {:>12} {:>12}",
            "case", "compile ms", "min ms", "mean ms", "max ms"
        );
        for r in runs {
            println!(
                "{:<16} {:>12.3} {:>12.3} {:>12.3} {:>12.3}{}",
                r.name,
                r.compile_ms,
                r.run.min,
                r.run.mean,
                r.run.max,
                if r.ok { "" } else { "  FAIL" }
            );
        }
    }
    if let Some(c) = compile {
        println!();
        println!("compile stress: {} functions", c.functions);
        println!(
            "{:<16} {:>12.3} {:>12.3} {:>12.3}{}",
            "compile ms",
            c.compile.min,
            c.compile.mean,
            c.compile.max,
            if c.ok { "" } else { "  FAIL" }
        );
    }
}

fn print_json(runs: &[RunResult], compile: Option<&CompileResult>) {
    let mut items: Vec<String> = runs
        .iter()
        .map(|r| {
            format!(
                "{{\"case\":\"{}\",\"kind\":\"run\",\"compile_ms\":{:.3},\"min_ms\":{:.3},\"mean_ms\":{:.3},\"max_ms\":{:.3},\"iterations\":{},\"ok\":{}}}",
                r.name, r.compile_ms, r.run.min, r.run.mean, r.run.max, r.run.count, r.ok
            )
        })
        .collect();
    if let Some(c) = compile {
        items.push(format!(
            "{{\"case\":\"compile_stress\",\"kind\":\"compile\",\"functions\":{},\"min_ms\":{:.3},\"mean_ms\":{:.3},\"max_ms\":{:.3},\"iterations\":{},\"ok\":{}}}",
            c.functions, c.compile.min, c.compile.mean, c.compile.max, c.compile.count, c.ok
        ));
    }
    println!("[{}]", items.join(","));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compile_stress_source_is_well_formed() {
        let src = compile_stress_source(3);
        assert!(src.contains("fn f0(a)"));
        assert!(src.contains("fn f2(a)"));
        assert!(src.contains("acc += f2(1)"));
        assert_eq!(compile_stress_expected_exit(3), 6);
        // The generated module compiles and returns the expected value.
        let bytes = compiler::compile("compile_stress_test", &src).unwrap();
        assert_eq!(run_once(&bytes).unwrap(), compile_stress_expected_exit(3));
    }

    #[test]
    fn samples_are_summarised() {
        let s = Samples::new(vec![3.0, 1.0, 2.0]);
        assert_eq!(s.count, 3);
        assert_eq!(s.min, 1.0);
        assert_eq!(s.max, 3.0);
        assert_eq!(s.mean, 2.0);
    }
}
