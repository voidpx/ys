use std::cell::{Cell, RefCell, UnsafeCell};

use crate::{codegen::{CodeGen, Scope}, error::YsError, lexer::Lexer, module::{Module, ModuleBuilder}, parser::{Parser, Stmt}, rt::{CallFrame, Frame, YsResult}, vm::{InteractiveModule, YsVM, YsVMConfig}};


pub trait ReplControl: std::fmt::Debug + Send + Sync {
    fn read_stmts(&mut self, error: Option<String>) -> Vec<Stmt>;
}

pub struct Repl<S: ReplControl> {
    ss: UnsafeCell<S>,
    mb: UnsafeCell<ModuleBuilder>,
    ctx: UnsafeCell<Scope>,

}

unsafe impl<S: ReplControl> Send for Repl<S>{} 
unsafe impl<S: ReplControl> Sync for Repl<S>{}

impl<S: ReplControl> std::fmt::Debug for Repl<S> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Repl").field("ss", &self.ss).field("mb", &self.mb)
        .field("ctx", &self.ctx.get()).finish()
    }
}

impl<S: ReplControl> InteractiveModule for Repl<S> {
    fn done_eval(&self, error: Option<YsError>) {
        let mut err = error.map_or(None, |e| e.message.clone());
        loop {
            let stmts = self.get_ss().read_stmts(err);
          
            let mb = self.get_mb();
            let mut codegen = CodeGen::new(mb);
            
            let c = self.get_ctx();
    
            let ctx = codegen.extend_module(&stmts, c.clone());
            if ctx.is_err() {
                err = Some(ctx.unwrap_err());
                continue;
            }
            *c = ctx.unwrap();
        
            return;
        }
    }
}

impl<S: ReplControl> Repl<S> {
    
    pub fn new(s: S) -> Self {
        let mut lexer = Lexer::new("");
        let tokens = lexer.tokenize().unwrap();
        let mut parser = Parser::new(tokens);
        let program = parser.parse().unwrap();
        let mut mb = ModuleBuilder::new("<REPL>");
        let mut codegen = CodeGen::new(&mut mb);
        let scope = codegen.generate(&program).unwrap();
        Self {ss: UnsafeCell::new(s), mb: UnsafeCell::new(mb), ctx: UnsafeCell::new(scope)}
    }

    pub fn run(&'static self) -> Result<(), String> {
        let mut config = YsVMConfig::new(true);
        config.interactive = Some(self);

        let vm = YsVM::new(config);
        vm.run_module(&self.get_mb().module);
        Ok(())
    }

    fn get_mb(&self) -> &mut ModuleBuilder {
        let mb = unsafe {
            &mut *self.mb.get()
        };
        mb
    }

    fn get_ctx(&self) -> &mut Scope {
        let c = unsafe {
            &mut *self.ctx.get()
        };
        c
    }

    fn get_ss(&self) -> &mut S {
        let s = unsafe {
            &mut *self.ss.get()
        };
        s
    }


}


