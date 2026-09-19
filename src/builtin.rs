use std::{collections::HashMap, sync::{Arc, LazyLock}};

use ys_macros::native_module;

use crate::{module::*, native::NATIVE_MODULE_INTERPRETER, vm::{Value, YsError, YsErrorKind::IllegalArgument, YsVM}};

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
    fn gc(vm: Arc<YsVM>, _args: &[Value]) -> Result<CallResult, YsError> {
    
        Ok(CallResult::Return(None))
    }
    
    #[native]
    fn print_vm_dump(vm: Arc<YsVM>, _args: &[Value]) -> Result<CallResult, YsError> {
        println!("\n================ VM FINAL STATE ================");
        Ok(CallResult::Return(None))
    }

    #[native]
    fn ByteArray(vm: Arc<YsVM>, args: &[Value]) -> Result<CallResult, YsError> {
        let b: Vec<u8>;
        if args.len() < 1 {
            b = Vec::new();
        } else {
            let n = args[0].getInt()?;
            if n <= 0 {
                return Err(YsError::with_kind_message(&vm, IllegalArgument, "ByteArray(len): len must be > 0".to_string()));
            }
            b = Vec::with_capacity(n as usize);
        }
        let i = vm.heap.alloc_byte_array(b);
        Ok(CallResult::Return(Some(Value::ByteArrayRef(i))))
    }
}
