# YS Language Reference

## Overview

YS is a lightweight scripting language that compiles to a custom stack-based
bytecode VM.  It has two tiers:

| Tier | Input | Pipeline | Output |
|---|---|---|---|
| **YS language** | `.ys` source files | compiler → assembler → VM | exit code + side effects |
| **YS assembly** | `.asm` source files | assembler → VM | exit code + side effects |

---

## 1. YS Language (compiler)

The compiler accepts a JavaScript-like syntax with static scope and compiles
to YS assembly.

### 1.1 Types and literals

```
null                        // null
42                          // integer (i64)
3.14                        // float (f64)
"hello"                     // string
'a'                         // char → stored as integer
```

There are no implicit type coercions.  `1 == 1.0` is **false**; the `+`
operator on strings does concatenation.

### 1.2 Variables

```js
let x = 10;                 // mutable
const PI = 3.14;            // immutable (assignment error)
```

Variables are function-scoped.  Top-level variables are locals of the `main`
function.

### 1.3 Operators

| Category | Operators | Semantics |
|---|---|---|
| arithmetic | `+` `-` `*` `/` | int, float, mixed (→ float) |
| string concat | `+` | only string + string |
| comparison | `==` `!=` `<` `>` `<=` `>=` | return 0 or 1 |
| logical | `&&` `\|\|` | bitwise AND / OR (no short-circuit) |
| bitwise | `&` `\|` `^` `<<` `>>` | integer only |
| unary | `-x` `!x` `~x` | negate, boolean-not, bitwise-not |

### 1.4 Control flow

```js
if (cond) { ... }
else if (cond) { ... }
else { ... }

for (let i = 0; i < 10; i = i + 1) { ... }
for (;;) { ... }             // infinite loop

break;                       // exit innermost loop
continue;                    // next iteration of innermost loop
return expr;                 // from function
return;                      // return null
```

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

Capture analysis cascades through intermediate scopes: if `inner` references
`x` from two scopes up and `middle` doesn't reference `x` itself, `middle`
still captures `x` so it can forward it to `inner` via a non-local upvalue
descriptor.

### 1.6 Objects

```js
let point = { x: 10, y: 20 };
point.x = point.x + 5;       // field assignment
let v = point.x;             // field access
let child = point.child;     // missing → null
```

Objects are heap-allocated and traced by the garbage collector.

### 1.7 Exception handling

```js
try {
    throw "something broke";
} catch (err) {
    // err is the thrown message string
} finally {
    // always executes (on exception path)
}
```

- `throw expr` converts the expression to a string and raises the exception.
- `finally` blocks run during unwind (exception path only; normal-path
  finally runs via compiler-inserted jumps).
- Nested `try` blocks pick the innermost matching handler (depth-ordered).

### 1.8 Built-in functions

| Function | Signature | Behaviour |
|---|---|---|
| `print` | `print(a, b, ...)` | Formats each arg with `Value::format` and prints them space-separated to stdout. Returns nothing. |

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
  Used by the VM's `CLOSURE` instruction.
- If **no `.fn` directives appear** in a source, all instructions are wrapped
  in a single `main` function (backward-compatible fallback for trivial
  snippets).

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

Nested `try` blocks are supported.  The assembler generates proper depth
information so the VM picks the innermost handler.  After `.endtry` and
`.endcatch` the assembler inserts `jmp` instructions so normal and catch
paths both enter the `finally` block when one is present.  The `.endfinally`
point gets an `exit_finally` instruction that resumes or rethrows depending
on context.

### 2.2 Instructions

Each instruction is a mnemonic optionally followed by operands.  Spacing is
free-form.  Comments start with `;` or `#`.

#### Stack operations

| Mnemonic | Operand | Bytes | Description |
|---|---|---|---|
| `nop` | — | 1 | no-op |
| `pop` | — | 1 | discard stack top |
| `dup` | — | 1 | duplicate stack top |

#### Literals

| Mnemonic | Operand | Bytes | Description |
|---|---|---|---|
| `const` | literal | 5 | push a value from the constant pool |
| `const` | `null` | 5 | push `null` |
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
| `load_upvalue` | `N` | 5 | push upvalue slot `N` of current closure |
| `store_upvalue`| `N` | 5 | pop into upvalue slot `N` of current closure |

#### Arithmetic

| Mnemonic | Operand | Bytes | Description |
|---|---|---|---|
| `add` | — | 1 | `a + b` (int/float/mixed/string concat) |
| `sub` | — | 1 | `a - b` |
| `mul` | — | 1 | `a * b` |
| `div` | — | 1 | `a / b` (division by zero → exception) |

#### Comparisons

| Mnemonic | Operand | Bytes | Description |
|---|---|---|---|
| `eq` | — | 1 | push `a == b` (0 or 1) |
| `lt` | — | 1 | push `a < b` (0 or 1; int/float/mixed) |

`eq` compares string *content* (not heap index).  Object/array identities are
compared by reference.

#### Bitwise

| Mnemonic | Operand | Bytes | Description |
|---|---|---|---|
| `and` | — | 1 | `a & b` |
| `or` | — | 1 | `a \| b` |
| `xor` | — | 1 | `a ^ b` |
| `not` | — | 1 | `~a` (bitwise NOT) |
| `shl` | — | 1 | `a << b` |
| `shr` | — | 1 | `a >> b` |

All bitwise operations require both operands to be integers.

#### Control flow

| Mnemonic | Operand | Bytes | Description |
|---|---|---|---|
| `jmp` | `<label>` | 5 | unconditionally jump to offset of label |
| `jz` | `<label>` | 5 | pop, jump if zero/null/false |
| `halt` | `N` (opt) | 2 | stop execution, exit code `N` (default 0) |

#### Functions / closures

| Mnemonic | Operand | Bytes | Description |
|---|---|---|---|
| `call` | `<name> <N>` | 10 | push closure for `<name>`, call with `N` args |
| `call` | `<N>` | 5 | pop closure, call with `N` args |
| `ret` | — | 1 | return from function |
| `closure` | `<name> [l\|u idx]...` | varies | create closure capturing upvalues |

Upvalue descriptors:
- `l <slot>` — capture local variable at slot `<slot>` of the **current** frame.
- `u <idx>` — capture upvalue at index `<idx>` from the current frame's **own closure** (non-local chain).

#### Objects

| Mnemonic | Operand | Bytes | Description |
|---|---|---|---|
| `newobj` | — | 1 | allocate empty object on heap, push ref |
| `getattr` | — | 1 | `obj.key` → push value or `null` |
| `setattr` | — | 1 | `obj.key = val` |

Stack order for `getattr`: `[..., obj, key]` → `[..., value]`
Stack order for `setattr`: `[..., obj, key, val]` → `[...]`

#### Exceptions

| Mnemonic | Operand | Bytes | Description |
|---|---|---|---|
| `throw` | — | 1 | pop string and throw as exception |
| `exit_finally`| — (internal) | 5 | emitted at `.endfinally`; resumes or rethrows |

### 2.3 Labels

```
loop:
    ...
    jmp loop
```

Labels are local to the function.  They resolve to instruction offsets at
assembly time.

### 2.4 String escapes

Inside `"…"` strings: `\\n` `\\r` `\\t` `\\\\` `\\"` `\\'`
Inside `'…'` char literals: same set.

### 2.5 Example

```
.fn main
    .try
        const "boom"
        throw
    .endtry
    .catch
        const "caught: "
        load 0          ; exception message (on stack from VM)
        add             ; string concat
        call print 1
    .endcatch
    halt 0
.endfn
```

---

## 3. VM Bytecode Format

Binary files start with a 2-byte magic header `YS` followed by a structured
module.

### 3.1 Module layout

| Field | Size | Description |
|---|---|---|
| magic | 2 bytes | `0x59 0x53` ("YS") |
| version | 2 bytes | u16 LE (currently 1) |
| module name | length-prefixed string | u32 length + UTF-8 bytes |
| constant pool | … | u32 count + tagged entries |
| functions | … | u32 count + function records |

#### Constant tags

| Tag | Type | Payload |
|---|---|---|
| `0x00` | Null | — |
| `0x01` | Integer | i64 LE |
| `0x02` | Float | f64 LE |
| `0x03` | String | length-prefixed UTF-8 |
| `0x04` | Function | u32 LE (index into functions table) |

#### Function record

| Field | Type |
|---|---|
| name | length-prefixed string |
| num_args | u32 LE |
| num_upvalues | u32 LE |
| instructions | u32 length + bytes |
| exception table | u32 entry count + entries |

#### Exception entry

| Field | Type |
|---|---|
| start_ip | u32 LE |
| end_ip | u32 LE |
| catch_ip | byte flag + optional u32 LE |
| finally_ip | byte flag + optional u32 LE |
| depth | u32 LE |

---

## 4. VM Opcode Reference

| Hex | Mnemonic | Operands |
|---|---|---|
| `0x00` | `nop` | — |
| `0x01` | `const` | u32 LE (constant index) |
| `0x02` | `load` | u32 LE (slot) |
| `0x03` | `store` | u32 LE (slot) |
| `0x04` | `pop` | — |
| `0x05` | `add` | — |
| `0x06` | `sub` | — |
| `0x07` | `mul` | — |
| `0x08` | `div` | — |
| `0x09` | `eq` | — |
| `0x0A` | `lt` | — |
| `0x0B` | `call` | u32 LE (arg count) |
| `0x0C` | `ret` | — |
| `0x0D` | `jz` | u32 LE (target offset) |
| `0x0E` | `jmp` | u32 LE (target offset) |
| `0x0F` | `halt` | u8 (exit code) |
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
| `0x1B` | `try` | u32 LE (catch address) — *legacy, unused* |
| `0x1C` | `catch_pop`| — — *legacy, unused* |
| `0x1D` | `closure` | u32 function-const + u32 num-upvalues + N×u32 descriptors |
| `0x1E` | `load_upvalue` | u32 LE (upvalue slot) |
| `0x1F` | `store_upvalue`| u32 LE (upvalue slot) |
| `0x21` | `exit_finally`| u32 LE (resume address) |

---

## 5. Runtime Model

### 5.1 Stack

Operand stack carries `Value` items.  Arithmetic pops 2 pushes 1; comparison
pops 2 pushes 1 integer (0 or 1).

### 5.2 Call frames

Each `CALL` pushes a `CallFrame`:
- `func_index` — index into `module.functions`
- `ip` — instruction pointer within the function's bytecode
- `return_address` — ip to resume at after `RET`
- `local_variables` — `Vec<(Value, upvalue_heap_idx)>`
- `closure` — the `ClosureRef` that was invoked (for upvalue access)

### 5.3 Heap and GC

All objects, strings, closures, and upvalues live on a `VMHeap`.  A
tracing mark-sweep collector runs opportunistically between VM steps when
`allocations_since_gc >= gc_threshold` (default 10).  Roots: operand stack
values, call-frame locals, and call-frame closures.  Cycles are correctly
collected via reachability from roots.

### 5.4 Upvalues

An `UpValue` is either `Open` (pointing at a live call-frame slot) or
`Closed` (holding a snapshot `Value`).  When a frame is popped, any open
upvalue referencing its slots is closed.  Two closures capturing the same
local slot share a single `UpValue` object (dedup via the `.1` field of the
`(Value, upvalue_heap_idx)` tuple in `local_variables`).

### 5.5 Exception propagation

1. Error returned from `step()` (via `throw`, `div` by zero, stack
   underflow, etc.).
2. `handle_exception` sets `pending_rethrow` and walks the call stack.
3. In each frame it searches the exception table for the innermost matching
   entry (by `depth`).
4. If an entry has a `catch` → jump to `catch_ip`, push the error message.
5. If an entry has a `finally` (but no `catch`) → jump to `finally_ip` with
   `pending_rethrow` set.  The finally block runs; `exit_finally` rethrows
   to the next outer handler.
6. If no entry matches and there are more frames → unwind (close upvalues,
   pop frame).  If no frames remain → return `Err` with stack trace.

### 5.6 Native functions

`VM.native_functions: HashMap<String, fn(&[Value], &VMHeap) -> Result<Option<Value>, String>>`

Natives receive already-popped args and the heap.  Return `Some(v)` to push
a result, `None` for void.  The assembler automatically creates empty
`Function` entries for names referenced by `call`/`closure`; the VM routes
native calls at runtime by checking the name against the registry.

---

## 6. Examples

### 6.1 YS language → assembly → VM

```js
// counter.ys
fn make_counter() {
    let n = 0;
    fn inc() { n = n + 1; }
    fn get() { return n; }
    inc();
    inc();
    return get();
}
return make_counter();
```

Assembles to (simplified):
```
.fn main
    call __fn_make_counter 0
    halt 3
.endfn
.fn __fn_make_counter 0
    const 0
    store 0                        ; n = 0
    closure __fn_inc l 0
    store 1
    closure __fn_get l 0
    store 2
    load 1
    call 0                          ; inc()
    load 1
    call 0                          ; inc()
    load 2
    call 0                          ; get() → 2
    ret
.endfn
.fn __fn_inc 1                      ; captures [n]
    load_upvalue 0                  ; n
    const 1
    add
    store_upvalue 0                 ; n = n + 1
    ret
.endfn
.fn __fn_get 1                      ; captures [n]
    load_upvalue 0                  ; n
    ret
.endfn
```

### 6.2 Hand-written assembly

```asm
; hello.asm
.fn main
    const "Hello, World!"
    call print 1
    halt 0
.endfn
```

```
$ ys run-asm hello.asm
"Hello, World!"
```

---

## 7. CLI

```
ys compile <src.ys>         — compile to assembly (stdout)
ys assemble <src.asm> <out.bin> [--debug]
                            — assemble to bytecode file
ys run <out.bin> [--debug]  — execute bytecode file
ys run-asm <src.asm> [--debug]
                            — assemble + run in one step
```

`--debug` enables per-instruction VM tracing and lowers the GC threshold.