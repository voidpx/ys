use std::collections::HashMap;
use std::sync::LazyLock;

use crate::vm::{VM, Value, HeapObject};

type NativeFunction = fn(&mut VM, &[Value]) -> Result<Option<Value>, String>;

pub static NATIVE_FUNCTIONS: LazyLock<HashMap<&'_ str, NativeFunction>> = LazyLock::new(|| {
    HashMap::from([
        ("print", print as NativeFunction),
        ("gc", gc as NativeFunction),
        ("print_vm_dump", print_vm_dump as NativeFunction),
    ])
});

fn print(vm: &mut VM, args: &[Value]) -> Result<Option<Value>, String> {
    let parts: Vec<String> = args.iter().map(|a| {    
    match a {
        Value::StringRef(idx) => {
            match vm.heap.get_string(*idx) {
                Ok(s) => s.to_string(),
                Err(_) => "<invalid string>".to_string(),
            }
        }
        _ => a.format(&vm.heap),
    }
    
    }).collect();
    println!("{}", parts.join(" "));
    Ok(None)
}

fn gc(vm: &mut VM, _args: &[Value]) -> Result<Option<Value>, String> {
    vm.collect_garbage();

    return print_vm_dump(vm, _args);

    //Ok(None)
}

fn print_vm_dump(vm: &mut VM, _args: &[Value]) -> Result<Option<Value>, String> {
    println!("\n================ VM FINAL STATE ================");
    println!("Instruction Pointer (IP): {}", vm.ip());
    println!("Status:                   {}", if vm.halted { "HALTED" } else { "RUNNING" });
    println!("\n[Operand Stack] (len={}):", vm.stack.len());
    if vm.stack.is_empty() {
        println!("  (empty)");
    } else {
        for (i, val) in vm.stack.data.iter().enumerate() {
            println!("  [{}] {}", i, val.format(&vm.heap));
        }
    }

    println!("\n[Call Stack] (len={}):", vm.call_stack.len());
    for (i, frame) in vm.call_stack.iter().enumerate() {
        let vars_str: Vec<String> = frame.local_variables.iter()
            .map(|v| v.0.format(&vm.heap))
            .collect();
        println!("  [{}] Return Addr: {}, Locals: [{}]", i, frame.ip, vars_str.join(", "));
    }

    println!("\n[Heap Objects] (active={}):", vm.heap.objects.len() - vm.heap.free_list.len());
    let mut active_count = 0;
    for (idx, obj) in vm.heap.objects.iter().enumerate() {
        match obj {
            HeapObject::Free => {}
            HeapObject::String(s) => {
                println!("  Heap[{}] String: \"{}\"", idx, s);
                active_count += 1;
            }
            HeapObject::Object(map) => {
                let mut parts = Vec::new();
                for (k, v) in map {
                    parts.push(format!("\"{}\": {}", k, v.format(&vm.heap)));
                }
                parts.sort();
                println!("  Heap[{}] Object: {{ {} }}", idx, parts.join(", "));
                active_count += 1;
            }
            HeapObject::ByteArray(bytes) => {
                println!("  Heap[{}] ByteArray: <{} bytes>", idx, bytes.len());
                active_count += 1;
            }
            HeapObject::Closure(closure) => {
                println!("  Heap[{}] Closure: func_addr=0x{:x}, captures={}", idx, closure.function_address, closure.upvalues.len());
                active_count += 1;
            }
            _ => {
                println!("  Heap[{}] Other: {:?}", idx, obj);
                active_count += 1;
            }
        }
    }
    if active_count == 0 {
        println!("  (none)");
    }
    println!("================================================\n");
    Ok(None)
}