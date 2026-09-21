use std::{collections::HashMap, sync::{Arc, LazyLock}};

use ys_macros::native_module;

use crate::{error::{YsError, YsErrorKind::IllegalArgument}, 
    module::*, native::NATIVE_MODULE_INTERPRETER, 
    rt::{HeapObject, Value}, vm::YsVM};

struct Builtin;

#[native_module(builtin)]
impl Builtin {
    
    #[native]
    fn print(vm: Arc<YsVM>, args: &[Value]) -> Result<CallResult, YsError> {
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
        Ok(CallResult::Return(None))
    }
    
    #[native]
    fn gc(_: Arc<YsVM>, _args: &[Value]) -> Result<CallResult, YsError> {
    
        Ok(CallResult::Return(None))
    }
    
    #[native]
    fn print_vm_dump(vm: Arc<YsVM>, _args: &[Value]) -> Result<CallResult, YsError> {
        println!("\n================ VM STATE ================");
        println!("Number of workers:    {}", vm.workers.read().unwrap().len());
            println!("Number of Y routines: {}", vm.ys_routines.do_read(|m| m.len()));

            let heap = &vm.heap;
            let objects = unsafe {&*heap.objects.get()};
            let free_list = unsafe {&*heap.free_list.get()};
            
            println!("\n[Heap Objects] (active={}):", objects.len() - free_list.len());
            let mut active_count = 0;
            for (idx, obj) in objects.iter().enumerate() {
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
                        println!("  Heap[{}] Closure: captures={}", idx, closure.upvalues.len());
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

        Ok(CallResult::Return(None))
    }

    #[native("ByteArray")]
    fn new_byte_array(vm: Arc<YsVM>, args: &[Value]) -> Result<CallResult, YsError> {
        let b: Vec<u8>;
        if args.len() < 1 {
            b = Vec::new();
        } else {
            let n = args[0].get_int()?;
            if n <= 0 {
                return Err(YsError::with_kind_message(IllegalArgument, "ByteArray(len): len must be > 0".to_string()));
            }
            b = Vec::with_capacity(n as usize);
        }
        let i = vm.heap.alloc_byte_array(b);
        Ok(CallResult::Return(Some(Value::ByteArrayRef(i))))
    }
}
