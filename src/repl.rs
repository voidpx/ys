use crate::{codegen::CodeGen, lexer::Lexer, module::ModuleBuilder, parser::Parser};


pub struct ReplCompiler {
    
}

impl ReplCompiler {
    pub fn compile(stmt: &str) -> Result<(), String> {
        let mut lexer = Lexer::new(stmt);
        let tokens = lexer.tokenize()?;
        let mut parser = Parser::new(tokens);
        let program = parser.parse()?;
        let mut mb = ModuleBuilder::new("<REPL>");
        {
            let mut codegen = CodeGen::new(&mut mb);
            codegen.generate(&program)?;
        }

        todo!()

    }
}


