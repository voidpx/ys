# YS Language Reference

## Overview

YS is a lightweight scripting language that compiles to a custom stack-based
bytecode VM.  It has two tiers:

| Tier | Input | Pipeline | Output |
|---|---|---|---|
| **YS language** | `.ys` source files | compiler → VM | exit code + side effects |
| **YS assembly** | `.asm` source files | assembler → VM | exit code + side effects |

---

## 1. YS Language (compiler)

The compiler accepts a JavaScript-like syntax with static scope and compiles
directly to bytecode.

### 1.1 Types and literals

```
null                        // null
true                        // boolean true
false                       // boolean false
42                          // integer (i64)
3.14                        // float (f64)
0x1F                        // hex integer
"hello"                     // string
'a'                         // char → stored as integer
0..10                       // range (exclusive upper bound), first-class value
0..=10                      // range (inclusive upper bound), first-class value
(0..10).rev()               // reversed range
[1, 2, 3]                   // array literal
["a", 1, true]              // mixed-type array
[]                          // empty array
```

**Ranges** (`a..b`, `a..=b`) are ordinary values: you can store them in
variables, pass them to functions, put them in arrays, and iterate them
multiple times.  `.rev()` returns a reversed copy.  Iterating a range yields
its integers.

Equality (`==`) and comparison (`<`) return `Bool`, not `Integer`.
`Bool` coerces to `Integer` in arithmetic: `true` → 1, `false` → 0.
`1 == 1.0` is **false** (no cross-type coercion).  String `+` does
concatenation.

### 1.2 Variables

```js
let x = 10;                 // mutable
let a = 1, b = 2, c = 3;   // multi-declaration
const PI = 3.14;            // immutable (assignment error)
```

Variables are function-scoped.  Top-level variables are locals of the
`__init__@0` function.  Semicolons are **optional** — newlines serve as
statement terminators.

### 1.3 Operators

| Category | Operators | Semantics |
|---|---|---|
| arithmetic | `+` `-` `*` `/` | int, float, bool (→ int), mixed (→ float) |
| string concat | `+` | only string + string |
| comparison | `==` `!=` `<` `>` `<=` `>=` | return `Bool` |
| logical | `&&` `\|\|` | bitwise AND / OR (no short-circuit) |
| bitwise | `&` `\|` `^` `<<` `>>` `>>>` | integer/bool only; `>>>` = logical (unsigned) shift right, `>>` = arithmetic |
| unary | `-x` `!x` `~x` | negate, boolean-not, bitwise-not |
| assignment | `=` `+=` `-=` `*=` `/=` `&=` `\|=` `^=` `<<=` `>>=` | desugars to `x = x op v` |

### 1.4 Control flow

#### If / else — braces optional for single-statement branches

```js
if x == 1
    return 1
else if x == 2
    return 2
else
    return 3

// with braces:
if cond {
    ...
} else {
    ...
}
```

#### For — range-based

Ranges are first-class iterable objects; `for` loops drive them through the
runtime iterator protocol (`iter_new` / `iter_next`).

```js
for i in 0..5 {             // i = 0, 1, 2, 3, 4 (exclusive end)
    print(i)
}
for i in 0..=5 {            // inclusive end: i = 0..5
    print(i)
}
for i in (0..5).rev() {     // reversed: 4, 3, 2, 1, 0
    print(i)
}
let r = 3..8;               // store a range, iterate it more than once
for x in r { ... }
for {                       // infinite loop
    ...
}
```

#### For — collection iteration

Arrays, strings, and objects are iterable through the same protocol.

```js
for e in [1, 2, 3] {        // iterate array elements
    print(e)
}
for e in [1, 2, 3].rev() {  // reversed array
    print(e)
}
for ch in "hi" {            // iterate string → integer char codes
    print(ch)               // 104, 105
}
for k in {a:1, b:2} {      // iterate object → keys (sorted)
    print(k)                // "a", "b"
}
for k, v in {a:1, b:2} {   // iterate object key-value pairs
    print(k, v)
}
```

#### Break / continue / return

```js
break;                       // exit innermost loop
continue;                    // next iteration of innermost loop
return expr;                 // from function
return;                      // return null
```

#### Match

`match` compares a subject value against a list of patterns and runs the body
of the first arm that matches. It is a statement (like `if`), not an expression:
if no arm matches, execution continues after the `match`.

```js
match status {
    200 => { print("ok") }
    301 | 302 => print("redirect")      // `|` or `,` separates alternative patterns
    400..500 => print("client error")   // range pattern (exclusive)
    500..=599 => print("server error")  // range pattern (inclusive)
    code if code < 100 => print("info", code)  // binding + guard
    _ => print("unknown")               // wildcard
}
```

Pattern forms:

| Pattern | Meaning |
|---|---|
| `1`, `"hi"`, `'a'`, `true`, `null`, `1.5` | Literal — compared with `==` |
| `obj.field`, `Color.RED`, `a + 1` | Any non-identifier expression — compared with `==` |
| `a..b` / `a..=b` | Range — matches when `subject >= a` and `subject < b` (`<=` for `..=`) |
| `x` | Binding — matches anything and binds the subject to `x` |
| `_` | Wildcard — matches anything, binds nothing |

Notes:

- A **bare identifier is always a binding**, never a comparison against a
  variable of that name; use a guard (`v if v == threshold`) to compare.
- Arm bodies may be a single statement or a `{ ... }` block; separators
  (newline, `,`, `;`) between arms are optional, and a trailing separator is
  allowed.
- Bindings are scoped to their arm and shadow outer variables of the same name.
- Arm bodies participate in the enclosing loop, so `break`/`continue`/
  `return`/`throw` work as usual.
- Literal patterns use `==` semantics, so YS's bool/number coercion applies
  (`1` matches a `true` pattern) and `1` does **not** match `1.0`. Range
  patterns use `<`, which *does* compare ints and floats, so `0.5..2.5` matches
  the integer `1`. A range pattern whose subject cannot be compared (e.g. a
  string) raises a runtime type error.
- `match` compiles to ordinary `LOAD`/`EQ`/`LT`/`JZ`/`JMP` sequences — no new
  opcode — and the subject expression is evaluated exactly once.

### 1.5 Functions

```js
fn add(a, b) {
    return a + b;
}
add(3, 7);                   // → 10
```

Functions are declared at any scope.  Nested functions become **closures**
over their enclosing scope's variables:

```js
fn counter() {
    let n = 0;
    fn inc() { n = n + 1; }
    fn get() { return n; }
    inc();
    inc();
    return get();            // → 2
}
```

#### Lambda expressions

```js
let add = (a, b) => a + b;
add(3, 7)                    // → 10

let greet = (name) => {
    return "Hello, " + name;
};
```

Lambda body can be an expression (implicit return) or a block `{ ... }`.

#### Calling methods on objects

```js
let obj = { greet: fn() { print("hi") } };
obj.greet();                 // method-style call
```

Any expression can be called, not just identifiers: `get_fn()()`, `arr[0]()`.

### 1.6 Objects

```js
let point = { x: 10, y: 20 };
point.x = point.x + 5;       // field assignment
point.x += 5;                // compound field assignment
let v = point.x;             // field access
let child = point.child;     // missing → null
```

Objects are heap-allocated and traced by the garbage collector.

### 1.7 Arrays

```js
let arr = [1, 2, 3];
let mixed = [1, "two", true];
let empty = [];

for e in arr {               // iterate
    print(e)
}
```

### 1.8 Exception handling

```js
try {
    throw "something broke";
} catch (err) {
    // err is the thrown message string
    throw err;               // rethrow — finally still runs
} finally {
    // always executes (normal + exception paths)
}
```

- `throw` is a **keyword** (not an identifier).
- `throw expr` converts the expression to a string and raises the exception.
- `finally` blocks always run, even if `catch` rethrows.
- Nested `try` blocks pick the innermost matching handler (depth-ordered).
- When `catch` and `finally` are both present, the compiler generates a
  nested exception table so exceptions from the catch body still trigger the
  finally.

### 1.9 Modules: import / export

```js
// lib.ys
export fn greet(name) {
    return "Hello, " + name;
}
export fn add(a, b) {
    return a + b;
}
```

```js
// main.ys
import { greet, add } from "lib.ys";
let msg = greet("World");    // → "Hello, World"
let sum = add(10, 20);       // → 30
```

- `export fn` compiles the function normally and sets the `FUNC_EXPORTED`
  flag on its module entry.
- `import { ... } from "module"` emits `LOAD_MODULE` + `GET_ATTR` for each
  name.  Exported functions are looked up by name from the loaded module.
- Modules are loaded once and reused on re-import (deduplicated via
  `loaded_module_refs`).
- Import resolution searches for the module file relative to the importing
  file's directory, trying both the exact name and `.ys` extension.

### 1.10 Built-in functions

| Function | Signature | Behaviour |
|---|---|---|
| `print` | `print(a, b, ...)` | Formats each arg and prints them space-separated to stdout. |

Builtins are registered via `builtin::NATIVE_FUNCTIONS`.  The compiler
automatically creates a `FUNC_NATIVE` stub when a call to an undefined
function matches a builtin name.

---

## 2. YS Assembly (assembler)

Assembly is the intermediate representation.  The compiler emits it directly;
it can also be written by hand.

### 2.1 Directives

#### Functions

```
.fn <name> [num_upvalues]
    ... body ...
.endfn
```

- `num_upvalues` (default 0) declares how many upvalues the function captures.
- If **no `.fn` directives appear**, all instructions are wrapped in a single
  `main` function (fallback for trivial snippets).

#### Exception tables

```
.try
    ... protected body ...
.endtry
[.catch
    ... handler body ...
.endcatch]
[.finally
    ... cleanup body ...
.endfinally]
```

Nested `try` blocks are supported with proper depth ordering.

### 2.2 Instructions

Comments start with `;` or `#`.

#### Stack / literals

| Mnemonic | Operand | Bytes | Description |
|---|---|---|---|
| `nop` | — | 1 | no-op |
| `pop` | — | 1 | discard stack top |
| `dup` | — | 1 | duplicate stack top |
| `const` | `null` | 5 | push null |
| `const` | `true` / `false` | 5 | push bool |
| `const` | `42` | 5 | push integer |
| `const` | `3.14` | 5 | push float |
| `const` | `"hi"` | 5 | push string |
| `const` | `'A'` | 5 | push char (stored as integer) |
| `const` | `0x1F` | 5 | push hex integer |
| `const` | `<fn-name>` | 5 | push closure (0 upvalues) |

#### Variables

| Mnemonic | Operand | Bytes | Description |
|---|---|---|---|
| `load` | `N` | 5 | push local slot `N` |
| `store` | `N` | 5 | pop into local slot `N` |
| `load_upvalue` | `N` | 5 | push upvalue slot `N` |
| `store_upvalue`| `N` | 5 | pop into upvalue slot `N` |

#### Arithmetic / bitwise

| Mnemonic | Operand | Bytes | Description |
|---|---|---|---|
| `add` | — | 1 | `a + b` |
| `sub` | — | 1 | `a - b` |
| `mul` | — | 1 | `a * b` |
| `div` | — | 1 | `a / b` (÷0 → exception) |
| `eq` | — | 1 | `a == b` (Bool) |
| `lt` | — | 1 | `a < b` (Bool) |
| `and` | — | 1 | `a & b` |
| `or` | — | 1 | `a \| b` |
| `xor` | — | 1 | `a ^ b` |
| `not` | — | 1 | `~a` |
| `shl` | — | 1 | `a << b` |
| `shr` | — | 1 | `a >> b` |

#### Control flow

| Mnemonic | Operand | Bytes | Description |
|---|---|---|---|
| `jmp` | `<label>` | 5 | unconditional jump |
| `jz` | `<label>` | 5 | pop, jump if zero/null/false |
| `halt` | `N` (opt) | 2 | stop, exit code `N` (default 0) |

#### Functions / closures

| Mnemonic | Operand | Bytes | Description |
|---|---|---|---|
| `call` | `<name> <N>` | 10 | push closure for `<name>`, call with `N` args |
| `call` | `<N>` | 5 | pop closure, call with `N` args |
| `ret` | — | 1 | return from function |
| `closure` | `<name> [l\|u idx]...` | varies | create closure. `l <slot>` = local, `u <idx>` = non-local chain |

#### Objects / arrays / modules

| Mnemonic | Operand | Bytes | Description |
|---|---|---|---|
| `newobj` | — | 1 | allocate empty object, push ref |
| `getattr` | — | 1 | `obj.key` → value or null. Works on `ModuleRef` for exports. |
| `setattr` | — | 1 | `obj.key = val` |
| `new_array` | `N` | 5 | pop `N` values, push `ArrayRef` |
| `array_len` | — | 1 | pop array, push length (int) |
| `array_get` | — | 1 | pop index & array, push element |
| `object_keys` | — | 1 | pop object, push array of string keys |
| `load_module` | const-idx | 5 | load module by name, push `ModuleRef` |

#### Exceptions

| Mnemonic | Operand | Bytes | Description |
|---|---|---|---|
| `throw` | — | 1 | pop string and throw |
| `exit_finally`| — (internal) | 5 | resume or rethrow |

### 2.3 Labels

```
loop:
    ...
    jmp loop
```

Labels are local to the function.

---

## 3. VM Bytecode Format

Binary files start with magic `YS` (2 bytes), version (u16 LE = 1).

### 3.1 Constant tags

| Tag | Type | Payload |
|---|---|---|
| `0x00` | Null | — |
| `0x01` | Integer | i64 LE |
| `0x02` | Float | f64 LE |
| `0x03` | String | length-prefixed UTF-8 |
| `0x04` | Function | u32 LE (functions index) |
| `0x05` | Bool | u8 (0=false, 1=true) |

### 3.2 Function record

| Field | Type |
|---|---|
| name | length-prefixed string |
| num_args | u32 LE |
| num_upvalues | u32 LE |
| flags | u8 (`0x01`=NATIVE, `0x02`=EXPORTED, `0x04`=IMPORTED) |
| instructions | u32 length + bytes |
| exception table | u32 count + entries |

### 3.3 Exception entry

| Field | Type |
|---|---|
| start_ip | u32 LE |
| end_ip | u32 LE |
| catch_ip | u8 flag + optional u32 LE |
| finally_ip | u8 flag + optional u32 LE |
| depth | u32 LE |

---

## 4. VM Opcode Reference

| Hex | Mnemonic | Operands |
|---|---|---|
| `0x00` | `nop` | — |
| `0x01` | `const` | u32 LE |
| `0x02` | `load` | u32 LE |
| `0x03` | `store` | u32 LE |
| `0x04` | `pop` | — |
| `0x05` | `add` | — |
| `0x06` | `sub` | — |
| `0x07` | `mul` | — |
| `0x08` | `div` | — |
| `0x09` | `eq` | — |
| `0x0A` | `lt` | — |
| `0x0B` | `call` | u32 LE |
| `0x0C` | `ret` | — |
| `0x0D` | `jz` | u32 LE |
| `0x0E` | `jmp` | u32 LE |
| `0x0F` | `halt` | u8 |
| `0x10` | `dup` | — |
| `0x11` | `newobj` | — |
| `0x12` | `getattr` | — |
| `0x13` | `setattr` | — |
| `0x14` | `and` | — |
| `0x15` | `or` | — |
| `0x16` | `xor` | — |
| `0x17` | `not` | — |
| `0x18` | `shl` | — |
| `0x19` | `shr` | — |
| `0x1A` | `throw` | — |
| `0x1D` | `closure` | u32 + u32 + N×u32 |
| `0x1E` | `load_upvalue` | u32 LE |
| `0x1F` | `store_upvalue`| u32 LE |
| `0x20` | `new_array` | u32 LE |
| `0x21` | `exit_finally`| u32 LE |
| `0x22` | `load_module`| u32 LE |
| `0x23` | `array_len` | — |
| `0x24` | `array_get` | — |
| `0x25` | `object_keys`| — |

---

## 5. Runtime Model

### 5.1 Stack

Operand stack carries `Value` items.  Arithmetic pops 2 pushes 1; comparison
pops 2 pushes 1 `Bool`.

### 5.2 Call frames

Each `CALL` pushes a `CallFrame`:
- `module_idx` — index into `VM.modules`
- `func_index` — index into the module's function table
- `ip` — instruction pointer
- `local_variables` — `Vec<(Value, upvalue_heap_idx)>`
- `closure` — the `ClosureRef` that was invoked

### 5.3 Modules

`VM.modules` is a global list of all loaded modules (index 0 = main).
`LOAD_MODULE` pushes a `ModuleRef` (heap index to a `Module` heap object).
`GET_ATTR` on a `ModuleRef` looks up exported functions by name and creates
closures pointing into the correct module.  Re-imports reuse the same module.

### 5.4 Heap and GC

All objects, strings, arrays, closures, modules, and upvalues live on a
`VMHeap`.  A tracing mark-sweep collector runs opportunistically between VM
steps.  Roots: operand stack, call-frame locals, call-frame closures.

### 5.5 Upvalues

`Open` (live frame slot) or `Closed` (snapshot).  When a frame pops, open
upvalues are closed.  Multiple closures sharing a slot share one `UpValue`.

### 5.6 Exception propagation

1. `step()` returns error (throw, div/0, etc.)
2. `handle_exception` walks call stack, checks exception tables
3. `catch_ip` → jump to catch, push error message
4. `finally_ip` (no catch) → set `pending_rethrow`, jump to finally
5. `exit_finally` resumes or rethrows based on `pending_rethrow`

### 5.7 Native functions

Registered in `VM.native_functions`.  Functions with `FUNC_NATIVE` flag
dispatch through this registry.  `__native_` prefix is stripped for lookup.

---

## 6. Interactive REPL

Run `ys` without arguments:

```
$ ys
YS REPL — type expressions or statements, Ctrl+D to exit.

>>> let x = 42
>>> x + 1
43
>>> fn greet(n) { return "Hi, " + n }
>>> greet("there")
Hi, there
>>> exit
Bye!
```

Features:
- **Persistent state** — `let`, `const`, `fn` declarations persist.
- **Auto-print** — expressions are wrapped in `print()`.  `print(...)` calls
  are not double-wrapped.
- **Multi-line** — unbalanced braces trigger continuation (`>>>` → `...`).
- **Syntax highlighting** — keywords (magenta), strings (green), numbers (cyan),
  comments (grey).
- **Autocomplete** — Tab completes keywords and declared names.
- **History** — saved to `.ys_history`.
