//! Library facade for the YS toolchain.
//!
//! The `ys` binary is a thin CLI over these modules; external tools (the
//! language server, editors, test harnesses) can depend on this crate to reuse
//! the lexer, parser, code generator, module format and VM.

pub mod assembler;
pub mod codegen;
pub mod compiler;
pub mod disassembler;
pub mod error;
pub mod event;
pub mod gc;
pub mod heap;
pub mod lexer;
pub mod mloader;
pub mod module;
pub mod native;
pub mod opcodes;
pub mod parser;
pub mod rt;
pub mod utility;
pub mod vm;
pub mod yr;
pub mod modules;
pub use modules::builtin;
pub use modules::os;
pub use modules::net;
pub use modules::json;
pub use modules::file;
pub use modules::sync;
pub use modules::time;
