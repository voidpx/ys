# YS Language Reference

## Overview

YS is a lightweight scripting language that compiles to a custom stack-based
bytecode VM.  It has two source tiers plus a binary tier:

| Tier | Input | Pipeline | Output |
|---|---|---|---|
| **YS language** | `.ys` source files | lexer → parser → codegen → `Module` | exit code + side effects |
| **YS assembly** | `.asm` source files | assembler → `Module` | exit code + side effects |
| **Bytecode** | `.ybc` files | `Module::from_bytes` → VM | exit code + side effects |

### Command line

| Command | Purpose |
|---|---|
| `ys <file.ys>` | compile and run a YS file (also the default action) |
| `ys repl [init.ys]` | start the interactive REPL, optionally preloading a file |
| `ys compile <file.ys>` | compile to `<dir>/__ybc__/<stem>.ybc` (no run) |
| `ys assemble <file.asm> <out.ybc>` | assemble text to bytecode |
| `ys run <file.ybc>` | run pre-compiled bytecode |
| `ys run-asm <file.asm>` | assemble and run |
| `ys run-ys <file.ys>` | compile and run |
| `ys disasm <file.ybc>` | print a readable disassembly |
| `ys -d, --debug ...` | instruction tracing / GC prints |

---

## 1. Lexical Structure

### 1.1 Comments

Only line comments, introduced by `//`:

```js
let x = 1 // rest of the line is ignored
```

### 1.2 Statements and separators

* Semicolons are **optional**; a statement ends when the grammar says so.
* Newlines are **plain whitespace** — they are not statement terminators.
  A statement starting with an operator or an operand continues the previous
  expression, and a line starting with `[` or `(` is parsed as an index or a
  call on the previous expression.  End the previous statement with `;` (or
  bind the value first) in that case.

```js
let a = 1
-2              // parses as: let a = 1 - 2   (a == -1)
let b = 1 let c = 2      // also legal: two declarations on one line
let d = 3; let e = 4;    // semicolons are allowed but never required
```

### 1.3 Literals

```
null                        // null
true   false                // booleans
42                          // integer (i64)
0x1F  0X1f                  // hexadecimal integer
0b1010                      // binary integer
3.14                        // float (f64)
1.5e3   2E-4                // float with exponent
"hello\nworld"              // string
'a'  '\n'  '\''             // char (stored as its Unicode scalar value)
[1, 2, 3,]                  // array literal (trailing comma allowed)
{x: 1, y: 2,}               // object literal (keys are identifiers)
0..10                       // range, exclusive upper bound
0..=10                      // range, inclusive upper bound
(0..10).rev()               // reversed range
```

String escapes: `\n` `\r` `\t` `\\` `\"` `\'`.  Char literals use single
quotes and the same escapes; a char is a distinct `Char` value, not an integer.

Note: `65.asChar()` does **not** work — `65.` is lexed as a float.  Parenthesise
integer literals before a method call: `(65).asChar()`.

### 1.4 Keywords

`let` `const` `if` `else` `for` `in` `break` `continue` `return` `fn` `try`
`catch` `finally` `throw` `import` `export` `from` `as` `match` `yr` `await`
`true` `false` `null`

`from` and `in` are recognised contextually (they lex as identifiers).

---

## 2. Types and Values

| Type | `type(v).name()` | Notes |
|---|---|---|
| null | `Null` | singleton |
| boolean | `Bool` | |
| integer | `Integer` | 64-bit signed |
| float | `Float` | 64-bit IEEE-754 |
| char | `Char` | one Unicode scalar value |
| string | `String` | immutable UTF-8 |
| array | `Array` | mutable, mixed element types |
| object | `Object` | string-keyed map |
| range | `Range` | first-class integer sequence |
| byte array | `ByteArray` | mutable `Vec<u8>` |
| iterator | `Iterator` | produced by `.iter()` |
| slice | `Slice` | view produced by `arr[a..b]` |
| function | `Function` | plain function reference (also capture-free lambdas) |
| closure | `Closure` | function + captured upvalues |
| type | `Type` | result of `type(...)` |
| module | `Module` | result of an `import` |
| Y routine | `YsRoutine` | result of `yr f(...)` |
| error | `Error` | caught exception object |

`type(v)` returns the type object; it has one method, `name()`.  A lambda
that captures no upvalues is a plain `Function`; only functions that capture
become `Closure` values.

```js
print(type(1).name())        // Integer
print(type("hi").name())     // String
```

### 2.1 Number and char methods

| Type | Methods |
|---|---|
| Integer | `asFloat()`, `asBool()`, `asChar()`, `abs()`, `max(v)`, `min(v)` |
| Float | `asInt()`, `asBool()`, `abs()`, `max(v)`, `min(v)` |
| Char | `asInt()` |
| Bool | `asInt()` |

### 2.2 String methods

| Method | Result |
|---|---|
| `len()` | byte length |
| `parseInt()`, `parseFloat()`, `parseBool()` | parse the contents |
| `toByteArray()` | bytes of the string as a `ByteArray` |
| `iter()` | iterator yielding `Char` values |

Strings iterate as **`Char` values**, not integer codes:

```js
for c in "ab" { printLn(type(c).name()) }   // Char, Char
```

### 2.3 Array methods

| Method | Result |
|---|---|
| `push(v)` | append, returns the array |
| `append(arr)` | append all elements of `arr` |
| `insert(idx, v)` | insert at index |
| `pop()` | remove and return the last element (error when empty) |
| `len()` | number of elements |
| `rev()` | **new** reversed array |
| `iter()` | iterator yielding `[value, index]` pairs |

### 2.4 ByteArray methods

| Method | Result |
|---|---|
| `push(int)`, `append(ByteArray\|Array)`, `insert(idx, byte)`, `pop()`, `len()` | as for arrays |
| `asString()` | decode as UTF-8 |
| `iter()` | iterator yielding `[byte, index]` |

`ByteArray(n)` (builtin) allocates a byte array with **capacity** `n` and
length 0, so `ByteArray(4).len()` is `0` until bytes are pushed.

### 2.5 Object access

Objects are string-keyed maps.  Field access returns `null` for a missing key;
field assignment inserts or replaces.

### 2.6 Range methods

| Method | Result |
|---|---|
| `rev()` | reversed range (always inclusive, step −1) |
| `toArray()` | the range as an array |
| `iter()` | iterator yielding `[value, index]` |

A range built with a start greater than its end (`3..0`) is empty; use
`.rev()` to count down.

### 2.7 Iterator methods

`.iter()` results (and chained calls) support:

| Method | Result |
|---|---|
| `map(f)` | lazy iterator applying `f` |
| `filter(f)` | lazy iterator keeping values where `f` is truthy |
| `forEach(f)` | call `f` for each element, returning `null` |
| `collect()` | array of all elements |
| `collect(init, f)` | fold: `init()` gives the accumulator, `f(acc, v...)` updates it |
| `next()` | next element; raises `EndOfIterator` when exhausted |

An `Iterator` is *not* itself iterable by `for` — use `forEach`/`collect` or
call `.iter()` on the underlying array/range/string/object.

```js
printLn((0..5).iter().filter(|x| x % 2 == 0).map(|x| x * x).collect())
// [ 0, 4, 16 ]
printLn((1..4).iter().collect(|| 0, |acc, x| acc + x))   // 6
```

### 2.8 Slice methods

`arr[a..b]` returns a `Slice` view onto the array/byte array: `len()`,
`toOwned()` (copy into a new array), plus `[i]` and `[a..b]` sub-indexing.

---

## 3. Value Semantics

### 3.1 Truthiness

Falsy values: `false`, `null`, integer `0`, float `0.0`.  Everything else —
including `""`, `[]`, `{}` — is truthy.  `if`, `for` conditions, `match`
guards and `jz` use this rule.

### 3.2 Arithmetic

Operators are type-checked; there is no implicit bool→number coercion.

| Operand kinds | Result |
|---|---|
| int, int | `Integer` |
| int, float / float, int / float, float | `Float` |
| string `+` string | concatenated `String` |
| anything else | `IllegalArgument` / `TypeError` |

`/` and `%` raise `IllegalArgument: Division by zero` for an integer zero
divisor.  Float division by zero yields IEEE infinity/NaN.

### 3.3 Equality

`==` is defined per type pair:

| Comparison | Result |
|---|---|
| int/float, in any combination | numeric comparison (`1 == 1.0` is **true**) |
| string, string | content comparison |
| char, char | scalar comparison |
| bool, bool | value comparison |
| null, null | `true` |
| different kinds (e.g. `1 == true`, `"1" == 1`) | `false` |
| reference types (array, object, closure, range, iterator, …) | identity (same heap object) |

`!=`, `>`, `<=`, `>=` are derived from `==` and `<` in codegen, so they follow
the same rules.  `<` is defined for numbers, strings and chars.

---

## 4. Variables and Scope

```js
let x = 10;                 // mutable, initializer required
let a = 1, b = 2, c = 3;    // multiple declarations
const PI = 3.14;            // immutable
```

* Variables are **block-scoped**; blocks (`{ ... }`), loop bodies, `if` arms,
  `try` sections and `match` arms each open a scope.
* A name may not be declared twice in the same scope
  (`CompileError: Variable 'a' already declared in this scope`).
* Assigning to a `const` is a compile error.
* Top-level declarations are locals of the implicit `__init__@0` function; a
  nested function that references one captures it as an upvalue.

```js
let global_x = 10
fn bump() { global_x = global_x + 5 }   // writes the captured slot
```

---

## 5. Operators

Precedence, loosest first:

| Level | Operators | Notes |
|---|---|---|
| 1 | `..` `..=` | range construction (`(0..10).rev()` needs parens) |
| 2 | `?:` | ternary, right-associative |
| 3 | `\|\|` | logical or, short-circuit |
| 4 | `&&` | logical and, short-circuit |
| 5 | `\|` | bitwise or |
| 6 | `^` | bitwise xor |
| 7 | `&` | bitwise and |
| 8 | `==` `!=` | equality |
| 9 | `<` `>` `<=` `>=` | comparison |
| 10 | `<<` `>>` `>>>` | shifts (`>>>` logical/unsigned) |
| 11 | `+` `-` | arithmetic |
| 12 | `*` `/` `%` | arithmetic |
| 13 | `-x` `!x` `~x` `yr` `await` | unary |
| 14 | `x.y` `x(...)` `x[...]` | postfix |

### 5.1 Short-circuit `&&` / `||`

`&&` returns the first falsy operand or the last operand; `||` returns the
first truthy operand or the last operand.  The right operand is only evaluated
when needed.

```js
0 && 5   // 0
1 && 5   // 5
0 || 5   // 5
1 || 5   // 1
```

### 5.2 Bitwise and shifts

`&` `|` `^` require integers (booleans are rejected); `~x` is bitwise not.
`<<` / `>>` are arithmetic shifts on `i64`; `>>>` shifts the bits of the
two's-complement value right without sign extension (`-1 >>> 60` is `15`).

### 5.3 Ternary

```js
let label = n > 0 ? "positive" : "non-positive"
```

### 5.4 Assignment

| Form | Meaning |
|---|---|
| `x = v` | assign variable (or `const` error) |
| `obj.k = v` | field assignment (inserts if absent) |
| `arr[i] = v` | index assignment (bounds-checked) |
| `x op= v`, `obj.k op= v` | `x = x op v` for `+ - * / % & \| ^ << >>` |

Assignment is a statement, not an expression, and requires a variable, field
or index target.  Compound assignment works only for variables and fields;
an index target (`arr[i] += 1`) is a compile error.

---

## 6. Control Flow

### 6.1 if / else

Braces are optional for a single-statement branch.

```js
if x == 1
    return 1
else if x == 2
    return 2
else
    return 3

if cond {
    ...
} else {
    ...
}
```

### 6.2 for

The iterable is any expression whose type provides an iterator: range, array,
string, object, byte array.

```js
for i in 0..5 { ... }              // 0,1,2,3,4
for i in 0..=5 { ... }             // 0..=5
for i in (0..5).rev() { ... }      // 4,3,2,1,0
let r = 3..8                       // ranges are reusable values
for x in r { ... }
for e in [1, 2, 3] { ... }         // array elements
for c in "hi" { ... }              // Char values
for k in {a: 1, b: 2} { ... }      // object keys (unordered!)
for k, v in {a: 1, b: 2} { ... }   // object key/value pairs
for { ... }                        // infinite loop
for i in 0..3 printLn(i)           // braces optional for one statement
```

* Iteration goes through the type's iterator protocol
  (`ITER_NEW` + the `$next()` method), so the loop variable always receives the
  first component and the optional second variable the second component
  (`[element, index]` for arrays/strings/byte arrays/ranges, `[key, value]` for
  objects).
* **Object iteration order is unspecified** — objects are hash maps and the
  order varies between processes.  Do not rely on it.
* An `Iterator` value cannot be used directly in `for` (it has no iterator
  factory); use `forEach`/`collect`.

### 6.3 break / continue / return

```js
break        // exit innermost loop
continue     // next iteration of innermost loop
return expr  // return a value
return       // return null
```

`break`/`continue` outside a loop are compile errors.  Leaving a `try` with
`break`/`continue`/`return` runs the `finally` blocks on the way out.

### 6.4 match

`match` is a **statement**, not an expression.  It evaluates the subject once,
runs the first arm whose patterns and guard match, and otherwise continues
after the statement.

```js
match status {
    200 => print("ok")
    301 | 302 => print("redirect")        // `|` or `,` separates alternatives
    400..500 => print("client error")     // range (exclusive)
    500..=599 => print("server error")    // range (inclusive)
    code if code < 100 => print("info")   // binding + guard
    _ => print("unknown")                 // wildcard
}
```

| Pattern | Meaning |
|---|---|
| literal / constant path (`1`, `"hi"`, `'a'`, `true`, `null`, `1.5`, `Color.RED`) | compared with `==` |
| `a..b` / `a..=b` | matches when `subject >= a` and `subject < b` (`<=` for `..=`) |
| `x` | binding — matches anything and binds the subject to `x` |
| `_` | wildcard — matches anything, binds nothing |

* A **bare identifier is always a binding**, never a comparison against an
  existing variable; use a guard (`v if v == threshold`) to compare.
* Arm bodies may be one statement or a `{ ... }` block; separators between arms
  (newline, `,`, `;`) are optional and a trailing separator is allowed.
* Bindings are scoped to their arm and shadow outer names.
* `break` / `continue` / `return` / `throw` inside an arm behave normally.
* Literal patterns use `==`, so `1` does not match a `true` pattern but does
  match `1.0`.  Range patterns use `<`, which compares ints and floats; a
  mismatched subject type raises a runtime type error.
* `match` compiles to plain `LOAD`/`EQ`/`LT`/`JZ`/`JMP` — no dedicated opcode.

### 6.5 Blocks

A bare `{ ... }` is a block statement and introduces a scope.

---

## 7. Functions and Closures

```js
fn add(a, b) {
    return a + b
}
add(3, 7)                    // 10
```

Nested functions are closures over the enclosing scope; captures are by
reference and shared between closures over the same slot.

```js
fn counter() {
    let n = 0
    fn inc() { n = n + 1 }
    fn get() { return n }
    inc(); inc()
    return get()             // 2
}
```

### 7.1 Lambda forms

```js
let f = |x| x * 2            // single expression body, implicit return
let g = |x, y| { return x + y }
let h = || 1                 // no parameters
let k = |x| ({ v: x })       // `{` after `|` starts a block: wrap object literals
let m = fn(a) { return a + 1 }   // `fn` expression
```

`(a, b) => expr` arrow syntax is **not** part of the language; `=>` only
appears in `match` arms.

### 7.2 Calls

Any expression can be called: `get_fn()()`, `arr[0]()`, `obj.method()`.
Calling a method bound to an object field passes the object as `this`.

Function names: module-level functions are plain (`sqrt`), module-level code is
`__init__@0`, and nested functions are `$`-joined chains (`sqrt$inner`,
`b$__lambda_0`).

---

## 8. Objects, Arrays, Byte Arrays

```js
let point = { x: 10, y: 20 }
point.x = point.x + 5        // field assignment
point.x += 5                 // compound assignment
let v = point.x              // field access
let missing = point.nope     // null

let arr = [1, "two", true]   // mixed types
let e = arr[1]               // index
arr[1] = 42                  // index assignment (bounds-checked)
let part = arr[0..2]         // Slice view
let copy = part.toOwned()    // materialised array

let ba = ByteArray(8)        // capacity 8, length 0
ba.push(0x41)
let text = ba.asString()
```

`arr[i]`, `arr[a..b]` and `o.field` all compile to a single `GET_ATTR`; the
type of the receiver decides the meaning.  String index access is not
supported (`"abc"[0]` raises `TypeError`) — iterate or use `.toByteArray()`.

---

## 9. Comprehensions

```js
[x * 2 for x in 0..5]                  // [ 0, 2, 4, 6, 8 ]
[x for x in 0..6 if x % 2 == 0]        // [ 0, 2, 4 ]
[k for k in obj]                       // object keys
{k: v * 10 for k, v in {a: 1, b: 2}}   // { "a": 10, "b": 20 }
```

* One iterable per comprehension (no nested `for` clauses).
* The optional guard is an `if` clause after the iterable.
* Object keys must be written as identifiers; the comprehension evaluates them
  as expressions for each iteration.
* Comprehensions drive the same iterator protocol as `for`.

---

## 10. Exceptions

```js
try {
    throw "something broke"
} catch (e) {
    printLn(type(e).name())    // Error
    throw e                    // rethrow, finally still runs
} finally {
    // runs on the normal path, on throw, and when catch rethrows
}
```

* `throw expr` requires a string or an `Error` value.  A string becomes
  `Error(kind: "UserError")`; anything else raises `TypeError`.
* `catch` may omit the binding: `catch { ... }`.
* At most one `catch`; `finally` may appear with or without `catch`.
  `try` without `catch`/`finally` is a compile error.
* The caught value is an `Error` object whose printed form is
  `<kind>: <message>` (e.g. `UserError: boom`).
* Error kinds: `CompileError`, `RuntimeError`, `VMError`, `TypeError`,
  `ReferenceError`, `DivisionByZero`, `StackUnderflow`, `IndexOutOfBounds`,
  `IllegalArgument`, `NullPointer`, `EndOfIterator`, `IOError`, plus custom
  string kinds such as `UserError`.
* Exceptions are dispatched through **exception tables** (IP ranges → handler),
  not by unwinding.

---

## 11. Modules

### 11.1 Exporting

Only functions can be exported, and only at module level:

```js
// lib.ys
export fn greet(name) { return "Hello, " + name }
export fn add(a, b) { return a + b }
```

`export fn` compiles the function normally and sets the `FUNC_EXPORTED` flag;
when the module's init code creates that closure, the name is registered in
the module's export table, which is what `GET_ATTR` on a `Module` looks up.
Non-function exports (`export let`/`export const`) are not supported.

### 11.2 Importing

```js
import { greet, add } from "lib.ys"   // named imports (module as ident or string)
import "lib.ys" as lib                // whole module bound to `lib`
lib.add(1, 2)
import fs                             // bare name: path and alias are both `fs`
```

* Named imports emit `LOAD_MODULE` and one `GET_ATTR` per name; the imported
  names are declared `const`.  There is no per-name alias (`as`) form.
* `import "path" as alias` binds the `Module` value to `alias`; members are
  reached with `alias.name(...)`.
* A bare identifier (`import fs`) is shorthand for `import "fs" as fs`; it is
  how the native modules are imported.
* The path is used **as written** — it is resolved relative to the process
  working directory, not the importing file.  A path ending in `.ys` is
  compiled on the fly and cached as `<dir>/__ybc__/<stem>.ybc`; other paths are
  opened as bytecode files, so importing a source file requires the `.ys`
  suffix (there is no automatic extension search).
* Modules are loaded once and reused for later imports (deduplicated by path
  and by module name).

---

## 12. Built-in Functions

These are always in scope (they resolve to `FUNC_NATIVE` stubs; there is no
need to import them).

| Function | Behaviour |
|---|---|
| `print(a, b, ...)` | write arguments, space separated, **without** a trailing newline |
| `printLn(a, b, ...)` | same, with a trailing newline |
| `type(v)` | type object of `v` (`type(v).name()` for the name) |
| `ByteArray([n])` | new byte array with capacity `n` |
| `gc()` | run a garbage collection |
| `getGCRounds()` | number of completed GC rounds |
| `getHeapObjectCount()` | number of live heap objects |
| `printHeapDump()` | dump the heap to stdout |
| `printVmDump()` | dump workers, Y routines, stacks and heap |
| `currentYr()` | id of the currently running Y routine |
| `sleep(ms)` | suspend the current Y routine for `ms` milliseconds |

`sleep` must be called inside a Y routine.

---

## 13. Native Modules

Native modules are registered under the lower-cased Rust type name and are
imported like any other module.

### 13.1 `fs`

| Member | Behaviour |
|---|---|
| `fs.open(path)` | open a file → `File` |
| `fs.readAll(path)` | read the whole file → `ByteArray` |
| `fs.readAsString(path)` | read the whole file → `String` |
| `fs.write(path, data)` | write a `String` or `ByteArray` |

`File` methods: `readAsString()`, `isClosed()`, `close()`.

### 13.2 `os`

| Member | Behaviour |
|---|---|
| `os.cwd()` | current working directory |
| `os.cd(path)` | change directory, returns the new cwd |
| `os.cmd(program, args...)` | spawn a process (does not wait) |
| `os.execv(path, args...)` / `os.execvp(...)` | replace the process image |

### 13.3 `tcp`

| Member | Behaviour |
|---|---|
| `tcp.connect(host, port)` / `tcp.connect("host:port")` | client socket → `TcpSocket` |
| `tcp.Listener(host, port)` / `tcp.Listener("host:port")` | listening socket → `TcpListener` |

`TcpSocket` methods: `read([buffer])` (returns a `ByteArray`, or `null` at
EOF), `write(data)`, `getPeerAddr()`, `getPeerPort()`.

`TcpListener` methods: `accept()`, `isClosed()`.

---

## 14. Y Routines (concurrency)

`yr f(args)` starts `f` in parallel and evaluates to a `Y routine` value;
`await e` waits for it and yields its return value.  The callee must be a call
expression.

```js
fn add(a, b) { return a + b }
let h = yr add(2, 3)        // starts the routine, h is a YsRoutine
let v = await h             // 5

let r = await yr add(1, 2)  // start and await in one expression

// anonymous routine
let t = yr (|| {
    sleep(10)
    return "done"
})()
await t
```

* `await` on a non-Y-routine raises `VMError: Not an awaitable`.
* A routine cannot await itself.
* If the awaited routine failed, `await` re-raises its error.
* `sleep(ms)` suspends the current routine while others run.

---

## 15. Program Entry and Exit Code

Source files compile to a module whose entry function is `__init__@0`; the
top-level statements are its body.  The process exit status is the integer
returned by that function (0 when it returns `null` or a non-integer).

```js
if all_ok { return 0 }
return 1
```

An uncaught exception prints `<Kind>: <message>. trace: ...` and exits with 1.

---

## 16. Runtime Model

### 16.1 Operand stack and call frames

The VM is a stack machine: arithmetic pops two values and pushes one,
comparisons push a `Bool`.  `CALL` creates a `CallFrame` holding the module
index, the function, the instruction pointer, the local slots and the
closure's upvalues; `RET` pops the return value (or `null` when the stack is
empty) and closes the frame's open upvalues.

### 16.2 Modules

The VM keeps one list of loaded modules; index 0 is the entry module.
`LOAD_MODULE` pushes a `Module` value that references an index in that list,
and `GET_ATTR` on a `Module` resolves an exported function into a callable
bound to the right module.  Re-imports reuse the cached module.

### 16.3 Heap and garbage collection

Strings, objects, arrays, byte arrays, closures, iterators, ranges, upvalues
and modules live on a single global heap.  Collection is stop-the-world
mark & sweep: the GC parks every worker, marks everything reachable from each
Y routine (operand stack, frame locals, frame closures, callable, arguments)
and frees the rest.  `gc()` forces a round, `getGCRounds()` and
`getHeapObjectCount()` expose the counters.

### 16.4 Upvalues

An upvalue is either `Open` (points at a live frame slot) or `Closed` (the
value was moved out when the frame popped).  Two closures capturing the same
slot share a single upvalue object, so writes through either are visible to
both.

### 16.5 Exception propagation

1. `step()` returns an error (throw, division by zero, type error, …).
2. The VM looks up the innermost exception-table entry whose IP range covers
   the current instruction.
3. `catch` → jump to the handler with the `Error` value pushed.
4. `finally` → remember a pending rethrow and run the finally body; the
   `EXIT_FINALLY` at its end resumes the saved IP or re-raises the error.
5. No handler → the frame is popped (closing upvalues) and the error continues
   up the call stack.

### 16.6 Native functions and modules

Native functions are module entries flagged `FUNC_NATIVE`; the VM dispatches
them through the native interpreter instead of executing bytecode.  Native
modules (`builtin`, `fs`, `os`, `tcp`) are registered in the same module list
and marked external.

---

## 17. YS Assembly (assembler)

Assembly is the intermediate representation; the compiler emits the same
`Module` objects.  It can be written by hand.

* Comments start with `;` or `#`.
* Numbers are decimal; `const` also accepts `0x`/`0b` integers, floats
  (anything containing `.`), `"strings"`, `'chars'`, `null`, and function names.
* Mnemonics and directive names are case-insensitive.

### 17.1 Directives

```
.fn <name> [num_upvalues]
    ... body ...
.endfn
```

* `num_upvalues` (default 0) declares how many upvalues the function captures.
* The **entry function must be named `__init__@0`** — the VM looks it up by
  name when the module is loaded.
* If no `.fn` appears, all statements are wrapped in a function called `main`,
  which cannot be used as an entry point.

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

`.try`/`.catch` are supported; nested blocks are ordered by depth.  (Known
limitation: the assembler currently mis-encodes the jump that enters a
`.finally` region, so hand-written `.finally` bodies are not reliable — the
compiler's own `try`/`catch`/`finally` output is unaffected.)

### 17.2 Labels

```
loop:
    ...
    jmp loop
```

Labels are local to the function and resolve to byte offsets.

### 17.3 Instructions

| Mnemonic | Operand | Bytes | Description |
|---|---|---|---|
| `nop` `pop` `dup` `add` `sub` `mul` `div` `eq` `lt` `and` `or` `xor` `not` `shl` `shr` `lshr` `ret` `newobj` `getattr` `setattr` `throw` `range` `iter_new` `await` | — | 1 | opcode only |
| `const_0` … `const_9`, `const_true`, `const_false` | — | 1 | push a small literal |
| `halt` | `[code]` | 2 | stop the frame (operand byte is decoded but the exit status is the function's return value) |
| `const` | `null` \| `42` \| `0x1F` \| `3.14` \| `"s"` \| `'c'` \| `<fn>` | 5 | push a pooled constant (booleans use `const_true`/`const_false`) |
| `load` `store` `load_upvalue` `store_upvalue` | `N` | 5 | local / upvalue slot |
| `jz` `jmp` | `<label>` | 5 | conditional / unconditional jump |
| `call` | `<name> <N>` | 10 | push closure for `<name>`, call with `N` args |
| `call` | `<N>` | 5 | pop the callee, call with `N` args |
| `yr` | `<name> <N>` \| `<N>` | 10 \| 5 | start a Y routine |
| `closure` | `<name> [l\|u idx]...` | 9 + 4×n | build a closure; `l` captures a local slot of the current frame, `u` an upvalue of the enclosing closure |

Operand order for calls: push the arguments first, then the callee, then
`call n`.  `const <fn>` pushes a plain function reference (not a closure), and
`const 'c'` pushes an integer constant (the scalar value).  There are no
mnemonics for `mod`, `new_array`, `array_push`, `const_char`, `const_null`,
`exit_block`, `load_module` or the `*_finally` opcodes — hand-written assembly
can only use the instructions listed above.

---

## 18. Module Binary Format

`Module::to_bytes` produces a `.ybc` file:

```
"YS"                        magic (2 bytes)
u16 LE                      format version (1)
u8                          module flags (0x01 = external/native module)
string                      module name
u32 LE                      constant count, then constants
u32 LE                      export count, then u32 constant indices
u32 LE                      function count, then function records
```

`string` = `u32 LE` byte length followed by UTF-8 bytes.

### 18.1 Constant tags

| Tag | Type | Payload |
|---|---|---|
| `0x00` | Null | — |
| `0x01` | Integer | i64 LE |
| `0x02` | Float | f64 LE |
| `0x03` | String | length-prefixed UTF-8 |
| `0x04` | Function | u32 LE function index |
| `0x05` | Bool | u8 (0 = false, 1 = true) |

### 18.2 Function record

| Field | Type |
|---|---|
| name | length-prefixed string |
| flags | u8 (`0x01` NATIVE, `0x02` EXPORTED, `0x04` IMPORTED, `0x08` ASYNC) |
| num_args | u32 LE |
| num_upvalues | u32 LE |
| instructions | u32 length + bytes |
| exception table | u32 count + entries |
| line table | u32 count + (`u32 offset`, `u32 line`) pairs |

### 18.3 Exception entry

| Field | Type |
|---|---|
| start_ip | u32 LE |
| end_ip | u32 LE |
| catch_ip | u8 flag (1/0) + optional u32 LE |
| finally_ip | u8 flag (1/0) + optional u32 LE start + u32 LE end |
| depth | u32 LE |

---

## 19. Opcode Reference

| Hex | Mnemonic | Operands |
|---|---|---|
| `0x00` | `nop` | — |
| `0x01` | `halt` | u8 exit code |
| `0x02` | `pop` | — |
| `0x03` | `dup` | — |
| `0x04` | `const` | u32 constant index |
| `0x05`–`0x0E` | `const_0`…`const_9` | — (push integer 0–9) |
| `0x0F` | `const_true` | — |
| `0x10` | `const_false` | — |
| `0x11` | `const_char` | u32 scalar value |
| `0x12` | `const_null` | — |
| `0x13` | `load` | u32 local slot |
| `0x14` | `store` | u32 local slot |
| `0x15` | `load_upvalue` | u32 upvalue slot |
| `0x16` | `store_upvalue` | u32 upvalue slot |
| `0x17` | `add` | — |
| `0x18` | `sub` | — |
| `0x19` | `mul` | — |
| `0x1A` | `div` | — |
| `0x1B` | `mod` | — |
| `0x1C` | `eq` | — |
| `0x1D` | `lt` | — |
| `0x1E` | `and` | — |
| `0x1F` | `or` | — |
| `0x20` | `xor` | — |
| `0x21` | `not` | — |
| `0x22` | `shl` | — |
| `0x23` | `shr` | — |
| `0x24` | `lshr` | — (`>>>`) |
| `0x25` | `jmp` | u32 target IP |
| `0x26` | `jz` | u32 target IP |
| `0x27` | `call` | u32 num args |
| `0x28` | `ret` | — |
| `0x29` | `closure` | u32 constant index, u32 n, n × u32 descriptors |
| `0x2A` | `new_obj` | — |
| `0x2B` | `get_attr` | — (object, key on stack) |
| `0x2C` | `set_attr` | — (object, key, value on stack) |
| `0x2D` | `exit_block` | u32 first local slot to release |
| `0x2E` | `new_array` | u32 element count |
| `0x31` | `array_push` | — |
| `0x33` | `throw` | — |
| `0x34` | `call_finally` | u32 finally address |
| `0x35` | `exit_finally` | u32 resume address |
| `0x36` | `range` | — (start, end, inclusive on stack) |
| `0x39` | `iter_new` | — |
| `0x3B` | `yr` | u32 num args |
| `0x3C` | `await` | — |
| `0x40` | `load_module` | u32 constant index (module path string) |

`0x2F`, `0x30`, `0x32`, `0x37`, `0x38`, `0x3A` are unused.

**Closure descriptors:** bit 31 clear means “capture local slot `index` of the
current frame”; bit 31 set means “capture upvalue `index` of the enclosing
closure”.  With zero descriptors the instruction pushes a plain function
reference.

**Iteration:** `iter_new` asks the value's type for an iterator;
`for` loops then repeatedly call the iterator's `$next()` method, which
returns `[value, index]` (or `[key, value]` for objects) or `null` when
exhausted.

---

## 20. Interactive REPL

Run `ys` without a file (or `ys repl [init.ys]`):

```
$ ys
Y scripting language, Ctrl+D to exit.

>>> let x = 42
>>> x + 1
43
>>> fn greet(n) { return "Hi, " + n }
>>> greet("there")
Hi, there
```

Features:

- **Persistent state** — `let`, `const`, `fn` and `import` declarations stay in
  scope for later lines.
- **Auto-print** — a bare expression statement is wrapped in `printLn(...)`
  (calls whose name starts with `print` are not wrapped).
- **Multi-line input** — unbalanced `{ }`, `[ ]` or `( )` switch the prompt to
  `...`; continuation lines are auto-indented, and a closing `}` dedents.
- **Syntax highlighting** — keywords, strings, numbers and comments.
- **Completion** — Tab completes keywords, declared names, builtin functions
  and member names after `.`.
- **History** — saved to `.ys_history`.
- **Exit** — Ctrl+D.
