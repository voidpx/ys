use std::cell::{Cell, UnsafeCell};

use ys_core::{
    codegen::{CodeGen, Scope},
    module::ModuleBuilder,
    parser::Stmt,
    rt::Value,
    vm::{EvalResult, FuncId, InteractiveModule, YsVM, YsVMConfig},
};

pub trait ReplControl: std::fmt::Debug + Send + Sync {
    
    fn print_and_read(&mut self, ret: Result<Value, String>) -> Option<Vec<Stmt>>;

    fn init_program(&mut self) -> Vec<Stmt>;
}

pub struct Repl<S: ReplControl> {
    ss: UnsafeCell<S>,
    mb: UnsafeCell<ModuleBuilder>,
    ctx: Cell<Scope>,
}

unsafe impl<S: ReplControl> Send for Repl<S> {}
unsafe impl<S: ReplControl> Sync for Repl<S> {}

impl<S: ReplControl> std::fmt::Debug for Repl<S> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Repl")
            .field("ss", &self.ss)
            .field("mb", &self.mb)
            .field("ctx", &self.ctx.as_ptr())
            .finish()
    }
}

impl<S: ReplControl> InteractiveModule for Repl<S> {
    fn next(&self, ret: EvalResult) -> Option<FuncId> {
        let mut r = ret.map_err(|e| e.to_string());
        loop {
            let stmts = if let Some(s) = self.get_ss().print_and_read(r) {
                s
            } else {
                return None;
            };

            let mb = self.get_mb();
            let mut codegen = CodeGen::new(mb);

            let mut c = self.ctx.take();
            c.cleaup();
            let mut new_fidx: usize = 0;
            let ctx = codegen.extend_module(&stmts, c.clone(), &mut new_fidx);
            if ctx.is_err() {
                r = Err(ctx.unwrap_err());
                self.ctx.set(c); // restore in case of error
            } else {
                self.ctx.set(ctx.unwrap());
                return Some(new_fidx);
            }
        }
    }
}

impl<S: ReplControl> Repl<S> {
    pub fn new(mut s: S) -> Self {
        let program = s.init_program();
        let mut mb = ModuleBuilder::new("<REPL>");
        let mut codegen = CodeGen::new(&mut mb);
        let scope = codegen.generate(&program).unwrap();
        Self {
            ss: UnsafeCell::new(s),
            mb: UnsafeCell::new(mb),
            ctx: Cell::new(scope),
        }
    }

    pub fn run(&'static self) -> Result<(), String> {
        let mut config = YsVMConfig::new(false, true);
        config.interactive = Some(self);

        let vm = YsVM::new(config);
        vm.run_module(&self.get_mb().module);
        Ok(())
    }

    fn get_mb(&self) -> &mut ModuleBuilder {
        let mb = unsafe { &mut *self.mb.get() };
        mb
    }

    fn get_ss(&self) -> &mut S {
        let s = unsafe { &mut *self.ss.get() };
        s
    }
}
