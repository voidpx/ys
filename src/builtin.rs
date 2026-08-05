use std::collections::HashMap;
use std::sync::LazyLock;

use crate::vm::{VM, Value};

type NativeFunction = fn(&VM, &[Value]) -> Result<Option<Value>, String>;

pub static NATIVE_FUNCTIONS: LazyLock<HashMap<&'_ str, NativeFunction>> = LazyLock::new(|| {
    HashMap::from([
        ("print", print as NativeFunction),
        ("gc", gc as NativeFunction),
    ])
});

fn print(vm: &VM, args: &[Value]) -> Result<Option<Value>, String> {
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

fn gc(vm: &VM, _args: &[Value]) -> Result<Option<Value>, String> {
    
    Ok(None)
}