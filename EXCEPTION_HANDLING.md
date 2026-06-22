# Exception Handling Documentation

## Overview
The YS language now supports structured exception handling with `try`, `catch`, and `finally` blocks, as well as explicit exception throwing with the `throw` statement.

## Exception Types

The VM can raise the following exception types:
- **RuntimeError**: General runtime errors
- **TypeError**: Type-related errors
- **ReferenceError**: Invalid references
- **DivisionByZero**: Division by zero operation
- **StackUnderflow**: Stack operation error
- **NullPointer**: Null pointer dereference

## Syntax

### Try-Catch Block
```javascript
try {
    // Code that might throw an exception
    let result = dangerous_operation();
} catch (err) {
    // err contains the error message as a string
    print("Caught error: ", err);
}
```

### Try-Finally Block
```javascript
try {
    // Code that might throw
    let file = open_file("data.txt");
} finally {
    // Always executes, with or without exception
    close_file(file);
}
```

### Try-Catch-Finally Block
```javascript
try {
    let data = fetch_data();
} catch (error) {
    handle_error(error);
} finally {
    cleanup();
}
```

### Throw Statement
```javascript
throw "Custom error message";
throw "Invalid input: value must be positive";
```

## Built-in Exception Sources

### Division by Zero
```javascript
try {
    let x = 10 / 0;  // Throws DivisionByZero
} catch (err) {
    // err = "Error: Division by zero"
}
```

### Stack Operations
```javascript
try {
    pop();  // On empty stack, throws StackUnderflow
} catch (err) {
    // err = "Error: Stack underflow"
}
```

## Exception Propagation

Exceptions propagate up the call stack until caught:

```javascript
fn inner() {
    throw "Error from inner";
}

fn outer() {
    try {
        inner();  // Exception propagates out
    } catch (e) {
        // Caught here
    }
}
```

## Best Practices

1. **Catch Specific Exceptions**: Use meaningful error messages for debugging
```javascript
try {
    validate_input(userInput);
} catch (err) {
    if (err == "Invalid input") {
        // Handle input validation
    }
}
```

2. **Use Finally for Cleanup**: Guarantee cleanup code runs
```javascript
let resource = acquire_resource();
try {
    use_resource(resource);
} finally {
    release_resource(resource);  // Always runs
}
```

3. **Throw Early**: Detect errors as soon as possible
```javascript
fn process_data(data) {
    if (data == null) {
        throw "Data cannot be null";
    }
    // Process data...
}
```

4. **Provide Context**: Make error messages descriptive
```javascript
throw "File not found: " + filename;
throw "Invalid array index: " + index + " (length: " + array_length + ")";
```

## VM Instructions

### THROW (0x1A)
Pops the top stack value (error message string) and throws it as an exception.
```
CONST "Error message"
THROW
```

### TRY (0x1B)
Sets up an exception handler pointing to a catch block. Operand is the catch address.
```
TRY <catch_address>
```

### CATCH_POP (0x1C)
Pops the exception handler and pushes the caught exception message onto the stack.
```
CATCH_POP
```

## Exception Handler Stack

The VM maintains a stack of exception handlers. When an exception occurs:
1. The topmost handler is activated
2. The catch block executes
3. The handler is popped from the stack
4. Execution continues after the try-catch block

If no handlers are available, execution terminates with an error.

## Example Program

```javascript
// Complete exception handling example
fn divide(a, b) {
    try {
        if (b == 0) {
            throw "Cannot divide by zero";
        }
        let result = a / b;
        return result;
    } catch (err) {
        print("Division error: ", err);
        return 0;
    }
}

let x = 10;
let y = 0;
let result = 0;

try {
    result = divide(x, y);
} catch (e) {
    print("Error occurred: ", e);
} finally {
    print("Operation complete");
}
```

## Nested Try-Catch Blocks

```javascript
try {
    try {
        throw "Inner error";
    } catch (inner_err) {
        print("Inner catch: ", inner_err);
        throw "Re-thrown from inner";
    }
} catch (outer_err) {
    print("Outer catch: ", outer_err);
}
```

## Performance Considerations

- Setting up try blocks has minimal overhead
- Exception handling has performance cost only when exceptions are thrown
- Finally blocks always execute, even on exception
- Exception handlers maintain a stack for proper nesting

## Compatibility

Exception handling integrates seamlessly with:
- Function calls and returns
- Variable scoping
- Control flow (if/else, for loops)
- Garbage collection
