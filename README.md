# Y script

A lightweight scripting language inspired by JavaScript and Python, running on
a custom stack-based bytecode VM.

```js
fn fib(n) {
    if n <= 1 { return n }
    return fib(n - 1) + fib(n - 2)
}
printLn(fib(20))   // → 6765
```

## Features

- **Familiar syntax** — `let`/`const`, `fn` and `|x|` lambdas, objects,
  arrays, `if`/`else`, `for`, ternary, `match` pattern matching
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
- **Bytecode VM** — 56 opcodes, text-assembly tier, disassembler
- **Garbage collector** — stop-the-world mark & sweep, triggered automatically
  when the heap grows past a threshold

## Quick Start

```bash
# Build
cargo build --release

# Run a YS file
cargo run -- test/fibonacci.ys

# Start the REPL
cargo run -- repl

# Run with VM instruction tracing
cargo run -- test/fibonacci.ys --debug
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
| `-d`, `--debug` | Instruction tracing / GC prints (works with any command) |

## Language Tour

### Types

`null`, `bool`, `i64`, `f64`, `char`, `string`, arrays `[1, 2, 3]`, objects
`{ x: 10, y: 20 }`, ranges `0..10`, `ByteArray`, iterators, slices, closures,
`YsRoutine` (from `yr`).  `type(v).name()` returns a value's type name.

```js
printLn(1, 1.5, "hi", 'c', true, null, [ 1, 2 ], { a: 1 }, 0..3)
printLn(type(1).name(), type("hi").name())   // Integer String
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
printLn(0 || 5, 1 && 5)      // 5 5
printLn(7 % 3, -1 >>> 60)    // 1 15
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
if x > 0 { printLn("positive") }
else if x < 0 { printLn("negative") }
else { printLn("zero") }

for i in 0..10 { printLn(i) }          // range (exclusive end)
for i in 0..=10 { printLn(i) }         // inclusive end
for i in (0..10).rev() { printLn(i) }  // reversed range
for e in [1, 2, 3] { printLn(e) }      // array elements
for c in "hi" { printLn(c) }           // Char values
for k, v in {a: 1, b: 2} { }           // object pairs (order unspecified)
for { break }                          // infinite loop

match status {                         // pattern matching
    200 => printLn("ok")
    301 | 302 => printLn("redirect")
    400..500 => printLn("client error")
    code if code < 100 => printLn("info", code)
    _ => printLn("unknown")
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
printLn(arr.len(), arr.rev(), arr[0])

let o = { x: 10 }
o.y = 20                     // inserts
printLn(o.x, o.missing)      // 10 null

let bytes = ByteArray(8)     // capacity 8, length 0
bytes.push(0x41)
```

### Iterators

```js
printLn((0..6).iter().filter(|x| x % 2 == 0).map(|x| x * x).collect())
// [ 0, 4, 16 ]
printLn((1..4).iter().collect(|| 0, |acc, x| acc + x))   // 6
```

### Exception Handling

```js
try {
    throw "something went wrong"
} catch (err) {
    printLn("Caught:", err)      // Error object
} finally {
    printLn("cleanup")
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
printLn(add(2, 3), math.mul(2, 3))   // 5 6
```

Paths are used as written (relative to the working directory); `.ys` modules
are compiled on demand and cached in `<dir>/__ybc__/`.  Native modules are
imported by bare name:

```js
import fs
printLn(fs.readAsString("math.ys").len())
```

### Concurrency

```js
fn work(n) { sleep(10) return n * 2 }

let h = yr work(21)      // start a Y routine
printLn(await h)         // 42

printLn(await yr work(1))   // start and await
```

### Builtins and Native Modules

| Name | Purpose |
|---|---|
| `print` / `printLn` | write arguments, space separated (with/without newline) |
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
