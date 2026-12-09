# Y script

A lightweight, dynamically typed scripting language inspired by JavaScript, Python, Rust, Go and more, running on
a custom stack-based bytecode VM.

```js
fn fib(n) {
    if n <= 1 { return n }
    return fib(n - 1) + fib(n - 2)
}
println(fib(20))   // → 6765
```

## Features

- **Familiar syntax** — `let`/`const`, `fn` and `|x|` lambdas, objects,
  arrays, `if`/`else`, `for`, ternary, `match` pattern matching
- **First class functions** - functions are first class values, functional programming support
- **First-class ranges and iterators** — `0..10`, `0..=10`, `.rev()`, plus
  lazy `map`/`filter` and eager `collect`/`forEach`
- **Comprehensions** — list and object comprehensions with `if` guards and
  `k, v` destructuring
- **Closures** — Lua-style open/closed upvalues with lexical scoping
- **Exception handling** — `try`/`catch`/`finally` compiled to exception
  tables (no unwinding), `throw` of strings or error objects
- **Modules** — `export fn` + named or whole-module imports, with bytecode
  caching in `__ybc__/`
- **Native modules** — `fs`, `os`, `tcp`, plus always-available builtins
  (`print`, `type`, `ByteArray`, `gc`, …)
- **Y routines** — cooperative concurrency: `yr f(args)` starts a routine,
  `await` waits for its value
- **Bytecode VM** — samll number of opcodes, text-assembly tier, disassembler
- **Garbage collector** — ref counted GC plus optional stop-the-world mark & sweep that recycles cross referenced objects

## Quick Start

```bash

# build everything and the vscode extension(but not install)
just build

# build everything and install the vscode extension(LSP and DAP)
just install-ext

# Build
cargo build --release

# Run a YS file
cargo run --bin ys -- test/fibonacci.ys

# Start the REPL
cargo run --bin ys -- repl

# Run with VM instruction tracing
cargo run --bin ys -- test/fibonacci.ys --debug
```

## Installation

Requires a Rust toolchain with support for **edition 2024** (Rust 1.85+).

```bash
git clone https://github.com/voidpx/ys.git
cd ys
cargo build --release
```

The binary is at `target/release/ys`.  Dependencies are `clap` (CLI),
`rustyline`/`rustyline-derive` (REPL) and `libc`.

## Usage

| Command | Description |
|---|---|
| `ys <file>` | Compile and run a `.ys` file, or run a `.ybc` bytecode file |
| `ys repl [init.ys]` | Interactive REPL, optionally preloading a file |
| `ys compile <file.ys>` | Compile to `<dir>/__ybc__/<stem>.ybc` |
| `ys assemble <src.asm> <dest.ybc>` | Assemble text assembly to bytecode |
| `ys run <file.ybc>` | Execute pre-compiled bytecode |
| `ys run-asm <src.asm>` | Assemble and run text assembly |
| `ys run-ys <src.ys>` | Compile and run a source file |
| `ys disasm <file.ybc>` | Disassemble bytecode into readable assembly |
| `ys debug <file>` | Run a source or bytecode file under the interactive debugger |
| `ys dap` | Speak the Debug Adapter Protocol (used by the VS Code extension) |
| `ys bench` | Run built-in performance workloads |
| `-d`, `--debug` | Instruction tracing / GC prints (works with any command) |

## Debugger

`ys debug <file>` starts a source-level, line-based debugger for a `.ys` or
`.ybc` file. It stops on entry by default; pass `--no-stop` to run straight
through, and `-b/--break <line>` (repeatable) to seed breakpoints before the
first instruction.

```bash
cargo run -- debug test/fibonacci.ys
cargo run -- debug test/fibonacci.ys --no-stop -b 3
```

```text
Stopped on entry.
#0  test/fibonacci.ys:__init__@0() at test/fibonacci.ys:1  (ip 0x0000)
>    1 | fn fibonacci(n) {
(ysdbg) break 3
Breakpoint 1 at line 3.
(ysdbg) continue
Breakpoint 1 hit at test/fibonacci.ys line 3.
#0  test/fibonacci.ys:fibonacci() at test/fibonacci.ys:3  (ip 0x0026)
>    3 | 	return fibonacci(n-1) + fibonacci(n-2)
(ysdbg) print n
n = 3
(ysdbg) set n = 2
n = 2
(ysdbg) backtrace
#0  test/fibonacci.ys:fibonacci() at test/fibonacci.ys:3
#1  test/fibonacci.ys:__init__@0() at test/fibonacci.ys:7
(ysdbg) next
Stepped to test/fibonacci.ys line 7.
```

| Command | Action |
|---|---|
| `c`, `continue` | Resume execution |
| `s`, `step` | Step into the next source line or callee |
| `si`, `stepi` | Step a single VM instruction |
| `n`, `next` | Step over the next source line |
| `o`, `out` | Run until the current function returns |
| `b`, `break <spec>` | Add a breakpoint; see the forms below |
| `d`, `delete [id]` | Delete one breakpoint, or all when no id is given |
| `bl`, `breakpoints` | List breakpoints |
| `bt`, `backtrace` | Print the call stack (`#0` is innermost) |
| `st`, `stack` | Examine the operand stack |
| `f`, `frame [n]` | Select frame `n` (`0` = innermost); with no `n`, show the stack with the current frame marked `>` |
| `l`, `list [n]` | Show source around the selected frame |
| `i`, `info locals\|args\|upvalues\|stack\|frame` | Inspect the selected frame or operand stack |
| `p`, `print[/f] [name]` | Print a local/upvalue; `f` is one of `x d u o t c f s a` |
| `set <name> = <literal>` | Assign a literal to a local or upvalue |
| `dis`, `disasm [n]` | Disassemble around the current instruction pointer |
| `q`, `quit` | Exit the debugger |
| `<enter>` | Repeat the previous resume command; otherwise just re-prompt |

Breakpoints accept several forms:

| Spec | Breaks at |
|---|---|
| `42` | source line 42 (any module) |
| `prog.ys:42` | line 42 in the module matching `prog.ys` |
| `42 prog.ys` | legacy `break <line> <file>` form |
| `fibonacci` | the first instruction of function `fibonacci` |
| `0x2a`, `*0x2a` | instruction offset `0x2a` in the current function |
| `fibonacci:0x2a`, `fibonacci+0x2a` | offset `0x2a` inside `fibonacci` |

Source stepping (`s`/`n`/`o`) is line based; `si` steps one VM instruction,
and `dis` shows the surrounding instructions. Address and function names are
validated against the loaded modules, and a warning is printed when a
breakpoint cannot match any instruction.

`print` accepts gdb-style formats: `p/x n` (hex), `p/t n` (binary),
`p/o n` (octal), `p/u n` (unsigned), `p/d n` (signed decimal),
`p/c n` (character), `p/f n` (float), `p/s s` (string), and
`p/a obj` (raw address/reference). `p /x n` is accepted too, and `p/x`
with no name prints all in-scope locals in hex.

### Debug Adapter Protocol

`ys dap` implements a Debug Adapter Protocol server over stdin/stdout, driven by
the same instruction hook. It supports launch, breakpoints, continue, next /
step in / step out, call stacks, locals/upvalues and evaluate, and forwards
`print`/`println` output to the client as `output` events. Interpreter errors
are forwarded as `stderr` output events, so they appear in the editor's debug
console instead of the adapter's (invisible) stderr. Requests such as `pause`,
`setBreakpoints` and `disconnect` are answered while the program is running, not
only when it stops. A VS Code extension that bundles this adapter lives in the
sibling `ys-lsp/editors/vscode` project.

Under the hood, `YsVM` calls a `Debugger` hook before every YS instruction
(`DebugContext` exposes the routine, call stack, and operand stack). Functions
carry a `line_table` (IP → source line) plus an optional `debug_info` section
(named locals with live ranges, and upvalue names). Compiled `.ybc` files embed
that information in a trailing `YDBG` section; older bytecode without it still
loads and debugs at slot granularity.

## Performance benchmarks

`ys bench` runs a set of built-in YS workloads and reports compile and run
timings. Use a release build for meaningful numbers:

```bash
cargo build --release
./target/release/ys bench
./target/release/ys bench --iterations 10 --filter array --json
./target/release/ys bench --list
```

The workloads live in [`test/perf/`](test/perf) and can also be run directly:

```bash
./target/release/ys test/perf/fibonacci.ys
```

| Workload | Focus |
|---|---|
| `startup` | VM startup and module-load baseline |
| `fibonacci` | recursion and call overhead |
| `loop_sum` | tight arithmetic loop |
| `array_sum` | array growth, push, and iteration |
| `objects` | object allocation and attribute access |
| `closures` | closure creation and upvalue access |
| `match` | match arm dispatch |
| `exceptions` | try/catch and throw |
| `strings` | string concatenation |
| `gc` | allocation followed by a collection |
| `compile_stress` | compiling 400 generated functions |

Every workload checks its own result and returns a non-zero exit code on a
mismatch; `ys bench` fails if any workload is wrong. `--json` emits an array
with `compile_ms`, `min_ms`, `mean_ms`, and `max_ms` per case.

For regression gating, `--max-ms` and `--max-compile-ms` fail the run when a
mean exceeds a budget (tune per machine):

```bash
./target/release/ys bench --max-ms 500 --max-compile-ms 20
```

### Comparison with CPython

[`test/perf/compare_python.py`](test/perf/compare_python.py) runs the same
algorithms in CPython and prints YS vs Python timings:

```bash
python3 test/perf/compare_python.py
python3 test/perf/compare_python.py --iterations 5 --warmup 1
python3 test/perf/compare_python.py --filter array --json
```

Both sides use the same iteration/warmup policy and report the minimum by
default (`--metric min|mean|median`). The comparison is source-level: YS
`for i in 0..n` goes through its general iterator protocol while Python's
`range` is a built-in C iterator, and the `match` workload uses Python's
`if/elif` chain as the closest equivalent. Use a release YS binary; the script
warns when it finds a debug build.

## Language Tour

### Types

`null`, `bool`, `i64`, `f64`, `char`, `string`, arrays `[1, 2, 3]`, objects
`{ x: 10, y: 20 }`, ranges `0..10`, `ByteArray`, iterators, slices, closures,
`YsRoutine` (from `yr`).  `type(v).name()` returns a value's type name.

custom objects can be expressed with JavaScript style object: `let o = {}`

```js
println(1, 1.5, "hi", 'c', true, null, [ 1, 2 ], { a: 1 }, 0..3)
println(type(1).name(), type("hi").name())   // Integer String
```

### Variables

```js
let x = 10              // mutable
const PI = 3.14         // immutable
let a = 1, b = 2        // multi-declaration
```

Variables are block-scoped and semicolons are optional.

### Operators

Arithmetic `+ - * / %`, comparison `== != < > <= >=`, bitwise `& | ^ ~ << >>`
plus logical shift `>>>`, short-circuiting `&&`/`||` (they return an operand),
ternary `a ? b : c`, and compound assignment `+= -= *= /= %= &= |= ^= <<= >>=`.

```js
let label = n > 0 ? "positive" : "non-positive"
println(0 || 5, 1 && 5)      // 5 5
println(7 % 3, -1 >>> 60)    // 1 15
```

Numeric operators accept int/float mixes; there is no bool→number coercion.

### Functions & Closures

```js
fn add(a, b) { return a + b }

// Lambdas: |params| expression or |params| { body }
let double = |x| x * 2
let greet = |name| { return "Hi, " + name }

// Closures capture the enclosing scope
fn counter() {
    let n = 0
    fn inc() { n = n + 1 }
    fn get() { return n }
    inc(); inc()
    return get()   // → 2
}
```

### Control Flow

```js
if x > 0 { println("positive") }
else if x < 0 { println("negative") }
else { println("zero") }

for i in 0..10 { println(i) }          // range (exclusive end)
for i in 0..=10 { println(i) }         // inclusive end
for i in (0..10).rev() { println(i) }  // reversed range
for e in [1, 2, 3] { println(e) }      // array elements
for c in "hi" { println(c) }           // Char values
for k, v in {a: 1, b: 2} { }           // object pairs (order unspecified)
for { break }                          // infinite loop

match status {                         // pattern matching
    200 => println("ok")
    301 | 302 => println("redirect")
    400..500 => println("client error")
    code if code < 100 => println("info", code)
    _ => println("unknown")
}
```

`match` is a statement; literal patterns compare with `==` (so `1` matches
`1.0` but not `true`), range patterns compare with `<`, and a bare identifier
is a binding.

### Comprehensions

```js
let squares = [x * x for x in [1, 2, 3, 4]]     // → [ 1, 4, 9, 16 ]
let evens = [x for x in 0..10 if x % 2 == 0]     // → [ 0, 2, 4, 6, 8 ]
let down = [x for x in (0..5).rev()]             // → [ 4, 3, 2, 1, 0 ]
let doubled = {k: v * 2 for k, v in {a: 1, b: 2}}  // → { "a": 2, "b": 4 }
```

### Arrays, Objects, Slicing

```js
let arr = [1, "two", true]
arr[0] = 42                  // index assignment (bounds-checked)
let part = arr[1..3]         // Slice view
let copy = part.toOwned()    // materialised array
println(arr.len(), arr.rev(), arr[0])

let o = { x: 10 }
o.y = 20                     // inserts
println(o.x, o.missing)      // 10 null

let bytes = ByteArray(8)     // capacity 8, length 0
bytes.push(0x41)
```

### Iterators

```js
println((0..6).iter().filter(|x| x % 2 == 0).map(|x| x * x).collect())
// [ 0, 4, 16 ]
println((1..4).iter().collect(|| 0, |acc, x| acc + x))   // 6
```

### Exception Handling

```js
try {
    throw "something went wrong"
} catch (err) {
    println("Caught:", err)      // Error object
} finally {
    println("cleanup")
}
```

`throw` accepts a string or an `Error` value; `catch (err)` binds the error
object and may be written as a bare `catch`.

### Modules

```js
// math.ys
export fn add(a, b) { return a + b }
export fn mul(a, b) { return a * b }

// main.ys
import { add, mul } from "math.ys"   // named imports
import "math.ys" as math             // whole module
println(add(2, 3), math.mul(2, 3))   // 5 6
```

Paths are used as written (relative to the working directory); `.ys` modules
are compiled on demand and cached in `<dir>/__ybc__/`.  Native modules are
imported by bare name:

```js
import fs
println(fs.readAsString("math.ys").len())
```

### Concurrency

```js
fn work(n) { sleep(10) return n * 2 }

let h = yr work(21)      // start a Y routine
println(await h)         // 42

println(await yr work(1))   // start and await
```

### Builtins and Native Modules

| Name | Purpose |
|---|---|
| `print` / `println` | write arguments, space separated (with/without newline) |
| `type(v)` | type object (`type(v).name()`) |
| `ByteArray([n])` | new byte array |
| `gc()`, `getGCRounds()`, `getHeapObjectCount()` | garbage collector control/introspection |
| `printHeapDump()`, `printVmDump()` | debugging dumps |
| `sleep(ms)`, `currentYr()` | Y-routine helpers |
| `fs.open/readAll/readAsString/write` | file system |
| `os.cwd/cd/cmd/execv/execvp` | operating system |
| `tcp.connect/Listener` | TCP sockets (`read`, `write`, `accept`, …) |

> Full reference: **[syntax.md](syntax.md)** — syntax, types, method tables,
> assembly, binary format and the complete opcode list.

## Architecture

```
.ys  source → [lexer.rs → parser.rs → codegen.rs] → Module ─┐
.asm source → [assembler.rs]                      → Module ─┼→ [vm.rs] → exit code
.ybc file   → [module.rs: from_bytes]             → Module ─┘
```

| File | Purpose |
|---|---|
| `src/lexer.rs` | Hand-written tokenizer |
| `src/parser.rs` | Recursive-descent parser → AST (`Expr`/`Stmt`) |
| `src/codegen.rs` | AST → bytecode (scopes, upvalue capture, exception tables) |
| `src/compiler.rs` | Thin compile entry points + end-to-end tests |
| `src/vm.rs` | Stack machine, 56 opcodes, call frames, Y-routine scheduling, GC coordination |
| `src/rt.rs` | `Value`, heap object types, built-in methods and operators |
| `src/assembler.rs` | Text assembly parser + `ByteCodeBuilder`/`ModuleBuilder` |
| `src/module.rs` | In-memory module and `YS`-magic binary serialization |
| `src/disassembler.rs` | `.ybc` → readable assembly listing |
| `src/heap.rs`, `src/gc.rs` | Heap object list and mark & sweep collector |
| `src/builtin.rs`, `src/file.rs`, `src/os.rs`, `src/net.rs` | Builtin and native modules |
| `src/yr.rs`, `src/event.rs` | Y routines/workers and the I/O event poller |
| `src/main.rs` | CLI, import orchestration, REPL |
| `macros/` | `#[native_module]` / `#[ys_type]` / `#[method]` derive macros |

## Development

```bash
cargo build                   # debug build
cargo test                    # compiler, VM, assembler and runtime tests
cargo run -- test/<name>.ys   # run a YS test script
cargo run -- test/<name>.ys --debug
```

Unit tests live in `#[cfg(test)]` modules inside each source file; end-to-end
YS scripts live in `test/` and signal success through their exit code.

## License

MIT
