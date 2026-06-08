# gc_test.asm: Demonstration of dynamic memory allocation, cyclic references, and tracing garbage collection.

# Initialize loop counter: local 0 = 0
const 0
store 0

loop:
    # Check if loop counter (local 0) < 50
    load 0
    const 50
    lt
    jz done    # If local 0 >= 50 (i.e. lt returns 0), jump to done

    # 1. Allocate object A
    newobj
    store 1    # local 1 = object A

    # 2. Allocate object B
    newobj
    store 2    # local 2 = object B

    # 3. Create a cyclic reference: A.ref = B; B.ref = A
    load 1
    const "ref"
    load 2
    setattr

    load 2
    const "ref"
    load 1
    setattr

    # 4. Attach a temporary string to A
    load 1
    const "temp_str"
    const "IterTemp"
    setattr

    # 5. Nullify local 1 and 2 to orphan the cyclic objects.
    # This leaves the cyclic objects (and the string) with no roots,
    # making them eligible for Mark-Sweep collection.
    const null
    store 1
    const null
    store 2

    # Increment loop counter: local 0 = local 0 + 1
    load 0
    const 1
    add
    store 0

    jmp loop

done:
    # Halt execution
    halt
