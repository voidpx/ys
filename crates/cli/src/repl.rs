use std::cell::{Cell, UnsafeCell};

use crate::{
    codegen::{CodeGen, Scope},
    error::YsError,
    module::ModuleBuilder,
    parser::Stmt,
    rt::Value,
    vm::{InteractiveModule, YsVM, YsVMConfig},
};

pub trait ReplControl: std::fmt::Debug + Send + Sync {
    fn print_and_read(&mut self, ret: Option<Value>, error: Option<String>) -> Vec<Stmt>;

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
    fn done_eval(&self, ret: Option<Value>, error: Option<YsError>) -> usize {
        let mut err = error.map_or(None, |e| Some(e.to_string()));
        loop {
            let stmts = self.get_ss().print_and_read(ret, err);

            let mb = self.get_mb();
            let mut codegen = CodeGen::new(mb);

            let mut c = self.ctx.take();
            c.cleaup();
            let mut new_fidx: usize = 0;
            let ctx = codegen.extend_module(&stmts, c.clone(), &mut new_fidx);
            if ctx.is_err() {
                err = Some(ctx.unwrap_err());
                self.ctx.set(c); // restore in case of error
            } else {
                self.ctx.set(ctx.unwrap());
                return new_fidx;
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
