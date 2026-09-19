# Y script

A lightweight scripting language inspired by JavaScript, Python and other languages with a stack-based bytecode VM.

```js
fn fib(n) {
    if n <= 1 { return n }
    return fib(n - 1) + fib(n - 2)
}
print(fib(20))   // → 6765
```

## Features

- **JavaScript-like syntax** — `let`/`const`, `fn`, lambdas, objects, arrays, `if`/`else`, `for` loops, `match` pattern matching
- **Stack-based VM** — vm with a minimal instruction set
- **Closures** — Lua-style upvalue model with full lexical scoping
- **Exception handling** — `try`/`catch`/`finally` with structured exception tables
- **Tracing GC** — mark-sweep garbage collector with automatic triggering
- **Module system** — `import`/`export` with recursive compilation
- **list/object comprehension** — support list/object comprehension like Python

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

Requires **Rust** (edition 2024).

```bash
git clone https://github.com/your/ys.git
cd ys
cargo build --release
```

The binary is at `target/release/ys`.

## Usage

| Command | Description |
|---|---|
| `ys <file.ys>` | Compile and run a YS source file |
| `ys repl` | Interactive read-eval-print loop |
| `ys compile <src>` | Compile `.ys` → `.ybc` bytecode |
| `ys assemble <src> <dest>` | Assemble `.asm` → `.ybc` bytecode |
| `ys run <file.ybc>` | Execute pre-compiled bytecode |
| `ys run-asm <src>` | Assemble and run `.asm` text assembly |
| `ys run-ys <src>` | Compile and run `.ys` source |
| `--debug` | Enable VM instruction tracing (any command) |

## Language Tour

### Types

`null`, `bool`, `i64`, `f64`, `string`, `char`, arrays `[1, 2, 3]`, objects `{ x: 10, y: 20 }`

### Variables

```js
let x = 10              // mutable
const PI = 3.14         // immutable
let a = 1, b = 2        // multi-declaration
```

### Functions & Closures

```js
fn add(a, b) { return a + b }

// Lambdas
let double = (x) => x * 2

// Closures capture enclosing scope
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
if x > 0 { print("positive") }
else if x < 0 { print("negative") }
else { print("zero") }

for i in 0..10 { print(i) }          // range (exclusive)
for i in (0..10).rev() { print(i) }  // reversed range
for e in [1, 2, 3] { print(e) }      // collection
for k, v in {a: 1, b: 2} { }         // object iteration

match status {                       // pattern matching
    200 => print("ok")
    301 | 302 => print("redirect")
    400..500 => print("client error")
    code if code < 100 => print("info", code)
    _ => print("unknown")
}
```

### Comprehensions

```js
let squares = [x * x for x in [1, 2, 3, 4]]      // → [1, 4, 9, 16]
let evens = [x for x in 0..10 if x % 2 == 0]      // → [0, 2, 4, 6, 8]
let down = [x for x in (0..5).rev()]              // → [4, 3, 2, 1, 0]
let keys = [k for k, v in {a: 1, b: 2}]           // → ["a", "b"]
```

### Exception Handling

```js
try {
    throw "something went wrong"
} catch (err) {
    print("Caught:", err)
} finally {
    print("cleanup")
}
```

### Modules

```js
// math.ys
export fn add(a, b) { return a + b }
export fn mul(a, b) { return a * b }

// main.ys
import { add, mul } from "math"
print(add(2, 3))   // → 5
```

> Full syntax reference: **[syntax.md](syntax.md)**

## Architecture

```
.ys source → [compiler.rs] → Module
.asm source → [assembler.rs] → Module
Module → [vm.rs] → exit code
```

| File | Purpose |
|---|---|
| `src/compiler.rs` | Lexer → recursive-descent parser → direct bytecode codegen |
| `src/vm.rs` | Stack-based VM, 43 opcodes, tracing GC, closures, exception tables |
| `src/assembler.rs` | Text assembly parser + `ByteCodeBuilder`/`ModuleBuilder` |
| `src/module.rs` | Binary `Module` format with `YS` magic header serialization |
| `src/builtin.rs` | Native functions (`print`, `gc`) |
| `src/main.rs` | CLI, import resolution, execution orchestration |

## Development

```bash
cargo build              # debug build
cargo test               # run all tests (compiler + VM + assembler)
cargo run -- test/<name>.ys   # run a YS test script
```

Tests are in `#[cfg(test)]` modules within each source file, plus YS scripts in `test/`.

## License

MIT
