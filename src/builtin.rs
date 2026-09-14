use std::{collections::HashMap, sync::{Arc, LazyLock}};

use crate::{module::*, vm::{Value, YsError, YsErrorKind, YsVM, cur_vm}};

pub type NativeFunction = fn(vm: Arc<YsVM>, args: &[Value]) -> Result<CallResult, YsError>;

pub static BUILTIN_FUNCTIONS: LazyLock<HashMap<&'_ str, NativeFunction>> = LazyLock::new(|| {
    HashMap::from([
        ("print", print as NativeFunction),
        ("gc", gc as NativeFunction),
        ("print_vm_dump", print_vm_dump as NativeFunction),
    ])
});

pub static BUILTIN_MLOADER: BuiltinModuleLoader = BuiltinModuleLoader::new();

#[derive(Debug, Copy, Clone)]
pub struct BuiltinModuleLoader {
    version: u16
}

#[derive(Debug, Copy, Clone)]
struct BuiltinModuleInterpreter {

}

pub static BUILTIN_MODULE_INTERPRETER:BuiltinModuleInterpreter = BuiltinModuleInterpreter{};

impl ModuleInterpreter for BuiltinModuleInterpreter {
    fn call(&self, vm: Arc<YsVM>, _module: &Module, func: &Function, args: &[Value]) -> Result<CallResult, YsError> {
        let name: &str = func.name.as_ref();
        let func = BUILTIN_FUNCTIONS.get(name).ok_or_else(|| YsError::with_kind_message(&cur_vm(), YsErrorKind::RuntimeError, format!("Function not found: {}", name)))?;
        func(vm, args)
    }
}

impl BuiltinModuleLoader {
    pub const fn new() -> Self {
        BuiltinModuleLoader{version: 0}
    }
}

unsafe impl Send for BuiltinModuleLoader {}
unsafe impl Sync for BuiltinModuleLoader {}

impl ModuleLoader for BuiltinModuleLoader {
    fn name(&self) -> &'static str {
        "builtin"
    }

    fn load_module(&self, bc: &mut dyn std::io::prelude::Read) -> Result<Module, YsError> {
        Err(YsError::with_kind_message(&cur_vm(), YsErrorKind::RuntimeError, "builtin module doesn't support explicit loading, call resolve_load() instead".to_string()))
    }

    fn resolve(&self, path: &str) -> Result<Box<dyn std::io::prelude::Read>, YsError> {
        Err(YsError::with_kind_message(&cur_vm(), YsErrorKind::RuntimeError, "builtin module doesn't support explicit resolving, call resolve_load() instead".to_string()))
    }
    
    fn resolve_load(&self, path: &str) -> Result<Module, YsError> {
        if path == "std" || path == "builtin" {
            let mut m = Module::new(self.name().to_string(), self.version);
            let mut i = 0u32;
            for f in BUILTIN_FUNCTIONS.iter() {
                m.add_constant(Constant::Function(i));
                let a = *f.1 as usize as u64;
               
                let func = Function::new(f.0.to_string(), 
                0, 0,  a.to_le_bytes().to_vec(), ExceptionTable::new());
                m.add_function(func);
                i += 1;
            }
            m.interpreter = Some(&BUILTIN_MODULE_INTERPRETER);
            return Ok(m);
        }
        Err(YsError::with_kind_message(&cur_vm(), YsErrorKind::RuntimeError, format!("Couldn't load module: {}", path)))
    }
}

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

fn gc(vm: Arc<YsVM>, _args: &[Value]) -> Result<CallResult, YsError> {

    Ok(CallResult::Return(None))
}

fn print_vm_dump(vm: Arc<YsVM>, _args: &[Value]) -> Result<CallResult, YsError> {
    println!("\n================ VM FINAL STATE ================");
    Ok(CallResult::Return(None))
}