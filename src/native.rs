use std::{collections::HashMap, sync::{Arc, LazyLock, Mutex}};

use crate::{error::{YsError, YsErrorKind::RuntimeError}, mloader::ModuleLoader, module::{CallResult, Constant, ExFunction, ExModule, ExceptionTable, FUNC_NATIVE, Function, MOD_EXT, Module, ModuleInterpreter}, rt::Value, vm::YsVM};

#[derive(Debug, Copy, Clone)]
pub struct NativeModuleInterpreter {
    _unused: u8
}

impl NativeModuleInterpreter {

    fn is_module_loaded_by_me(&self, module: &Module) -> bool {
        let it = module.ex_module.unwrap().interpreter;
        let ita = it as *const dyn ModuleInterpreter as *const ();
        let nita = &NATIVE_MODULE_INTERPRETER as *const NativeModuleInterpreter as *const ();
        return std::ptr::eq(ita,  nita);
    }
}

impl ModuleInterpreter for NativeModuleInterpreter {
    
    fn call(&self, vm: Arc<YsVM>, module: &Module, func: &Function, args: &[Value]) -> Result<CallResult, YsError> {
        let m = &module.ex_module.unwrap();
        let it = m.interpreter;
        if !self.is_module_loaded_by_me(module) {
            return it.call(vm, module, func, args);
        }
        let a = unsafe { &*(u64::from_le_bytes(func.instructions[0..8].try_into().unwrap()) as *const ExFunction) };
        a(vm, args)
    }
    
}

static NATIVE_MODULES: LazyLock<Mutex<HashMap<&'_ str, ExModule>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

#[derive(Debug, Copy, Clone)]
pub struct NativeModuleLoader;


pub static NATIVE_MODULE_INTERPRETER: NativeModuleInterpreter = NativeModuleInterpreter {_unused: 0};

pub static NATIVE_MODULE_LOADER: NativeModuleLoader = NativeModuleLoader;

unsafe impl Send for NativeModuleLoader {}
unsafe impl Sync for NativeModuleLoader {}

impl ModuleLoader for NativeModuleLoader {
    fn name(&self) -> &'static str {
        "native"
    }

    fn load_module(&self, _: &mut dyn std::io::prelude::Read) -> Result<Module, YsError> {
        Err(YsError::with_kind_message(RuntimeError, "builtin module doesn't support explicit loading, call resolve_load() instead".to_string()))
    }

    fn resolve(&self, _: &str) -> Result<Box<dyn std::io::prelude::Read>, YsError> {
        Err(YsError::with_kind_message(RuntimeError, "builtin module doesn't support explicit resolving, call resolve_load() instead".to_string()))
    }
    
    fn resolve_load(&self, path: &str) -> Result<Module, YsError> {
        let l = NATIVE_MODULES.lock().unwrap();
        let em = l.get(path).ok_or_else(|| YsError::with_kind_message(
            RuntimeError, format!("Couldn't load module: {}", path)))?;
        let mut m = Module::new(path.to_string(), 0 as u16);
        m.flags |= MOD_EXT;
        let mut i = 0u32;
        for f in em.func_table.iter() {
            m.add_constant(Constant::Function(i));
            let fa = f.1;
            let a = fa as *const ExFunction as usize as u64;
            
            let func = Function::new(f.0.to_string(), 
            0, 0,  a.to_le_bytes().to_vec(), ExceptionTable::new()).with_flags(FUNC_NATIVE);
            m.add_function(func);
            i += 1;
        }
        m.ex_module = Some(ExModule{ interpreter: em.interpreter, func_table: em.func_table });
        return Ok(m);
    }
}

pub fn register_native_modules<F>(register: F) 
where F: FnOnce(&mut HashMap<&'static str, ExModule>)
{
    let mut lock = NATIVE_MODULES.lock().unwrap();
    register(&mut *lock);
    // register native modules
}
