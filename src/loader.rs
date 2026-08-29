use crate::module::Module;

pub trait Loader {
    fn load_module(&self, path: &str) -> Result<Module, String>;
}

pub struct ModuleLoader {
    
}

impl Loader for ModuleLoader {
    fn load_module(&self, path: &str) -> Result<Module, String> {
        // Implement the logic to load a module from the given path
        // For now, we will return an error indicating that this is not implemented
        Err(format!("Loading module from path '{}' is not implemented yet.", path))
    }
}