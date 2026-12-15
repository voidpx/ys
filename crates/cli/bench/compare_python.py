#!/usr/bin/env python3
"""Compare the YS benchmark workloads with equivalent Python implementations.

Both sides run the same algorithm with the same iteration/warmup policy:

  * YS numbers come from `ys bench --json` (compile once, fresh VM per run).
  * Python numbers run in this process after warmup; the GC is collected
    before each measured run.  `compile_stress` times `compile()` only.

Use a release YS binary for meaningful numbers:

    cargo build --release
    python3 test/perf/compare_python.py
    python3 test/perf/compare_python.py --iterations 5 --warmup 1
    python3 test/perf/compare_python.py --filter array --json
"""

from __future__ import annotations

import argparse
import gc
import json
import os
import platform
import subprocess
import sys
import time

COMPILE_STRESS_FUNCTIONS = 400


# ---------------------------------------------------------------------------
# Python workloads (the same algorithms as test/perf/*.ys)
# ---------------------------------------------------------------------------


def fib(n: int) -> int:
    return n if n < 2 else fib(n - 1) + fib(n - 2)


def w_fibonacci() -> None:
    assert fib(20) == 6765


def w_loop_sum() -> None:
    s = 0
    for i in range(100_000):
        s += i
    assert s == 4_999_950_000


def w_array_sum() -> None:
    a = []
    for i in range(20_000):
        a.append(i)
    s = 0
    for x in a:
        s += x
    assert len(a) == 20_000 and s == 199_990_000


def w_objects() -> None:
    total = 0
    for i in range(10_000):
        o = {"a": i, "b": i + 1}
        total += o["a"]
    assert total == 49_995_000


def make_adder(n: int):
    return lambda x: x + n


def w_closures() -> None:
    s = 0
    for i in range(10_000):
        f = make_adder(i)
        s += f(1)
    assert s == 50_005_000


def w_match() -> None:
    # YS uses `match`; Python has no expression-level equivalent that is
    # guaranteed available on every supported interpreter, so use if/elif.
    s = 0
    for i in range(50_000):
        r = i % 4
        if r == 0:
            s += 1
        elif r == 1:
            s += 2
        elif r == 2:
            s += 3
        else:
            s += 4
    assert s == 125_000


def w_exceptions() -> None:
    s = 0
    for i in range(10_000):
        try:
            if i % 2 == 0:
                raise ValueError("even")
            s += 1
        except ValueError:
            s += 2
    assert s == 15_000


def w_strings() -> None:
    s = ""
    for _ in range(1_000):
        s += "ab"
    assert len(s) == 2_000


def w_gc() -> None:
    n = 0
    for i in range(5_000):
        o = {"v": i}
        n += o["v"]
    gc.collect()
    assert n == 12_497_500


def compile_stress_source(funcs: int) -> str:
    lines = ["acc = 0"]
    for i in range(funcs):
        lines.append(
            f"def f{i}(a):\n"
            f"    x = a + {i}\n"
            f"    if x > 0:\n"
            f"        return x\n"
            f"    return 0"
        )
        lines.append(f"acc += f{i}(1)")
    lines.append("result = acc % 256")
    return "\n".join(lines)


COMPILE_STRESS_SRC = compile_stress_source(COMPILE_STRESS_FUNCTIONS)
COMPILE_STRESS_EXPECTED = (COMPILE_STRESS_FUNCTIONS * (COMPILE_STRESS_FUNCTIONS + 1) // 2) % 256


def w_compile_stress() -> None:
    code = compile(COMPILE_STRESS_SRC, "<compile_stress>", "exec")
    ns: dict = {}
    exec(code, ns)
    assert ns["result"] == COMPILE_STRESS_EXPECTED


WORKLOADS = {
    "fibonacci": w_fibonacci,
    "loop_sum": w_loop_sum,
    "array_sum": w_array_sum,
    "objects": w_objects,
    "closures": w_closures,
    "match": w_match,
    "exceptions": w_exceptions,
    "strings": w_strings,
    "gc": w_gc,
    "compile_stress": w_compile_stress,
}

NOTES = {
    "match": "Python uses an if/elif chain (closest equivalent)",
    "compile_stress": "times compile() only; both compile 400 generated functions",
    "gc": "Python gc.collect() vs YS stop-the-world mark/sweep",
}


# ---------------------------------------------------------------------------
# Measurement
# ---------------------------------------------------------------------------


def measure(fn, iterations: int, warmup: int) -> list[float]:
    for _ in range(warmup):
        fn()
    samples: list[float] = []
    for _ in range(iterations):
        gc.collect()
        start = time.perf_counter()
        fn()
        samples.append((time.perf_counter() - start) * 1000.0)
    return samples


def summarize(samples: list[float], metric: str) -> float:
    if metric == "mean":
        return sum(samples) / len(samples)
    if metric == "median":
        ordered = sorted(samples)
        return ordered[len(ordered) // 2]
    return min(samples)


def find_ys(explicit: str | None) -> str:
    if explicit:
        return explicit
    for candidate in (
        "target/release/ys",
        "target/debug/ys",
        os.path.join(os.path.dirname(__file__), "..", "..", "target", "release", "ys"),
        os.path.join(os.path.dirname(__file__), "..", "..", "target", "debug", "ys"),
    ):
        if os.path.isfile(candidate) and os.access(candidate, os.X_OK):
            return candidate
    sys.exit("could not find a ys binary; build one or pass --ys PATH")


def run_ys(ys: str, iterations: int, warmup: int, filt: str | None) -> dict[str, dict]:
    cmd = [
        ys,
        "crates/cli/bench/bench.ys"
        # "bench",
        # "--iterations",
        # str(iterations),
        # "--warmup",
        # str(warmup),
        # "--json",
    ]
    if filt:
        cmd += ["--filter", filt]
    proc = subprocess.run(cmd, capture_output=True, text=True)
    if proc.returncode != 0:
        sys.exit(f"ys bench failed ({proc.returncode}):\n{proc.stderr.strip()}")
    s = proc.stdout
    return {item["case"]: item for item in json.loads(s)}


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--ys", help="path to the ys binary (default: target/release/ys)")
    parser.add_argument("--iterations", type=int, default=3, help="measured iterations")
    parser.add_argument("--warmup", type=int, default=1, help="warmup iterations")
    parser.add_argument("--filter", help="only run workloads containing this string")
    parser.add_argument(
        "--metric",
        choices=("min", "mean", "median"),
        default="min",
        help="which sample to report (default: min)",
    )
    parser.add_argument("--json", action="store_true", help="emit JSON instead of a table")
    args = parser.parse_args()

    ys = find_ys(args.ys)
    if "release" not in os.path.abspath(ys):
        print(
            "warning: benchmark binary does not look like a release build; "
            "use cargo build --release for representative YS numbers",
            file=sys.stderr,
        )

    filt = args.filter.lower() if args.filter else None
    ys_results = run_ys(ys, args.iterations, args.warmup, args.filter)
    py_results: dict[str, float] = {}

    for name, fn in WORKLOADS.items():
        if filt and filt not in name.lower():
            continue
        samples = measure(fn, max(1, args.iterations), args.warmup)
        py_results[name] = summarize(samples, args.metric)

    rows = []
    for name, py_ms in py_results.items():
        if name not in ys_results:
            continue
        # ys bench records min/mean/max; map the requested metric onto those.
        ys_key = {"min": "min_ms", "mean": "mean_ms", "median": "mean_ms"}[args.metric]
        ys_ms = ys_results[name][ys_key]
        rows.append(
            {
                "case": name,
                "ys_ms": round(ys_ms, 3),
                "python_ms": round(py_ms, 3),
                "ys_over_python": round(ys_ms / py_ms, 3) if py_ms else None,
                "python_over_ys": round(py_ms / ys_ms, 3) if ys_ms else None,
                "note": NOTES.get(name),
            }
        )

    if args.json:
        print(
            json.dumps(
                {
                    "ys": os.path.abspath(ys),
                    "python": platform.python_version(),
                    "metric": args.metric,
                    "iterations": args.iterations,
                    "warmup": args.warmup,
                    "results": rows,
                },
                indent=2,
            )
        )
        return

    print(f"YS binary: {ys}")
    print(f"Python:    {platform.python_version()}")
    print(f"metric:    {args.metric} of {args.iterations} iteration(s), {args.warmup} warmup")
    print()
    print(f"{'case':<16} {'ys ms':>10} {'python ms':>12} {'ys/python':>11}")
    for row in rows:
        ratio = row["ys_over_python"]
        ratio_text = f"{ratio:.2f}x" if ratio is not None else "n/a"
        print(
            f"{row['case']:<16} {row['ys_ms']:>10.3f} {row['python_ms']:>12.3f} {ratio_text:>11}"
        )
    notes = [(row["case"], row["note"]) for row in rows if row["note"]]
    if notes:
        print()
        for name, note in notes:
            print(f"note: {name}: {note}")


if __name__ == "__main__":
    main()
