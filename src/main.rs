mod lexer;
mod parser;
mod codegen;
mod compiler;
mod vm;
mod assembler;
mod module;
mod builtin;
mod disassembler;
mod opcodes;
mod utility;


use std::{collections::HashMap, sync::Arc};
use std::fs;
use std::path::PathBuf;
use std::process;

use clap::{Parser, Subcommand};

use module::Module;

use crate::vm::HeapObject;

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
    Repl,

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
    vm.run_bc(&bytecode);
}

// fn execute_module_bytes(
//     bytecode: Vec<u8>,
//     loaded_modules: std::collections::HashMap<String, Vec<u8>>,
//     debug: bool,
// ) {
//     let mut virtual_machine = vm::VM::new(bytecode);
//     virtual_machine.debug = debug;
//     virtual_machine.heap.gc_threshold = if debug { 5 } else { 20 };

//     // Pre-load modules
//     for (name, bytes) in &loaded_modules {
//         if bytes.starts_with(b"YS") {
//             if let Ok(module) = Module::from_bytes(bytes) {
//                 virtual_machine.loaded_modules.insert(name.clone(), module);
//             }
//         }
//     }

//     println!("Executing VM...");
//     match virtual_machine.run() {
//         Ok(exit_code) => {
//             println!("Execution completed successfully.");
//             print_vm_dump(&virtual_machine);
//             process::exit(exit_code as i32);
//         }
//         Err(e) => {
//             eprintln!("VM Runtime Error: {}", e);
//             print_vm_dump(&virtual_machine);
//             process::exit(1);
//         }
//     }
// }

/// Compile + run a YS source file using the direct bytecode path.
fn run_ys_file(path: &str, debug: bool) {
    let mut sig:[u8; 2] = [0; 2];
    {
        use std::io::Read;
        std::fs::File::open(path)
            .and_then(|mut f| {
                f.read_exact(&mut sig)?;
                Ok(())
            })
            .unwrap_or_else(|e| {
                eprintln!("Error reading file '{}': {}", path, e);
                process::exit(1);
            });

    }
    let bytecode: Vec<u8>;
    let mut loaded_modules: HashMap<String, Vec<u8>>;
    if (sig == [b'Y', b'S']) {
        // Already compiled bytecode, just run it
        bytecode = std::fs::read(path)
            .unwrap_or_else(|e| {
                eprintln!("Error reading file '{}': {}", path, e);
                process::exit(1);
            });
        loaded_modules = HashMap::new();
    } else {

        let source = std::fs::read_to_string(path)
            .unwrap_or_else(|e| {
                eprintln!("Error reading file '{}': {}", path, e);
                process::exit(1);
            });
    
        // Resolve imports: find `import { ... } from "..."` statements,
        // compile each referenced module, and add to loaded_modules.
        let parent_dir = std::path::Path::new(path).parent().unwrap_or(std::path::Path::new("."));
        loaded_modules = HashMap::new();
        resolve_imports(&source, parent_dir, &mut loaded_modules);
    
        println!("Compiling: {}", path);
        bytecode = match compiler::compile_to_bytes(&source) {
            Ok(b) => b,
            Err(e) => {
                eprintln!("Compiler Error: {}", e);
                process::exit(1);
            }
        };
    }

    let vm = vm::YsVM::new(vm::YsVMConfig::new(debug));
    vm.run_bc(&bytecode);

    // execute_module_bytes(bytecode, loaded_modules, debug);
}

/// Scan source for `import { ... } from "..."` and compile each imported module.
fn resolve_imports(
    source: &str,
    parent_dir: &std::path::Path,
    loaded: &mut HashMap<String, Vec<u8>>,
) {
    let mut rest = source;
    while let Some(pos) = rest.find("import") {
        rest = &rest[pos + 6..];

        // Try module-as syntax first: import "path" as alias
        let trimmed = rest.trim_start();
        if trimmed.starts_with('"') {
            if let Some(end) = trimmed[1..].find('"') {
                let module_name = trimmed[1..=end].to_string();
                if !module_name.is_empty() && !loaded.contains_key(&module_name) {
                    compile_module_file(&module_name, parent_dir, loaded);
                }
            }
        } else if trimmed.starts_with('\'') {
            if let Some(end) = trimmed[1..].find('\'') {
                let module_name = trimmed[1..=end].to_string();
                if !module_name.is_empty() && !loaded.contains_key(&module_name) {
                    compile_module_file(&module_name, parent_dir, loaded);
                }
            }
        }

        // Named-import syntax: import { names } from "path"
        if let Some(from_pos) = rest.find("from") {
            let after_from = rest[from_pos + 4..].trim_start();
            // Module name is either an identifier or a string literal
            let module_name: String = if after_from.starts_with('"') {
                if let Some(end) = after_from[1..].find('"') {
                    after_from[1..=end].to_string()
                } else {
                    continue;
                }
            } else if after_from.starts_with('\'') {
                if let Some(end) = after_from[1..].find('\'') {
                    after_from[1..=end].to_string()
                } else {
                    continue;
                }
            } else {
                // Identifier
                let end = after_from.find(|c: char| !c.is_alphanumeric() && c != '_' && c != '.')
                    .unwrap_or(after_from.len());
                after_from[..end].to_string()
            };

            if !module_name.is_empty() && !loaded.contains_key(&module_name) {
                compile_module_file(&module_name, parent_dir, loaded);
            }
        }
    }
}

fn compile_module_file(
    module_name: &str,
    parent_dir: &std::path::Path,
    loaded: &mut HashMap<String, Vec<u8>>,
) {
    let module_path = parent_dir.join(module_name);
    let module_path_str = module_path.to_string_lossy();
    let file_path = if module_path_str.ends_with(".ys") {
        module_path.clone()
    } else {
        std::path::PathBuf::from(format!("{}.ys", module_path_str))
    };

    if file_path.exists() {
        if let Ok(module_source) = std::fs::read_to_string(&file_path) {
            let module_parent = file_path.parent().unwrap_or(parent_dir);
            resolve_imports(&module_source, module_parent, loaded);

            println!("Compiling imported module: {}", file_path.display());
            if let Ok(module_bytes) = compiler::compile_to_bytes(&module_source) {
                loaded.insert(module_name.to_string(), module_bytes);
            }
        }
    }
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
                None => run_repl(debug),
            }
        }
        Some(Command::Repl) => {
            run_repl(debug);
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
                    println!("Successfully assembled to '{}' ({} bytes)", dest, bytecode.len());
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

fn run_repl(debug: bool) {
    use rustyline::error::ReadlineError;
    use rustyline::highlight::Highlighter;
    use rustyline::validate::{self, ValidationResult, Validator};
    use rustyline::completion::{Completer, Pair};
    use rustyline::hint::Hinter;
    use rustyline::Context;
    use rustyline::Helper;
    use std::borrow::Cow;
    use std::cell::RefCell;
    use std::rc::Rc;

    const KEYWORDS: &[&str] = &[
        "let", "const", "fn", "if", "else", "for", "return",
        "break", "continue", "try", "catch", "finally", "throw",
        "import", "export", "in", "true", "false", "null",
        "async", "await", "yield", "as",
    ];

    struct YsHelper {
        highlighter: YsHL,
        declared: Rc<RefCell<Vec<String>>>,
    }

    impl Helper for YsHelper {}
    impl Validator for YsHelper {
        fn validate(&self, _ctx: &mut validate::ValidationContext) -> rustyline::Result<ValidationResult> {
            Ok(ValidationResult::Valid(None))
        }
    }
    impl Hinter for YsHelper {
        type Hint = String;
        fn hint(&self, _line: &str, _pos: usize, _ctx: &Context<'_>) -> Option<String> { None }
    }
    impl Highlighter for YsHelper {
        fn highlight<'l>(&self, line: &'l str, pos: usize) -> Cow<'l, str> {
            self.highlighter.highlight(line, pos)
        }
        fn highlight_prompt<'b, 's: 'b, 'p: 'b>(&'s self, p: &'p str, d: bool) -> Cow<'b, str> { self.highlighter.highlight_prompt(p, d) }
        fn highlight_hint<'h>(&self, h: &'h str) -> Cow<'h, str> { self.highlighter.highlight_hint(h) }
        fn highlight_candidate<'c>(&self, c: &'c str, t: rustyline::CompletionType) -> Cow<'c, str> { self.highlighter.highlight_candidate(c, t) }
        fn highlight_char(&self, l: &str, p: usize, k: rustyline::highlight::CmdKind) -> bool { self.highlighter.highlight_char(l, p, k) }
    }

    impl Completer for YsHelper {
        type Candidate = Pair;
        fn complete(&self, line: &str, pos: usize, _ctx: &Context<'_>) -> rustyline::Result<(usize, Vec<Pair>)> {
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
                    matches.push(Pair { display: kw.to_string(), replacement: kw.to_string() });
                }
            }
            for name in self.declared.borrow().iter() {
                if name.starts_with(partial) && !matches.iter().any(|p| &p.display == name) {
                    matches.push(Pair { display: name.clone(), replacement: name.clone() });
                }
            }
            for name in builtin::BUILTIN_FUNCTIONS.keys() {
                if name.starts_with(partial) && !matches.iter().any(|p| &p.display == *name) {
                    matches.push(Pair { display: name.to_string().clone(), replacement: name.to_string().clone() });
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
            &'s self, prompt: &'p str, _default: bool,
        ) -> Cow<'b, str> {
            Cow::Borrowed(prompt)
        }
        fn highlight_hint<'h>(&self, hint: &'h str) -> Cow<'h, str> {
            Cow::Borrowed(hint)
        }
        fn highlight_candidate<'c>(
            &self, candidate: &'c str, _completion: rustyline::CompletionType,
        ) -> Cow<'c, str> {
            Cow::Borrowed(candidate)
        }
        fn highlight_char(&self, _line: &str, _pos: usize, _kind: rustyline::highlight::CmdKind) -> bool {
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
                if i < chars.len() { result.push('"'); i += 1; }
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
                while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '.' || chars[i] == 'x' || chars[i] == 'X' || chars[i].is_ascii_hexdigit()) {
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

    let mut rl = rustyline::Editor::<YsHelper, rustyline::history::DefaultHistory>::new().unwrap();
    rl.set_helper(Some(helper));
    let _ = rl.load_history(".ys_history");

    println!("YS REPL — type expressions or statements, Ctrl+D to exit.");
    println!();

    let mut source = String::new(); // persistent declarations
    let mut buffer = String::new(); // current multi-line input
    let mut prompt = ">>> ";

    loop {
        match rl.readline(prompt) {
            Ok(line) => {
                let trimmed = line.trim();
                if trimmed.is_empty() && buffer.is_empty() { continue; }
                if buffer.is_empty() && (trimmed == "exit" || trimmed == "quit") { break; }

                if !buffer.is_empty() || !trimmed.is_empty() {
                    buffer.push_str(&line);
                    buffer.push('\n');
                }

                // Count open braces to decide if we need more input.
                let open: usize = buffer.chars().filter(|&c| c == '{').count();
                let close: usize = buffer.chars().filter(|&c| c == '}').count();
                if open > close {
                    prompt = "... ";
                    continue;
                }

                // Got complete input.
                prompt = ">>> ";
                rl.add_history_entry(&line).ok();
                let input = buffer.trim().to_string();
                buffer.clear();

                // Classify the input.
                let is_decl = input.starts_with("let ")
                    || input.starts_with("const ") || input.starts_with("fn ")
                    || input.starts_with("async ") || input.starts_with("import ")
                    || input.starts_with("export ");

                // Detect if the input contains a top-level assignment `=` (not ==, !=, <=, etc.)
                let is_assign = has_assign(&input);

                let is_stmt = is_decl
                    || is_assign
                    || input.starts_with("if ") || input.starts_with("for ")
                    || input.starts_with("return ") || input.starts_with("try ")
                    || input.starts_with("throw ") || input.starts_with("await ")
                    || input.ends_with(';')
                    || input.ends_with('}');
                // Bare function calls like `foo(args)` and `print(...)` are
                // compiled as statements — the function itself produces output.
                // Other expressions are wrapped in `print()` to show their value.
                let is_bare_call = input.ends_with(')')
                    && !is_decl
                    && !is_assign
                    && !input.starts_with("if ") && !input.starts_with("for ")
                    && !input.starts_with("return ") && !input.starts_with("try ")
                    && !input.starts_with("throw ") && !input.ends_with(';')
                    && !input.ends_with('}');
                let is_print_call = input.starts_with("print(") && input.ends_with(')');

                let compilable = if is_stmt || is_print_call || is_bare_call {
                    if input.ends_with(';') || input.ends_with('}') {
                        format!("{}{}\n", source, input)
                    } else {
                        format!("{}{};\n", source, input)
                    }
                } else {
                    format!("{}print({});\n", source, input)
                };

                match compiler::compile_to_bytes(&compilable) {
                    Ok(bytecode) => {
                        // Persist declarations and assignments so they're
                        // available to subsequent REPL commands.
                        if is_decl || is_assign {
                            source.push_str(&input);
                            source.push('\n');
                            if is_decl {
                                extract_names(&input, &mut declared.borrow_mut());
                            }
                        }
                        let vm = vm::YsVM::new(vm::YsVMConfig { debug, sched_quota: 50});
                        vm.run_bc(&bytecode);
                    }
                    Err(e) => eprintln!("Error: {}", e),
                }
            }
            Err(ReadlineError::Interrupted) => {
                buffer.clear();
                prompt = ">>> ";
                continue;
            }
            Err(ReadlineError::Eof) => break,
            Err(e) => { eprintln!("read error: {}", e); break; }
        }
    }
    let _ = rl.save_history(".ys_history");
    println!("Bye!");
}

/// Check if input contains an assignment: bare `=` or compound `+=`, `-=`, etc.
/// Returns false for `==`, `!=`, `<=`, `>=`, `=>` which are comparisons/arrows.
fn has_assign(input: &str) -> bool {
    let chars: Vec<char> = input.chars().collect();
    let mut i = 0;
    // Skip past string literals
    while i < chars.len() {
        if chars[i] == '"' {
            i += 1;
            while i < chars.len() && chars[i] != '"' {
                if chars[i] == '\\' { i += 1; }
                i += 1;
            }
            if i < chars.len() { i += 1; } // skip closing "
            continue;
        }
        if chars[i] == '\'' {
            i += 1;
            while i < chars.len() && chars[i] != '\'' {
                if chars[i] == '\\' { i += 1; }
                i += 1;
            }
            if i < chars.len() { i += 1; }
            continue;
        }
        if chars[i] == '=' {
            // Check preceding char — if it's one of !<>=+-*/&|^%, it's compound assignment
            if i > 0 {
                let prev = chars[i - 1];
                if prev == '!' || prev == '<' || prev == '>' || prev == '='
                    || prev == '+' || prev == '-' || prev == '*' || prev == '/' || prev == '%'
                    || prev == '&' || prev == '|' || prev == '^'
                {
                    return true; // compound assignment: +=, -=, *=, etc.
                }
            }
            // Check next char — if it's '=', it's ==
            if i + 1 < chars.len() && chars[i + 1] == '=' {
                i += 2;
                continue;
            }
            // Check next char — if it's '>', it's =>
            if i + 1 < chars.len() && chars[i + 1] == '>' {
                i += 2;
                continue;
            }
            return true; // bare assignment: =
        }
        i += 1;
    }
    false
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

fn print_vm_dump(vm: &Arc<vm::YsVM>) {
    println!("\n================ VM FINAL STATE ================");
    println!("Number of workers:    {}", vm.workers.read().unwrap().len());
    println!("Number of Y routines: {}", vm.ys_routines.do_read(|m| m.len()));
    // println!("\n[Operand Stack] (len={}):", vm.stack.len());
    // if vm.stack.is_empty() {
    //     println!("  (empty)");
    // } else {
    //     for (i, val) in vm.stack.data.iter().enumerate() {
    //         println!("  [{}] {}", i, val.format(&vm.heap));
    //     }
    // }

    // println!("\n[Call Stack] (len={}):", vm.call_stack.len());
    // for (i, frame) in vm.call_stack.iter().enumerate() {
    //     let vars_str: Vec<String> = frame.local_variables.iter()
    //         .map(|v| v.0.format(&vm.heap))
    //         .collect();
    //     println!("  [{}] Return Addr: {}, Locals: [{}]", i, frame.ip, vars_str.join(", "));
    // }

    let heap = &vm.heap;
    let objects = unsafe {&*heap.objects.get()};
    let free_list = unsafe {&*heap.free_list.get()};
    
    println!("\n[Heap Objects] (active={}):", objects.len() - free_list.len());
    let mut active_count = 0;
    for (idx, obj) in objects.iter().enumerate() {
        match obj {
            vm::HeapObject::Free => {}
            vm::HeapObject::String(s) => {
                println!("  Heap[{}] String: \"{}\"", idx, s);
                active_count += 1;
            }
            vm::HeapObject::Object(map) => {
                let mut parts = Vec::new();
                for (k, v) in map {
                    parts.push(format!("\"{}\": {}", k, v.format(&vm.heap)));
                }
                parts.sort();
                println!("  Heap[{}] Object: {{ {} }}", idx, parts.join(", "));
                active_count += 1;
            }
            vm::HeapObject::ByteArray(bytes) => {
                println!("  Heap[{}] ByteArray: <{} bytes>", idx, bytes.len());
                active_count += 1;
            }
            vm::HeapObject::Closure(closure) => {
                println!("  Heap[{}] Closure: captures={}", idx, closure.upvalues.len());
                active_count += 1;
            }
            _ => {
                println!("  Heap[{}] Other: {:?}", idx, obj);
                active_count += 1;
            }
        }
    }
    if active_count == 0 {
        println!("  (none)");
    }
    println!("================================================\n");
}
