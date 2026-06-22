# Stacktrace Implementation

## Overview

Stacktraces provide detailed debugging information when exceptions occur. When an uncaught exception is thrown, the VM captures the entire call stack and displays it alongside the error message.

## Features

### Automatic Stack Capture

When an exception is thrown and not caught:
- All active function calls are recorded
- Function names and instruction pointers are preserved
- The trace is formatted for easy reading

### Example Output

```
VM Runtime Error: Error from inner_func
Stack trace:
  at inner_func() [ip: 0x35]
  at middle_func() [ip: 0x46]
  at outer_func() [ip: 0x57]
```

## Components

### StackFrame Structure

Each frame in the stack trace contains:
```rust
pub struct StackFrame {
    pub function_name: String,        // Function name (e.g., "my_function")
    pub instruction_pointer: usize,   // Bytecode address of the call
}
```

### VM Stacktrace Fields

```rust
pub stack_trace: Vec<StackFrame>,           // Current call stack trace
pub function_map: HashMap<usize, String>,   // Maps bytecode offsets to function names
```

### Assembler Metadata Extraction

The `assemble_with_metadata()` function:
1. Parses assembly labels like `__fn_function_name:`
2. Records the bytecode offset for each function
3. Returns both bytecode and function metadata

```rust
pub fn assemble_with_metadata(source: &str) -> Result<(Vec<u8>, HashMap<usize, String>), String>
```

## Implementation Details

### CallFrame Enhancement

`CallFrame` now includes function name information:
```rust
pub struct CallFrame {
    pub return_address: usize,
    pub local_variables: Vec<Value>,
    pub function_name: String,     // NEW: For debugging
}
```

### Stacktrace Capture

When an exception occurs:
```rust
pub fn capture_stack_trace(&mut self) {
    self.stack_trace.clear();
    
    for frame in self.call_stack.iter() {
        self.stack_trace.push(StackFrame::new(
            frame.function_name.clone(),
            frame.return_address,
        ));
    }
}
```

### Error Formatting

```rust
pub fn format_error_with_trace(&self, error: &str) -> String {
    let mut result = format!("{}\n", error);
    
    if !self.stack_trace.is_empty() {
        result.push_str("Stack trace:\n");
        for frame in self.stack_trace.iter().rev() {
            result.push_str(&frame.format());
            result.push('\n');
        }
    }
    
    result.trim().to_string()
}
```

## Usage

### Automatic with run-asm

When using `run-asm`, the system automatically:
1. Assembles the code with `assemble_with_metadata()`
2. Registers functions with the VM
3. Displays stacktraces on uncaught exceptions

```bash
ys run-asm program.asm
```

### Manual Function Registration

You can manually register functions with the VM:
```rust
vm.register_function(0x1000, "my_function".to_string());
```

## Example Programs

### Program with Caught Exception (No Stacktrace)

```javascript
fn risky() {
    throw "Error!";
}

fn safe_wrapper() {
    try {
        risky();
    } catch (err) {
        // Handled - no stacktrace printed
    }
}

safe_wrapper();  // Executes successfully
```

### Program with Uncaught Exception (With Stacktrace)

```javascript
fn level_3() {
    throw "Deep error";
}

fn level_2() {
    level_3();
}

fn level_1() {
    level_2();
}

level_1();  // Shows full stacktrace
```

Output:
```
VM Runtime Error: Deep error
Stack trace:
  at level_3() [ip: 0x1a]
  at level_2() [ip: 0x2c]
  at level_1() [ip: 0x3e]
```

## Debugging Tips

### Identifying Problem Functions

The stacktrace shows the exact call chain when an error occurs:
- Top frame: Where the error occurred
- Middle frames: Intermediate function calls
- Bottom frame: Entry point to the error chain

### Using Instruction Pointers

The `[ip: 0xaddress]` indicates the bytecode offset:
- Use for correlating with disassembled bytecode
- Helps identify exact instruction that triggered the call
- Useful for performance analysis

### Catching and Re-throwing

You can catch an exception, add context, and re-throw:
```javascript
fn process() {
    try {
        risky_operation();
    } catch (err) {
        throw "Process failed: " + err;
    }
}
```

This creates a new stacktrace starting from `process()`.

## Technical Details

### Stack Unwinding

When an exception is thrown:
1. VM checks exception handlers
2. If handler exists, stack is unwound to handler's level
3. Execution jumps to catch block (no stacktrace shown)
4. If no handler, stacktrace is captured and formatted
5. Error with stacktrace is returned to caller

### Performance Considerations

- Stacktrace capture only happens on uncaught exceptions
- Minimal overhead during normal execution
- No performance impact for caught exceptions
- Function metadata lookup is O(1) via HashMap

### Memory Usage

- Stacktrace only exists during exception processing
- Cleared after exception is handled
- Function metadata is loaded once at startup
- No accumulation of traces over time

## Limitations and Future Enhancements

### Current Limitations

- Stacktrace limited to direct function calls
- Inline functions don't appear in trace
- Source code line numbers not currently tracked

### Possible Future Enhancements

- Source file and line number information
- Local variable inspection in each frame
- Filtering by function name or module
- Custom stacktrace callbacks
- Stacktrace to string conversion for logging

## Integration with Exception Handling

Stacktraces work seamlessly with the exception handling system:

- **Try blocks**: No stacktrace shown for caught exceptions
- **Finally blocks**: Execute after stacktrace capture (if any)
- **Re-throwing**: Creates new stacktrace from re-throw point
- **Nested try blocks**: Each level can have its own trace

Example:
```javascript
fn outer() {
    try {
        inner();
    } catch (e) {
        // Stacktrace only includes inner() at this point
        try {
            throw "Re-throw with context";
        } catch (e2) {
            // New stacktrace includes outer() this time
        }
    }
}
```
