//! Library facade for the YS toolchain.
//!
//! The `ys` binary is a thin CLI over these modules; external tools (the
//! language server, editors, test harnesses) can depend on this crate to reuse
//! the lexer, parser, code generator, module format and VM.

pub mod assembler;
pub mod bench;
pub mod builtin;
pub mod codegen;
pub mod dap;
pub mod compiler;
pub mod debugger;
pub mod disassembler;
pub mod error;
pub mod event;
pub mod file;
pub mod gc;
pub mod heap;
pub mod lexer;
pub mod mloader;
pub mod module;
pub mod native;
pub mod net;
pub mod opcodes;
pub mod os;
pub mod parser;
pub mod repl;
pub mod rt;
pub mod sync;
pub mod utility;
pub mod vm;
pub mod yr;
