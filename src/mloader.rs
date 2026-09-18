use std::{fmt::Debug, io::Read, ops::DerefMut};

use crate::{compiler::compile_file, module::Module, vm::{YsError, YsErrorKind::{self, CompileError}, cur_vm}};

pub trait ModuleLoader: Debug + Sync + Send {
    fn name(&self) -> &'static str;
    fn load_module(&self, bc: &mut dyn Read) -> Result<Module, YsError>;
    fn resolve(&self, path: &str) -> Result<Box<dyn Read>, YsError>;
    fn resolve_load(&self, path: &str) -> Result<Module, YsError> {
        let mut r = self.resolve(path)?;
        self.load_module(r.deref_mut())
    }
}

pub static YS_MLOADER: YsModuleLoader = YsModuleLoader {};

#[derive(Debug, Copy, Clone)]
pub struct YsModuleLoader;

impl ModuleLoader for YsModuleLoader {

    fn name(&self) -> &'static str {
        "YS"
    }

    fn load_module(&self, bc: &mut dyn Read) -> Result<Module, YsError> {
        let mut v: Vec<u8> = Vec::new();
        let r = bc.read_to_end(&mut v).map_err(|e| YsError::with_message(&cur_vm(), e.to_string()))?;
        if v.starts_with(b"YS") {
            let m = Module::from_bytes(&v).map_err(
                |e| YsError::with_kind_message(&cur_vm(), YsErrorKind::RuntimeError, "Not a valid Ys byte code module".to_string()))?;
            Ok(m)
        } else {
            Err(YsError::with_kind_message(&cur_vm(), YsErrorKind::RuntimeError, "Not a Ys byte code module".to_string()))
        }
    }

    fn resolve(&self, path: &str) -> Result<Box<dyn Read>, YsError> {
        let p: String;
        if path.ends_with(".ys") {
            p = compile_file(path).map_err(
                |e| YsError::with_kind_message(&cur_vm(), CompileError, e.to_string()))?;
        } else {
            p = path.to_string();
        }
        let f = std::fs::File::open(p).map_err(|e| YsError::with_message(&cur_vm(), e.to_string()))?;
        Ok(Box::new(f))
    }
    
    fn resolve_load(&self, path: &str) -> Result<Module, YsError> {
        let mut r: Box<dyn Read> = self.resolve(path)?;
        self.load_module(r.deref_mut())
    }
}
