mod assembler;
mod builtin;
mod codegen;
mod compiler;
mod disassembler;
mod error;
mod event;
mod file;
mod heap;
mod lexer;
mod mloader;
mod module;
mod native;
mod opcodes;
mod parser;
mod repl;
mod rt;
mod utility;
mod vm;
mod yr;

use std::{fs, io::Read};
use std::path::PathBuf;
use std::process;

use clap::{Error, Parser, Subcommand};
use libc::passwd;
use rustyline::history::FileHistory;

use crate::codegen::CodeGen;
use crate::module::ModuleBuilder;
use crate::parser::Expr;
use crate::{compiler::{compile, compile_to_module}, lexer::{Lexer, Token}, module::Module, parser::Stmt::{self, ExprStmt}, repl::{Repl, ReplControl}, vm::YsVMConfig};

/// Y scripting language interpreter and toolchain.
#[derive(Parser)]
#[command(
    name = "ys",
    version,
    about = "The Y scripting language interpreter and toolchain",
    propagate_version = true
)]
struct Cli {
    /// Enable verbose instruction tracing and GC prints.
    #[arg(short, long, global = true)]
    debug: bool,

    /// YS source (.ys) or bytecode (.ybc) file to compile and run (default action).
    #[arg(value_name = "FILE")]
    file: Option<PathBuf>,

    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Start the interactive REPL.
    Repl {
        file: Option<PathBuf>
    },

    /// Compile a YS source file to textual assembly.
    Compile {
        /// Path to the YS source file (.ys).
        file: PathBuf,
    },

    /// Assemble a textual assembly file into bytecode (.ybc).
    Assemble {
        /// Path to the textual assembly file (.asm).
        src: PathBuf,
        /// Destination path for the compiled bytecode.
        dest: PathBuf,
    },

    /// Run pre-compiled bytecode (.ybc).
    Run {
        /// Path to the bytecode file (.ybc).
        file: PathBuf,
    },

    /// Assemble a textual assembly file and run it.
    RunAsm {
        /// Path to the textual assembly file (.asm).
        file: PathBuf,
    },

    /// Compile, assemble, and run a YS source file.
    RunYs {
        /// Path to the YS source file (.ys).
        file: PathBuf,
    },

    /// Disassemble a compiled bytecode file (.ybc) into readable assembly.
    Disasm {
        /// Path to the bytecode file (.ybc).
        file: PathBuf,
    },
}

/// Shared VM execution: set up debug / GC threshold, run, print dump.
fn execute_bytecode(bytecode: Vec<u8>, debug: bool) {
    let vm = vm::YsVM::new(vm::YsVMConfig::new(debug));
    let code = vm.run_bc(&bytecode);
    std::process::exit(code as i32);
}

/// Compile + run a YS source file using the direct bytecode path.
fn run_ys_file(path: &str, debug: bool) {
    let vm = vm::YsVM::new(vm::YsVMConfig::new(debug));
    let code = vm.run(path);
    std::process::exit(code as i32);
}

fn main() {
    let cli = Cli::parse();
    let debug = cli.debug;

    match &cli.command {
        None => {
            // No subcommand given: a FILE positional means compile & run it,
            // otherwise fall back to the interactive REPL.
            match &cli.file {
                Some(file) => run_ys_file(&file.to_string_lossy(), debug),
                None => run_repl(debug, None),
            }
        }
        Some(Command::Repl { file }) => {
            let f: Option<&str> = if let Some(p) = file {
                let r = unsafe { std::mem::transmute::<&str, &'static str>(&p.to_string_lossy()) };
                Some(r)
            } else {
                None
            };
            run_repl(debug, f);
        }
        Some(Command::Compile { file }) => {
            match compiler::compile_file(&file.to_string_lossy()) {
                Ok(_) => {
                    //println!("{}", assembly);
                }
                Err(e) => {
                    eprintln!("Compiler Error: {}", e);
                    process::exit(1);
                }
            }
        }
        Some(Command::Assemble { src, dest }) => {
            let src = src.to_string_lossy();
            let dest = dest.to_string_lossy();

            println!("Reading assembly from: {}", src);
            let source = match fs::read_to_string(src.as_ref()) {
                Ok(s) => s,
                Err(e) => {
                    eprintln!("Error reading source file '{}': {}", src, e);
                    process::exit(1);
                }
            };

            println!("Assembling...");
            match assembler::assemble(&source) {
                Ok(bytecode) => {
                    if let Err(e) = fs::write(dest.as_ref(), &bytecode) {
                        eprintln!("Error writing bytecode to '{}': {}", dest, e);
                        process::exit(1);
                    }
                    println!(
                        "Successfully assembled to '{}' ({} bytes)",
                        dest,
                        bytecode.len()
                    );
                }
                Err(e) => {
                    eprintln!("Assembler Error:\n{}", e);
                    process::exit(1);
                }
            }
        }
        Some(Command::Run { file }) => {
            let file = file.to_string_lossy();
            println!("Loading bytecode from: {}", file);
            let bytecode = match fs::read(file.as_ref()) {
                Ok(b) => b,
                Err(e) => {
                    eprintln!("Error reading binary file '{}': {}", file, e);
                    process::exit(1);
                }
            };

            execute_bytecode(bytecode, debug);
        }
        Some(Command::RunAsm { file }) => {
            let file = file.to_string_lossy();
            println!("Reading assembly from: {}", file);
            let source = match fs::read_to_string(file.as_ref()) {
                Ok(s) => s,
                Err(e) => {
                    eprintln!("Error reading source file '{}': {}", file, e);
                    process::exit(1);
                }
            };

            println!("Assembling...");
            let bytecode = match assembler::assemble(&source) {
                Ok(b) => b,
                Err(e) => {
                    eprintln!("Assembler Error:\n{}", e);
                    process::exit(1);
                }
            };

            execute_bytecode(bytecode, debug);
        }
        Some(Command::RunYs { file }) => {
            run_ys_file(&file.to_string_lossy(), debug);
        }
        Some(Command::Disasm { file }) => {
            let file = file.to_string_lossy();
            let bytecode = match fs::read(file.as_ref()) {
                Ok(b) => b,
                Err(e) => {
                    eprintln!("Error reading bytecode file '{}': {}", file, e);
                    process::exit(1);
                }
            };
            match disassembler::disassemble(&bytecode) {
                Ok(text) => print!("{}", text),
                Err(e) => {
                    eprintln!("Disassembly Error: {}", e);
                    process::exit(1);
                }
            }
        }
    }
}

fn run_repl(debug: bool, file: Option<&'static str>) {
    use rustyline::Context;
    use rustyline::Helper;
    use rustyline::completion::{Completer, Pair};
    use rustyline::error::ReadlineError;
    use rustyline::highlight::Highlighter;
    use rustyline::hint::Hinter;
    use rustyline::validate::{self, ValidationResult, Validator};
    use std::borrow::Cow;
    use std::cell::RefCell;
    use std::rc::Rc;

    const KEYWORDS: &[&str] = &[
        "let", "const", "fn", "if", "else", "match", "for", "return", "break", "continue", "try",
        "catch", "finally", "throw", "import", "from", "export", "in", "true", "false", "null",
        "as", "yr", "await",
    ];

    struct YsHelper {
        highlighter: YsHL,
        declared: Rc<RefCell<Vec<String>>>,
    }

    impl Helper for YsHelper {}
    impl Validator for YsHelper {
        fn validate(
            &self,
            _ctx: &mut validate::ValidationContext,
        ) -> rustyline::Result<ValidationResult> {
            Ok(ValidationResult::Valid(None))
        }
    }
    impl Hinter for YsHelper {
        type Hint = String;
        fn hint(&self, _line: &str, _pos: usize, _ctx: &Context<'_>) -> Option<String> {
            None
        }
    }
    impl Highlighter for YsHelper {
        fn highlight<'l>(&self, line: &'l str, pos: usize) -> Cow<'l, str> {
            self.highlighter.highlight(line, pos)
        }
        fn highlight_prompt<'b, 's: 'b, 'p: 'b>(&'s self, p: &'p str, d: bool) -> Cow<'b, str> {
            self.highlighter.highlight_prompt(p, d)
        }
        fn highlight_hint<'h>(&self, h: &'h str) -> Cow<'h, str> {
            self.highlighter.highlight_hint(h)
        }
        fn highlight_candidate<'c>(
            &self,
            c: &'c str,
            t: rustyline::CompletionType,
        ) -> Cow<'c, str> {
            self.highlighter.highlight_candidate(c, t)
        }
        fn highlight_char(&self, l: &str, p: usize, k: rustyline::highlight::CmdKind) -> bool {
            self.highlighter.highlight_char(l, p, k)
        }
    }

    impl Completer for YsHelper {
        type Candidate = Pair;
        fn complete(
            &self,
            line: &str,
            pos: usize,
            _ctx: &Context<'_>,
        ) -> rustyline::Result<(usize, Vec<Pair>)> {
            let up_to_cursor = &line[..pos.min(line.len())];
            let start = up_to_cursor
                .rfind(|c: char| !c.is_alphanumeric() && c != '_')
                .map_or(0, |i| i + 1);
            let partial = &up_to_cursor[start..];

            if partial.is_empty() {
                return Ok((pos, vec![]));
            }

            let mut matches: Vec<Pair> = Vec::new();
            for kw in KEYWORDS {
                if kw.starts_with(partial) {
                    matches.push(Pair {
                        display: kw.to_string(),
                        replacement: kw.to_string(),
                    });
                }
            }
            for name in self.declared.borrow().iter() {
                if name.starts_with(partial) && !matches.iter().any(|p| &p.display == name) {
                    matches.push(Pair {
                        display: name.clone(),
                        replacement: name.clone(),
                    });
                }
            }
            for name in builtin::BUILTIN_FUNCTIONS.keys() {
                if name.starts_with(partial) && !matches.iter().any(|p| &p.display == *name) {
                    matches.push(Pair {
                        display: name.to_string().clone(),
                        replacement: name.to_string().clone(),
                    });
                }
            }
            Ok((start, matches))
        }
    }

    #[derive(Clone)]
    struct YsHL;
    impl Highlighter for YsHL {
        fn highlight<'l>(&self, line: &'l str, _pos: usize) -> Cow<'l, str> {
            Cow::Owned(highlight_ys(line))
        }
        fn highlight_prompt<'b, 's: 'b, 'p: 'b>(
            &'s self,
            prompt: &'p str,
            _default: bool,
        ) -> Cow<'b, str> {
            Cow::Borrowed(prompt)
        }
        fn highlight_hint<'h>(&self, hint: &'h str) -> Cow<'h, str> {
            Cow::Borrowed(hint)
        }
        fn highlight_candidate<'c>(
            &self,
            candidate: &'c str,
            _completion: rustyline::CompletionType,
        ) -> Cow<'c, str> {
            Cow::Borrowed(candidate)
        }
        fn highlight_char(
            &self,
            _line: &str,
            _pos: usize,
            _kind: rustyline::highlight::CmdKind,
        ) -> bool {
            true
        }
    }

    // Simple ANSI syntax highlighting for YS.
    fn highlight_ys(line: &str) -> String {
        let keywords = KEYWORDS;
        let mut result = String::with_capacity(line.len() + 64);
        let chars: Vec<char> = line.chars().collect();
        let mut i = 0;
        while i < chars.len() {
            let c = chars[i];
            // Strings
            if c == '"' {
                result.push_str("\x1b[32m\""); // green
                i += 1;
                while i < chars.len() && chars[i] != '"' {
                    if chars[i] == '\\' && i + 1 < chars.len() {
                        result.push('\\');
                        result.push(chars[i + 1]);
                        i += 2;
                    } else {
                        result.push(chars[i]);
                        i += 1;
                    }
                }
                if i < chars.len() {
                    result.push('"');
                    i += 1;
                }
                result.push_str("\x1b[0m");
                continue;
            }
            // Comments
            if c == '/' && i + 1 < chars.len() && chars[i + 1] == '/' {
                result.push_str("\x1b[90m"); // grey
                while i < chars.len() {
                    result.push(chars[i]);
                    i += 1;
                }
                result.push_str("\x1b[0m");
                continue;
            }
            // Numbers
            if c.is_ascii_digit() {
                result.push_str("\x1b[36m"); // cyan
                while i < chars.len()
                    && (chars[i].is_ascii_digit()
                        || chars[i] == '.'
                        || chars[i] == 'x'
                        || chars[i] == 'X'
                        || chars[i].is_ascii_hexdigit())
                {
                    result.push(chars[i]);
                    i += 1;
                }
                result.push_str("\x1b[0m");
                continue;
            }
            // Identifiers / keywords
            if c.is_ascii_alphabetic() || c == '_' {
                let start = i;
                while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '_') {
                    i += 1;
                }
                let word: String = chars[start..i].iter().collect();
                if keywords.contains(&word.as_str()) {
                    result.push_str("\x1b[35m"); // magenta
                    result.push_str(&word);
                    result.push_str("\x1b[0m");
                } else {
                    result.push_str(&word);
                }
                continue;
            }
            // Default: just copy
            result.push(c);
            i += 1;
        }
        result
    }

    let declared = Rc::new(RefCell::new(Vec::<String>::new()));
    let helper = YsHelper {
        highlighter: YsHL,
        declared: declared.clone(),
    };

    let rl = rustyline::Editor::<YsHelper, rustyline::history::DefaultHistory>::new().unwrap();
    let rl = Box::leak(Box::new(rl));
    rl.set_helper(Some(helper));
    let _ = rl.load_history(".ys_history");

    println!("Y scripting language, Ctrl+D to exit.");
    println!();

    // let mut source = String::new(); // persistent declarations
    
    #[derive(Debug)]
    struct SourceReader<'a> {
        rl: &'a mut rustyline::Editor<YsHelper, FileHistory>,
        parser: crate::parser::Parser,
        init_file: Option<&'a str>,
    }
    
    unsafe impl<'a> Sync for SourceReader<'a> {}
    unsafe impl<'a> Send for SourceReader<'a> {}

    fn stmt_completed(tokens: &[(Token, usize)]) -> bool {
        let mut open_braces: u32 = 0;
        let mut closed_braces: u32 = 0;
        let mut open_brakets: u32 = 0;
        let mut closed_brakets: u32 = 0;
        let mut open_parens: u32 = 0;
        let mut closed_parens: u32 = 0;
        
        for t in tokens {
            match &t.0 {
                Token::LBrace => open_braces += 1,
                Token::RBrace => closed_braces += 1,
                Token::LBracket => open_brakets += 1,
                Token::RBracket => closed_brakets += 1,
                Token::LParen => open_parens += 1,
                Token::RParen => closed_parens += 1,
                _ => {}
            }
        }
        open_braces == closed_braces && open_brakets == closed_brakets && open_parens == closed_parens

    }

    impl<'a> SourceReader<'a> {
        fn new(rl: &'a mut rustyline::Editor<YsHelper, FileHistory>, file: Option<&'a str>) -> Self {
            Self {rl, parser: crate::parser::Parser::new(Vec::new()), init_file: file}
        }

        fn check_tokens(&self, stmt: &str) -> Result<Option<Vec<(Token, usize)>>, String> {
            let mut lexer = Lexer::new(stmt);
            let tok = lexer.tokenize()?;
            if stmt_completed(&tok) {
                Ok(Some(tok))
            } else {
                Ok(None)
            }
        }

        /// compile and record parser state
        fn compile(&mut self, source: &str) -> Result<Vec<Stmt>, String> {
            let mut lexer = Lexer::new(source);
            let tokens = lexer.tokenize()?;
            let mut p = self.parser(tokens);
            let program = p.parse()?;
            self.save_parser_state(&p);
            Ok(program)
        }

        fn init_program(&mut self, f: &str) -> Result<Vec<Stmt>, String> {
            let mut src = String::new();
            fs::File::open(f).map_err(|e| e.to_string())?
            .read_to_string(&mut src).map_err(|e| e.to_string())?;
            self.compile(&src)
        }

        fn parser(&mut self, tokens: Vec<(Token, usize)>) -> crate::parser::Parser {
            // manage some parser state
            let c = self.parser.lambda_counter;
            let mut parser = crate::parser::Parser::new(tokens);
            parser.lambda_counter = c;
            parser
        }

        fn save_parser_state(&mut self, p: &crate::parser::Parser) {
            self.parser.lambda_counter = p.lambda_counter;
        }

    }
    
    impl<'a> ReplControl for SourceReader<'a> {

        fn init_program(&mut self) -> Vec<Stmt> {
            if let Some(f) = self.init_file {
                self.init_program(f).unwrap_or_else(|e| {
                    eprintln!("{}", e);
                    self.compile("").unwrap()
                })
            } else {
                self.compile("").unwrap()
            }
        }

        fn read_stmts(&mut self, error: Option<String>) -> Vec<Stmt> {
            let mut buffer = String::new(); // current multi-line input
            let prompt_normal = ">>>";
            let prompt_more = "...";
            let mut prompt = prompt_normal;
            let mut err = error;
            loop {
                if let Some(e) = err.take() {
                    eprintln!("{}", e);
                    buffer.clear();
                    prompt = prompt_normal;
                }
                match self.rl.readline(prompt) {
                    Ok(line) => {
                        let trimmed = line.trim();
                        if trimmed.is_empty() && buffer.is_empty() {
                            continue;
                        }

                        if !buffer.is_empty() || !trimmed.is_empty() {
                            buffer.push_str(&line);
                            buffer.push('\n');
                        }

                        self.rl.add_history_entry(&line).ok();

                        let tok = self.check_tokens(&buffer);
                        if tok.is_err() {
                            err = Some(tok.unwrap_err());
                            continue;
                        }

                        let tokens = tok.unwrap();

                        if tokens.is_none() {
                            prompt = prompt_more;
                            continue;
                        } else {
                            prompt = prompt_normal;
                        }
                        
                        let mut p = self.parser(tokens.unwrap());
                        let pr = p.parse();
                        if pr.is_err() {
                            err = Some(pr.unwrap_err());
                            continue;
                        } else {
                            let mut stmt = pr.unwrap();
                            if stmt.len() == 1 && matches!(&stmt[0], ExprStmt { .. }) {
                                let mut prnt = false;
                                match &stmt[0] {
                                    ExprStmt { expr, .. } => {
                                        match expr {
                                            Expr::Ident(name) if name != "print" => prnt = true,
                                            _ => {}
                                        }
                                    }
                                    _ => unreachable!()
                                }
                                if prnt {
                                    let s = "print(".to_owned() + buffer.trim() + ")";
                                    p = self.parser(Lexer::new(&s).tokenize().unwrap());
                                    stmt = p.parse().unwrap();
                                }
                            }
                            self.save_parser_state(&p);
                            buffer.clear();
                            return stmt;
                        }
                    }
                    Err(ReadlineError::Interrupted) => {
                        buffer.clear();
                        prompt = prompt_normal;
                        continue;
                    }
                    Err(ReadlineError::Eof) => {break;}
                    Err(e) => {
                        eprintln!("read error: {}", e);
                        break;
                    }
                };

            }
            self.rl.save_history(".ys_history").unwrap();
            process::exit(0);
        }
    }

    let repl = Box::leak(Box::new(Repl::new(SourceReader::new(rl, file))));
    _ = repl.run();

}

/// Extract variable and function names from a declaration for autocomplete.
fn extract_names(input: &str, names: &mut Vec<String>) {
    let trimmed = input.trim();
    if let Some(rest) = trimmed.strip_prefix("let ") {
        // let x = 1, y = 2;
        for part in rest.split(',') {
            if let Some(name) = part.trim().split('=').next() {
                let name = name.trim().to_string();
                if !name.is_empty() && !names.contains(&name) {
                    names.push(name);
                }
            }
        }
    } else if let Some(rest) = trimmed.strip_prefix("const ") {
        for part in rest.split(',') {
            if let Some(name) = part.trim().split('=').next() {
                let name = name.trim().to_string();
                if !name.is_empty() && !names.contains(&name) {
                    names.push(name);
                }
            }
        }
    } else if let Some(rest) = trimmed.strip_prefix("fn ") {
        if let Some(name) = rest.split('(').next() {
            let name = name.trim().to_string();
            if !name.is_empty() && !names.contains(&name) {
                names.push(name);
            }
        }
    } else if let Some(rest) = trimmed.strip_prefix("import ") {
        // import { a, b } from "mod"
        if let Some(brace_end) = rest.find('}') {
            for part in rest[1..brace_end].split(',') {
                let name = part.trim().to_string();
                if !name.is_empty() && !names.contains(&name) {
                    names.push(name);
                }
            }
        }
    }
}
