mod dap;
mod debugger;
mod repl;

use ys_core::{assembler, bench, builtin, compiler, disassembler, vm};

use std::collections::HashMap;
// use std::os::unix::thread;
// use std::thread::{sleep, spawn};
// use std::time::Duration;
use std::path::PathBuf;
use std::process;
use std::{fs, io::Read};

use clap::{Parser, Subcommand};
use rustyline::history::FileHistory;

use repl::{Repl, ReplControl};
use ys_core::parser::Expr;
use ys_core::rt::Value;
use ys_core::{
    lexer::{Lexer, Token},
    parser::Stmt::{self, ExprStmt},
};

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
    Repl { file: Option<PathBuf> },

    /// Compile a YS source file to textual assembly.
    Compile {
        /// Path to the YS source file (.ys).
        file: PathBuf,
        
        #[arg(short = 'o', long = "out", value_name = "Output file")]
        out: Option<PathBuf>,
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

    /// Run built-in performance workloads and report timings.
    Bench {
        /// Measured iterations per workload.
        #[arg(short, long, default_value_t = 3)]
        iterations: u32,
        /// Unmeasured warmup iterations per workload.
        #[arg(long, default_value_t = 1)]
        warmup: u32,
        /// Only run workloads whose name contains this string.
        #[arg(long)]
        filter: Option<String>,
        /// Emit one JSON array instead of a table.
        #[arg(long)]
        json: bool,
        /// List workloads and exit.
        #[arg(long)]
        list: bool,
        /// Fail when a workload's mean run time exceeds this many milliseconds.
        #[arg(long)]
        max_ms: Option<f64>,
        /// Fail when the compile-stress mean exceeds this many milliseconds.
        #[arg(long)]
        max_compile_ms: Option<f64>,
    },

    /// Run a source or bytecode file under the interactive debugger.
    Debug {
        /// Path to the YS source (.ys) or bytecode (.ybc) file.
        file: PathBuf,
        /// Start running instead of stopping at the first instruction.
        #[arg(long)]
        no_stop: bool,
        /// Add a line breakpoint before starting (may be repeated).
        #[arg(short = 'b', long = "break", value_name = "LINE")]
        break_at: Vec<u32>,
    },

    /// run as DAP
    Dap { file: Option<PathBuf> },
}

/// Shared VM execution: set up debug / GC threshold, run, print dump.
fn execute_bytecode(bytecode: Vec<u8>, debug: bool) {
    let vm = vm::YsVM::new(vm::YsVMConfig::new(debug, false));
    let code = vm.run_bc(&bytecode);
    std::process::exit(code as i32);
}

/// Compile + run a YS source file using the direct bytecode path.
fn run_ys_file(path: &str, debug: bool) {
    let vm = vm::YsVM::new(vm::YsVMConfig::new(debug, false));
    let code = vm.run(path);
    std::process::exit(code as i32);
}

/// Run a `.ys` or `.ybc` file under the interactive CLI debugger.
fn run_debug(path: &str, stop_on_entry: bool, break_at: &[u32]) {
    let dbg: &'static debugger::CliDebugger = Box::leak(Box::new(debugger::CliDebugger::new(
        stop_on_entry,
        Some(path.to_string()),
        break_at,
    )));
    let mut config = vm::YsVMConfig::new(false, false);
    config.debugger = Some(dbg);
    let vm = vm::YsVM::new(config);
    let code = vm.run(path);
    std::process::exit(code as i32);
}

// memory allocation debug

// use std::alloc::{GlobalAlloc, Layout, System};
// use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

// struct Counting;
// static ALLOCATED: AtomicUsize = AtomicUsize::new(0);

// static DEALLOCATED: AtomicUsize = AtomicUsize::new(0);

// unsafe impl GlobalAlloc for Counting {
//     unsafe fn alloc(&self, l: Layout) -> *mut u8 {
//         ALLOCATED.fetch_add(l.size(), Relaxed);
//         unsafe { System.alloc(l) }
//     }
//     unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
//         DEALLOCATED.fetch_add(l.size(), Relaxed);
//         unsafe { System.dealloc(p, l) }
//     }
// }

// #[global_allocator]
// static A: Counting = Counting;

fn main() {
    // spawn(|| {

    //     loop {
    //         sleep(Duration::from_secs(1));
    //         let a = ALLOCATED.load(Relaxed);
    //         let d = DEALLOCATED.load(Relaxed);
    //         println!("memory allocated: {}, deallocated: {}, diff: {}", a, d, a-d);
    //     }
    // });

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
        Some(Command::Compile { file, out }) => {
            let o = out.as_ref().map(|p| unsafe {
                std::mem::transmute::<&str, &'static str>(&p.to_string_lossy())
            });
            match compiler::compile_file(&file.to_string_lossy(), o) {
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
        Some(Command::Bench {
            iterations,
            warmup,
            filter,
            json,
            list,
            max_ms,
            max_compile_ms,
        }) => {
            if let Err(e) = bench::run(
                *iterations,
                *warmup,
                filter.as_deref(),
                *json,
                *list,
                *max_ms,
                *max_compile_ms,
            ) {
                eprintln!("Benchmark error: {e}");
                process::exit(1);
            }
        }
        Some(Command::Debug {
            file,
            no_stop,
            break_at,
        }) => {
            run_debug(&file.to_string_lossy(), !*no_stop, break_at);
        }
        Some(Command::Dap { file }) => {
            dap::run(file.as_ref().map(|p| p.to_string_lossy().to_string()));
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

fn run_repl(_debug: bool, file: Option<&'static str>) {
    use rustyline::Context;
    use rustyline::Helper;
    use rustyline::completion::{Completer, Pair};
    use rustyline::error::ReadlineError;
    use rustyline::highlight::Highlighter;
    use rustyline::hint::Hinter;
    use rustyline::validate::{self, ValidationResult, Validator};
    use rustyline::{
        Cmd, ConditionalEventHandler, Event, EventContext, EventHandler, KeyEvent, RepeatCount,
    };
    use std::borrow::Cow;
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, LazyLock};

    const KEYWORDS: &[&str] = &[
        "let", "const", "fn", "if", "else", "match", "for", "return", "break", "continue", "try",
        "catch", "finally", "throw", "import", "from", "export", "in", "true", "false", "null",
        "as", "yr", "await",
    ];

    struct YsHelper {
        highlighter: YsHL,
        declared: Rc<RefCell<Vec<String>>>,
        members: Rc<RefCell<HashMap<String, Vec<String>>>>,
        /// Set when `}` is pressed, so `complete` handles the key.
        brace_key: Arc<AtomicBool>,
        /// Set by `complete` when the pending `}` closes a block.
        dedent: Arc<AtomicBool>,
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

    /// One indentation level. Spaces are used instead of a tab character so
    /// every level has exactly the same width: a tab is expanded against the
    /// terminal's tab stops, and because the prompt already occupies columns,
    /// the first level would be narrower than the following ones.
    const INDENT: &str = "    ";

    /// Tab candidate used when the cursor is not on a completable identifier
    /// and not in the leading whitespace: a single replacement of a literal
    /// tab, which rustyline inserts verbatim.
    fn literal_tab(pos: usize) -> (usize, Vec<Pair>) {
        (
            pos,
            vec![Pair {
                display: "\t".to_string(),
                replacement: "\t".to_string(),
            }],
        )
    }

    /// Member names provided by the VM's built-in types (`.readAsString`, `.parseInt`, ...).
    static MEMBER_NAMES: LazyLock<Vec<&'static str>> = LazyLock::new(|| {
        let mut names: Vec<&'static str> = ys_core::rt::YS_TYPES
            .iter()
            .flat_map(|ty| ty.methods_ref.keys().copied())
            .filter(|name| name.starts_with(|c: char| c.is_alphabetic() || c == '_'))
            .collect();
        names.sort_unstable();
        names.dedup();
        names
    });

    /// Identifier right before a trailing `.` (the receiver of a member access).
    fn member_receiver(prefix: &str) -> Option<&str> {
        let before = prefix.strip_suffix('.')?;
        let start = before
            .char_indices()
            .rev()
            .find(|(_, c)| !c.is_alphanumeric() && *c != '_')
            .map_or(0, |(i, c)| i + c.len_utf8());
        let ident = &before[start..];
        (!ident.is_empty()).then_some(ident)
    }

    impl Completer for YsHelper {
        type Candidate = Pair;
        fn complete(
            &self,
            line: &str,
            pos: usize,
            _ctx: &Context<'_>,
        ) -> rustyline::Result<(usize, Vec<Pair>)> {
            // `}` is routed through completion so `update` can apply the edit
            // with `LineBuffer::replace`, which leaves the cursor after the
            // inserted text (rustyline's `Cmd::Replace` leaves it before).
            if self.brace_key.swap(false, Ordering::Relaxed) {
                self.dedent.store(
                    pos == line.len()
                        && line.chars().all(char::is_whitespace)
                        && line.ends_with(INDENT),
                    Ordering::Relaxed,
                );
                return Ok((
                    pos,
                    vec![Pair {
                        display: "}".to_string(),
                        replacement: "}".to_string(),
                    }],
                ));
            }
            self.dedent.store(false, Ordering::Relaxed);

            let up_to_cursor = &line[..pos.min(line.len())];
            let start = up_to_cursor
                .char_indices()
                .rev()
                .find(|(_, c)| !c.is_alphanumeric() && *c != '_')
                .map_or(0, |(i, c)| i + c.len_utf8());
            let partial = &up_to_cursor[start..];
            let prefix = &up_to_cursor[..start];

            // `obj.` / `obj.part` is member access and always completes.
            let member = prefix.ends_with('.');
            let at_word_start =
                start == 0 || prefix.chars().next_back().is_some_and(char::is_whitespace);
            let at_word_end = line[pos.min(line.len())..]
                .chars()
                .next()
                .is_none_or(|c| !c.is_alphanumeric() && c != '_');
            let is_ident = partial.starts_with(|c: char| c.is_alphabetic() || c == '_');

            // Only complete a whole identifier that starts the line, follows
            // whitespace, or is a member access; anywhere else Tab is a plain
            // tab (indentation, etc.).
            let completable = at_word_end
                && if member {
                    partial.is_empty() || is_ident
                } else {
                    !partial.is_empty() && is_ident && at_word_start
                };
            if !completable {
                // Indent with spaces up to the next indentation stop so the
                // width does not depend on the terminal's tab stops.
                if up_to_cursor.chars().all(char::is_whitespace) {
                    let col = up_to_cursor.chars().count();
                    let pad = " ".repeat(INDENT.len() - col % INDENT.len());
                    return Ok((
                        pos,
                        vec![Pair {
                            display: pad.clone(),
                            replacement: pad,
                        }],
                    ));
                }
                return Ok(literal_tab(pos));
            }

            let declared = self.declared.borrow();
            let members = self.members.borrow();
            let mut names: Vec<&str> = Vec::new();
            if member {
                if let Some(keys) = member_receiver(prefix).and_then(|recv| members.get(recv)) {
                    names.extend(keys.iter().map(String::as_str));
                }
                names.extend(MEMBER_NAMES.iter().copied());
            } else {
                names.extend(declared.iter().map(String::as_str));
                names.extend(KEYWORDS.iter().copied());
                names.extend(builtin::BUILTIN_FUNCTIONS.keys().copied());
            }
            names.sort_unstable();
            names.dedup();

            let matches = names
                .into_iter()
                .filter(|name| name.starts_with(partial))
                .map(|name| Pair {
                    display: name.to_string(),
                    replacement: name.to_string(),
                })
                .collect();
            Ok((start, matches))
        }

        fn update(
            &self,
            line: &mut rustyline::line_buffer::LineBuffer,
            start: usize,
            elected: &str,
            cl: &mut rustyline::Changeset,
        ) {
            if self.dedent.swap(false, Ordering::Relaxed) {
                let len = line.len();
                let text = format!("{}}}", &line.as_str()[..len - INDENT.len()]);
                line.replace(0..len, &text, cl);
            } else {
                let end = line.pos();
                line.replace(start..end, elected, cl);
            }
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

    /// Routes `}` through completion: `Completer::update` applies the edit
    /// with `LineBuffer::replace`, which places the cursor after the inserted
    /// brace and can also remove one indentation level.
    struct BraceKey {
        pressed: Arc<AtomicBool>,
    }

    impl ConditionalEventHandler for BraceKey {
        fn handle(
            &self,
            _evt: &Event,
            _n: RepeatCount,
            _positive: bool,
            _ctx: &EventContext<'_>,
        ) -> Option<Cmd> {
            self.pressed.store(true, Ordering::Relaxed);
            Some(Cmd::Complete)
        }
    }

    let declared = Rc::new(RefCell::new(Vec::<String>::new()));
    let members = Rc::new(RefCell::new(HashMap::<String, Vec<String>>::new()));
    let brace_key = Arc::new(AtomicBool::new(false));
    let helper = YsHelper {
        highlighter: YsHL,
        declared: declared.clone(),
        members: members.clone(),
        brace_key: brace_key.clone(),
        dedent: Arc::new(AtomicBool::new(false)),
    };

    let config = rustyline::Config::builder()
        .completion_type(rustyline::CompletionType::List)
        .completion_show_all_if_ambiguous(true)
        .check_cursor_position(true)
        .build();
    let rl = rustyline::Editor::<YsHelper, rustyline::history::DefaultHistory>::with_config(config)
        .unwrap();
    let rl = Box::leak(Box::new(rl));
    rl.set_helper(Some(helper));
    rl.bind_sequence(
        KeyEvent::from('}'),
        EventHandler::Conditional(Box::new(BraceKey { pressed: brace_key })),
    );
    let _ = rl.load_history(".ys_history");

    println!("Y scripting language, Ctrl+D to exit.");
    println!();

    // let mut source = String::new(); // persistent declarations

    #[derive(Debug)]
    struct Interaction<'a> {
        rl: &'a mut rustyline::Editor<YsHelper, FileHistory>,
        parser: ys_core::parser::Parser,
        init_file: Option<&'a str>,
        declared: Rc<RefCell<Vec<String>>>,
        members: Rc<RefCell<HashMap<String, Vec<String>>>>,
    }

    unsafe impl<'a> Sync for Interaction<'a> {}
    unsafe impl<'a> Send for Interaction<'a> {}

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
        open_braces == closed_braces
            && open_brakets == closed_brakets
            && open_parens == closed_parens
    }

    /// Indentation for the next line of a multi-line entry: the previous
    /// line's indentation, plus one level when it ended with an opening brace.
    fn next_indent(buffer: &str, open_block: bool) -> String {
        let last_line = buffer.lines().last().unwrap_or("");
        let indent = &last_line[..last_line.len() - last_line.trim_start().len()];
        if open_block {
            format!("{indent}{INDENT}")
        } else {
            indent.to_string()
        }
    }

    impl<'a> Interaction<'a> {
        fn new(
            rl: &'a mut rustyline::Editor<YsHelper, FileHistory>,
            file: Option<&'a str>,
            declared: Rc<RefCell<Vec<String>>>,
            members: Rc<RefCell<HashMap<String, Vec<String>>>>,
        ) -> Self {
            Self {
                rl,
                parser: ys_core::parser::Parser::new(Vec::new()),
                init_file: file,
                declared,
                members,
            }
        }

        /// Tokenize `stmt` and report whether it forms a complete statement.
        fn check_tokens(&self, stmt: &str) -> Result<(bool, Vec<(Token, usize)>), String> {
            let mut lexer = Lexer::new(stmt);
            let tokens = lexer.tokenize()?;
            let completed = stmt_completed(&tokens);
            Ok((completed, tokens))
        }

        /// compile and record parser state
        fn compile(&mut self, source: &str) -> Result<Vec<Stmt>, String> {
            let mut lexer = Lexer::new(source);
            let tokens = lexer.tokenize()?;
            let mut p = self.parser(tokens);
            let program = p.parse()?;
            self.save_parser_state(&p);
            self.record_declared(&program);
            Ok(program)
        }

        /// Remember declared names so they can be tab-completed later.
        fn record_declared(&self, stmts: &[Stmt]) {
            let mut declared = self.declared.borrow_mut();
            let mut members = self.members.borrow_mut();
            collect_declared_names(stmts, &mut declared, &mut members);
        }

        fn init_program(&mut self, f: &str) -> Result<Vec<Stmt>, String> {
            let mut src = String::new();
            fs::File::open(f)
                .map_err(|e| e.to_string())?
                .read_to_string(&mut src)
                .map_err(|e| e.to_string())?;
            self.compile(&src)
        }

        fn parser(&mut self, tokens: Vec<(Token, usize)>) -> ys_core::parser::Parser {
            // manage some parser state
            let c = self.parser.lambda_counter;
            let mut parser = ys_core::parser::Parser::new(tokens);
            parser.lambda_counter = c;
            parser
        }

        fn save_parser_state(&mut self, p: &ys_core::parser::Parser) {
            self.parser.lambda_counter = p.lambda_counter;
        }
    }

    impl<'a> ReplControl for Interaction<'a> {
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

        fn print_and_read(&mut self, ret: Result<Value, String>) -> Option<Vec<Stmt>> {
            let mut buffer = String::new(); // current multi-line input
            let prompt_normal = ">>>";
            let prompt_more = "...";
            let mut prompt = prompt_normal;
            let mut open_block = false; // previous line ended with `{`

            let mut err = None;
            if let Ok(r) = ret {
                if !r.is_null() {
                    println!("{}", r.format().unwrap_or_else(|e| e.to_string()));
                }
            } else {
                err = Some(ret.unwrap_err());
            }
            loop {
                if let Some(e) = err.take() {
                    eprintln!("{}", e);
                    buffer.clear();
                    open_block = false;
                    prompt = prompt_normal;
                }
                // Continuation lines keep the previous indentation, plus one
                // level when the previous line opened a block.
                let indent = next_indent(&buffer, open_block);
                match self.rl.readline_with_initial(prompt, (indent.as_str(), "")) {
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

                        let (completed, tokens) = match self.check_tokens(&buffer) {
                            Ok(tokens) => tokens,
                            Err(e) => {
                                err = Some(e);
                                continue;
                            }
                        };

                        if !completed {
                            open_block = tokens
                                .iter()
                                .rev()
                                .find(|(token, _)| !matches!(token, Token::Eof))
                                .is_some_and(|(token, _)| matches!(token, Token::LBrace));
                            prompt = prompt_more;
                            continue;
                        }
                        prompt = prompt_normal;

                        let mut p = self.parser(tokens);
                        let pr = p.parse();
                        if pr.is_err() {
                            err = Some(pr.unwrap_err());
                            continue;
                        } else {
                            let mut stmt = pr.unwrap();
                            self.record_declared(&stmt);
                            if stmt.len() == 1 && matches!(&stmt[0], ExprStmt { .. }) {
                                let s = "return (".to_owned() + buffer.trim() + ")";
                                p = self.parser(Lexer::new(&s).tokenize().unwrap());
                                stmt = p.parse().unwrap();
                            }
                            self.save_parser_state(&p);
                            buffer.clear();
                            return Some(stmt);
                        }
                    }
                    Err(ReadlineError::Interrupted) => {
                        buffer.clear();
                        open_block = false;
                        prompt = prompt_normal;
                        continue;
                    }
                    Err(ReadlineError::Eof) => {
                        break;
                    }
                    Err(e) => {
                        eprintln!("read error: {}", e);
                        break;
                    }
                };
            }
            self.rl.save_history(".ys_history").unwrap();
            None
        }
    }

    let repl = Box::leak(Box::new(Repl::new(Interaction::new(
        rl,
        file,
        declared.clone(),
        members.clone(),
    ))));
    _ = repl.run();
}

/// Collect names declared by `stmts` (including nested blocks) for autocomplete,
/// along with the keys of object literals bound to variables (for `obj.<TAB>`).
fn collect_declared_names(
    stmts: &[Stmt],
    names: &mut Vec<String>,
    members: &mut HashMap<String, Vec<String>>,
) {
    fn add(name: &str, names: &mut Vec<String>) {
        let name = name.trim();
        if !name.is_empty() && !names.iter().any(|n| n == name) {
            names.push(name.to_string());
        }
    }

    fn add_members(
        name: &str,
        fields: &[(Expr, Expr)],
        members: &mut HashMap<String, Vec<String>>,
    ) {
        let keys = members.entry(name.to_string()).or_default();
        for (key, _) in fields {
            if let Expr::Ident(k) = key {
                if !keys.contains(k) {
                    keys.push(k.clone());
                }
            }
        }
    }

    for stmt in stmts {
        match stmt {
            Stmt::Let { name, value, .. } | Stmt::Const { name, value, .. } => {
                add(name, names);
                if let Expr::ObjectLit(fields) = value {
                    add_members(name, fields, members);
                }
            }
            Stmt::FnDecl { name, body, .. } | Stmt::Export { name, body, .. } => {
                add(name, names);
                collect_declared_names(body, names, members);
            }
            Stmt::Import { names: imports, .. } => {
                for name in imports {
                    add(name, names);
                }
            }
            Stmt::ImportModule { alias, .. } => add(alias, names),
            Stmt::If {
                then_block,
                else_if_blocks,
                else_block,
                ..
            } => {
                collect_declared_names(then_block, names, members);
                for (_, block) in else_if_blocks {
                    collect_declared_names(block, names, members);
                }
                if let Some(block) = else_block {
                    collect_declared_names(block, names, members);
                }
            }
            Stmt::For {
                var, var2, body, ..
            } => {
                add(var, names);
                if let Some(var2) = var2 {
                    add(var2, names);
                }
                collect_declared_names(body, names, members);
            }
            Stmt::Try {
                try_block,
                catch_block,
                finally_block,
                ..
            } => {
                collect_declared_names(try_block, names, members);
                if let Some((var, block)) = catch_block {
                    if let Some(n) = var {
                        add(n, names);
                    }
                    collect_declared_names(block, names, members);
                }
                if let Some(block) = finally_block {
                    collect_declared_names(block, names, members);
                }
            }
            Stmt::Match { arms, .. } => {
                for arm in arms {
                    collect_declared_names(&arm.body, names, members);
                }
            }
            _ => {}
        }
    }
}
