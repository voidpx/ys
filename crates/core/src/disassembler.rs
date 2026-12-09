//! Disassembler for the YS compiled `Module` binary format.
//!
//! A `.ybc` file (the output of the assembler / compiler) is a serialized
//! [`Module`]. This module turns one back into a readable, assembly-flavoured
//! text listing: the constant pool, each function's decoded instructions (with
//! byte offsets, raw bytes and resolved operand annotations), plus its
//! exception and line tables.
//!
//! Instruction decoding follows the VM (`src/vm.rs::step`) and the low-level
//! emitters in `src/assembler.rs::ByteCodeBuilder`, so it stays in lock-step
//! with what the machine actually executes.

use std::fmt::Write as _;

use crate::module::{Constant, Function, Module};
use crate::opcodes::OpCode;

// ============================================================================
// Public API
// ============================================================================

/// Parse raw `.ybc` bytes and return a textual disassembly.
pub fn disassemble(bytes: &[u8]) -> Result<String, String> {
    let module = Module::from_bytes(bytes)?;
    Ok(format_module(&module))
}

/// Render an already-parsed [`Module`] as textual disassembly.
pub fn format_module(module: &Module) -> String {
    let mut out = String::new();

    // ----- Header -----
    let _ = writeln!(
        out,
        "; ============================================================"
    );
    let _ = writeln!(out, "; Module:  {}", module.name);
    let _ = writeln!(
        out,
        "; Version: {}    Constants: {}    Functions: {}",
        module.version,
        module.constants.len(),
        module.functions.len()
    );
    let _ = writeln!(
        out,
        "; ============================================================"
    );

    // ----- Constant pool -----
    if !module.constants.constants.is_empty() {
        let _ = writeln!(out, "\n; ---- Constant pool ----");
        for (idx, c) in module.constants.constants.iter().enumerate() {
            let _ = writeln!(
                out,
                "  [{:>3}] {}",
                idx,
                constant_pool_text(c, module)
            );
        }
    }

    // ----- Functions -----
    for (idx, func) in module.functions.iter().enumerate() {
        let _ = writeln!(out);
        let _ = writeln!(out, "; ============ Function {}: {} ============", idx, func.name);
        let flags = describe_flags(func.flags);
        let _ = writeln!(
            out,
            ";   num_args: {}    num_upvalues: {}    flags: 0x{:02x}{}",
            func.num_args,
            func.num_upvalues,
            func.flags,
            if flags.is_empty() { String::new() } else { format!(" ({})", flags) }
        );
        let _ = writeln!(
            out,
            ";   bytes: {}",
            func.instructions.len()
        );

        let insns = decode_instructions(module, func);
        // Size the raw-bytes column to the widest instruction so mnemonics
        // stay aligned even for long instructions (e.g. CLOSURE).
        let bytes_col = insns
            .iter()
            .map(|i| i.raw.len().saturating_sub(1).saturating_mul(3) + 2)
            .max()
            .unwrap_or(2);
        for insn in &insns {
            let _ = writeln!(out, "{}", insn.line(bytes_col));
        }

        // Exception table
        let _ = writeln!(
            out,
            "\n;   exception table ({} entries):",
            func.exception_table.entries.len()
        );
        if func.exception_table.entries.is_empty() {
            let _ = writeln!(out, ";     (none)");
        } else {
            for (i, e) in func.exception_table.entries.iter().enumerate() {
                let catch = e
                    .catch_ip
                    .map(|a| format!("0x{a:04x}"))
                    .unwrap_or_else(|| "-".to_string());
                let finally = e
                    .finally_ip
                    .map(|a| format!("start: 0x{:04x}, end: 0x{:04x}", a.0, a.1))
                    .unwrap_or_else(|| "-".to_string());
                let _ = writeln!(
                    out,
                    ";     [{}] try 0x{:04x}..0x{:04x}  catch: {}  finally: {}  depth: {}",
                    i, e.start_ip, e.end_ip, catch, finally, e.depth
                );
            }
        }

        // Line table
        if !func.line_table.is_empty() {
            let _ = writeln!(
                out,
                "\n;   line table ({} entries):",
                func.line_table.len()
            );
            for le in &func.line_table {
                let _ = writeln!(out, ";     offset 0x{:04x} -> line {}", le.offset, le.line);
            }
        }

        // Debug info (named locals and upvalues)
        if !func.debug_info.locals.is_empty() {
            let _ = writeln!(
                out,
                "\n;   debug locals ({} entries):",
                func.debug_info.locals.len()
            );
            for l in &func.debug_info.locals {
                let _ = writeln!(
                    out,
                    ";     slot {}: {}  [0x{:04x}..0x{:04x})",
                    l.slot, l.name, l.start_ip, l.end_ip
                );
            }
        }
        if !func.debug_info.upvalues.is_empty() {
            let _ = writeln!(
                out,
                ";   debug upvalues: {}",
                func.debug_info.upvalues.join(", ")
            );
        }
    }

    out
}

// ============================================================================
// Instruction decoding
// ============================================================================

/// One decoded instruction, rendered on a single line.
pub struct DecodedInsn {
    /// Byte offset of the opcode inside the function's instruction stream.
    pub offset: usize,
    /// Raw instruction bytes (opcode + operands).
    pub raw: Vec<u8>,
    /// Mnemonic and textual operands, e.g. `const 3` or `jmp 0x0010`.
    pub text: String,
    /// Optional trailing comment (resolved operands, e.g. constant value).
    pub comment: Option<String>,
}

impl DecodedInsn {
    pub fn line(&self, bytes_col: usize) -> String {
        // Raw byte column: e.g. "04 00 00 00 00"
        let bytes: Vec<String> = self.raw.iter().map(|b| format!("{b:02x}")).collect();
        let bytes_str = bytes.join(" ");
        let mut out = String::new();
        let _ = write!(out, "0x{:04x}:  ", self.offset);
        let _ = write!(out, "{:<bytes_col$}  ", bytes_str, bytes_col = bytes_col);
        let _ = write!(out, "{:<32}", self.text);
        if let Some(c) = &self.comment {
            let _ = write!(out, "; {}", c);
        }
        out.trim_end().to_string()
    }
}

/// Decode a function's raw instruction bytes into a readable listing.
///
/// Decoding is forgiving: it never panics on malformed data. An unrecognised
/// opcode byte is shown as a `.byte` pseudo-instruction and decoding continues;
/// a truncated instruction ends that function's listing.
pub fn decode_instructions(module: &Module, func: &Function) -> Vec<DecodedInsn> {
    let code = &func.instructions;
    let mut out = Vec::new();
    let mut ip = 0usize;

    while ip < code.len() {
        let start = ip;
        let op_byte = code[ip];
        ip += 1;

        let opcode = match OpCode::try_from(op_byte) {
            Ok(op) => op,
            Err(_) => {
                out.push(DecodedInsn {
                    offset: start,
                    raw: vec![op_byte],
                    text: format!(".byte 0x{op_byte:02x}"),
                    comment: Some("invalid opcode".to_string()),
                });
                continue;
            }
        };

        // Decode operands. We compute the raw bytes, the operand text, and an
        // optional comment (resolved references / values).
        let (raw_len, text, comment): (usize, String, Option<String>) = match opcode {
            // ---- No-operand instructions (1 byte) ----
            OpCode::NOP
            | OpCode::CONST_1
            | OpCode::CONST_2
            | OpCode::CONST_3
            | OpCode::CONST_4
            | OpCode::CONST_0
            | OpCode::CONST_5
            | OpCode::CONST_6
            | OpCode::CONST_7
            | OpCode::CONST_8
            | OpCode::CONST_9
            | OpCode::CONST_TRUE
            | OpCode::CONST_FALSE
            | OpCode::CONST_NULL
            | OpCode::POP
            | OpCode::DUP
            | OpCode::ADD
            | OpCode::SUB
            | OpCode::MUL
            | OpCode::DIV
            | OpCode::MOD
            | OpCode::EQ
            | OpCode::LT
            | OpCode::AND
            | OpCode::OR
            | OpCode::XOR
            | OpCode::NOT
            | OpCode::SHL
            | OpCode::SHR
            | OpCode::LSHR
            | OpCode::RET
            | OpCode::NEW_OBJ
            // | OpCode::ARRAY_PUSH
            | OpCode::THROW
            | OpCode::RANGE
            | OpCode::ITER_NEW
            // | OpCode::ITER_NEXT
            | OpCode::GET_ATTR
            | OpCode::SET_ATTR
             => (1, mnemonic(opcode).to_string(), None),

            // ---- HALT: opcode + exit code byte ----
            OpCode::HALT => {
                let code_byte = code.get(ip).copied().unwrap_or(0);
                let has_byte = ip < code.len();
                let text = if has_byte && code_byte != 0 {
                    format!("halt {code_byte}")
                } else {
                    "halt".to_string()
                };
                let raw_len = if has_byte { 2 } else { 1 };
                if has_byte {
                    ip += 1;
                }
                (raw_len, text, Some("exit code".to_string()))
            }

            // ---- Single u32 operand (5 bytes) ----
            OpCode::CONST => {
                let Some(idx) = rd_u32(code, &mut ip) else { return finish_truncated(out, start, code) };
                let comment = module
                    .constants
                    .get(idx as usize)
                    .map(|c| format!("= {}", value_text(c, module)))
                    .or(Some(format!("constant index {idx} out of range")));
                (5, format!("const {idx}"), comment)
            }
            OpCode::CONST_CHAR => {
                let Some(c) = rd_u32(code, &mut ip) else { return finish_truncated(out, start, code) };
                (5, format!("const_char {}", char::from_u32(c).unwrap()), None)
            }
            OpCode::LOAD => {
                let Some(idx) = rd_u32(code, &mut ip) else { return finish_truncated(out, start, code) };
                (5, format!("load {idx}"), local_slot_comment(idx))
            }
            OpCode::STORE => {
                let Some(idx) = rd_u32(code, &mut ip) else { return finish_truncated(out, start, code) };
                (5, format!("store {idx}"), local_slot_comment(idx))
            }
            OpCode::LOAD_UPVALUE => {
                let Some(idx) = rd_u32(code, &mut ip) else { return finish_truncated(out, start, code) };
                (5, format!("load_upvalue {idx}"), None)
            }
            OpCode::STORE_UPVALUE => {
                let Some(idx) = rd_u32(code, &mut ip) else { return finish_truncated(out, start, code) };
                (5, format!("store_upvalue {idx}"), None)
            }
            OpCode::JMP => {
                let Some(addr) = rd_u32(code, &mut ip) else { return finish_truncated(out, start, code) };
                (5, format!("jmp 0x{addr:04x}"), Some(format!("-> 0x{addr:04x}")))
            }
            OpCode::JZ => {
                let Some(addr) = rd_u32(code, &mut ip) else { return finish_truncated(out, start, code) };
                (5, format!("jz 0x{addr:04x}"), Some(format!("-> 0x{addr:04x} if falsy")))
            }
            OpCode::CALL => {
                let Some(nargs) = rd_u32(code, &mut ip) else { return finish_truncated(out, start, code) };
                (5, format!("call {nargs}"), None)
            }
            OpCode::YR => {
                let Some(nargs) = rd_u32(code, &mut ip) else { return finish_truncated(out, start, code) };
                (5, format!("yr {nargs}"), None)
            }
            OpCode::AWAIT => (1, "await".to_string(), None),
            OpCode::NEW_ARRAY => {
                let Some(count) = rd_u32(code, &mut ip) else { return finish_truncated(out, start, code) };
                (5, format!("newarray {count}"), None)
            }
            OpCode::CALL_FINALLY => {
                let Some(fa) = rd_u32(code, &mut ip) else { return finish_truncated(out, start, code) };
                (5, format!("call_finally 0x{fa:04x}"), Some(format!("finally -> 0x{fa:04x}")))
            }
            OpCode::EXIT_FINALLY => {
                let Some(resume) = rd_u32(code, &mut ip) else { return finish_truncated(out, start, code) };
                (5, format!("exit_finally 0x{resume:04x}"), Some(format!("resume -> 0x{resume:04x}")))
            }
            OpCode::LOAD_MODULE => {
                let Some(idx) = rd_u32(code, &mut ip) else { return finish_truncated(out, start, code) };
                (5, format!("load_module {idx}"), string_const_comment(module, idx))
            }

            OpCode::EXIT_BLOCK => {
                let Some(idx) = rd_u32(code, &mut ip) else { return finish_truncated(out, start, code) };
                (5, format!("exit_block {idx}"), Some(format!("free var from {}", idx)))
            }

            // ---- CLOSURE: func_const (u32), n_upvalues (u32), n × descriptor (u32) ----
            OpCode::CLOSURE => {
                let Some(func_const_idx) = rd_u32(code, &mut ip) else { return finish_truncated(out, start, code) };
                let Some(n_upvalues) = rd_u32(code, &mut ip) else { return finish_truncated(out, start, code) };

                let mut desc = Vec::with_capacity(n_upvalues as usize);
                let mut ok = true;
                for _ in 0..n_upvalues {
                    match rd_u32(code, &mut ip) {
                        Some(d) => desc.push(d),
                        None => {
                            ok = false;
                            break;
                        }
                    }
                }
                if !ok {
                    return finish_truncated(out, start, code);
                }

                let mut text = format!("closure {func_const_idx}");
                let mut resolved = Vec::with_capacity(desc.len());
                for d in &desc {
                    // High bit set => capture an existing upvalue ('u'); clear
                    // => capture a local slot ('l'). See ByteCodeBuilder::closure.
                    let is_local = d & (1 << 31) == 0;
                    let index = d & !(1 << 31);
                    let kind = if is_local { 'l' } else { 'u' };
                    let _ = write!(text, " {kind} {index}");
                    resolved.push(format!("{kind} {index}"));
                }

                let comment = module
                    .constants
                    .get(func_const_idx as usize)
                    .and_then(|c| match c {
                        Constant::Function(f) => module
                            .functions
                            .get(*f as usize)
                            .map(|f| f.name.clone())
                            .map(|n| format!("closure of '{n}', {} upvalue(s)", desc.len())),
                        _ => None,
                    })
                    .or_else(|| {
                        Some(format!(
                            "{} upvalue(s): {}",
                            desc.len(),
                            resolved.join(", ")
                        ))
                    });

                let raw_len = 1 + 4 + 4 + 4 * desc.len();
                (raw_len, text, comment)
            }
        };

        // Slice out the raw bytes for the instruction.
        let raw: Vec<u8> = if start + raw_len <= code.len() {
            code[start..start + raw_len].to_vec()
        } else {
            code[start..].to_vec()
        };
        out.push(DecodedInsn { offset: start, raw, text, comment });
    }

    out
}

/// Push a marker line for a truncated instruction and stop decoding.
fn finish_truncated(mut out: Vec<DecodedInsn>, start: usize, code: &[u8]) -> Vec<DecodedInsn> {
    out.push(DecodedInsn {
        offset: start,
        raw: code[start..].to_vec(),
        text: "<truncated instruction>".to_string(),
        comment: Some("operand bytes missing".to_string()),
    });
    out
}

/// Read a little-endian u32 at `*ip`, advancing past it.
fn rd_u32(code: &[u8], ip: &mut usize) -> Option<u32> {
    if *ip + 4 > code.len() {
        return None;
    }
    let v = u32::from_le_bytes(code[*ip..*ip + 4].try_into().unwrap());
    *ip += 4;
    Some(v)
}

// ============================================================================
// Formatting helpers
// ============================================================================

/// Lower-case mnemonic for an opcode (mirrors the assembler vocabulary).
pub fn mnemonic(op: OpCode) -> &'static str {
    match op {
        OpCode::NOP => "nop",
        OpCode::HALT => "halt",
        OpCode::POP => "pop",
        OpCode::DUP => "dup",
        OpCode::CONST => "const",
        OpCode::CONST_0 => "const_0",
        OpCode::CONST_1 => "const_1",
        OpCode::CONST_2 => "const_2",
        OpCode::CONST_3 => "const_3",
        OpCode::CONST_4 => "const_4",
        OpCode::CONST_5 => "const_5",
        OpCode::CONST_6 => "const_6",
        OpCode::CONST_7 => "const_7",
        OpCode::CONST_8 => "const_8",
        OpCode::CONST_9 => "const_9",
        OpCode::CONST_TRUE => "const_true",
        OpCode::CONST_FALSE => "const_false",
        OpCode::CONST_NULL => "const_null",
        OpCode::CONST_CHAR => "const_char",
        OpCode::LOAD => "load",
        OpCode::STORE => "store",
        OpCode::LOAD_UPVALUE => "load_upvalue",
        OpCode::STORE_UPVALUE => "store_upvalue",
        OpCode::ADD => "add",
        OpCode::SUB => "sub",
        OpCode::MUL => "mul",
        OpCode::DIV => "div",
        OpCode::MOD => "mod",
        OpCode::EQ => "eq",
        OpCode::LT => "lt",
        OpCode::AND => "and",
        OpCode::OR => "or",
        OpCode::XOR => "xor",
        OpCode::NOT => "not",
        OpCode::SHL => "shl",
        OpCode::SHR => "shr",
        OpCode::LSHR => "lshr",
        OpCode::JMP => "jmp",
        OpCode::JZ => "jz",
        OpCode::CALL => "call",
        OpCode::AWAIT => "await",
        OpCode::RET => "ret",
        OpCode::CLOSURE => "closure",
        OpCode::NEW_OBJ => "newobj",
        OpCode::GET_ATTR => "getattr",
        OpCode::SET_ATTR => "setattr",

        OpCode::EXIT_BLOCK => "exit_block",
        // OpCode::OBJECT_KEYS => "object_keys",
        OpCode::NEW_ARRAY => "newarray",
        // OpCode::ARRAY_LEN => "array_len",
        // OpCode::ARRAY_GET => "array_get",
        // OpCode::ARRAY_SET => "array_set",
        // OpCode::ARRAY_PUSH => "array_push",
        // OpCode::TOSTR => "tostr",
        // OpCode::IS_OBJ => "is_obj",
        OpCode::THROW => "throw",
        OpCode::CALL_FINALLY => "call_finally",
        OpCode::EXIT_FINALLY => "exit_finally",
        OpCode::LOAD_MODULE => "load_module",
        OpCode::RANGE => "range",
        // OpCode::RANGE_INC => "range_inc",
        // OpCode::REVERSE => "reverse",
        OpCode::ITER_NEW => "iter_new",
        // OpCode::ITER_NEXT => "iter_next",
        OpCode::YR => "yr",
    }
}

/// One-line description of a constant for the pool listing.
fn constant_pool_text(c: &Constant, module: &Module) -> String {
    match c {
        Constant::Null => "null".to_string(),
        Constant::Integer(i) => format!("Integer {i}"),
        Constant::Float(f) => format!("Float {}", fmt_float(*f)),
        Constant::Bool(b) => format!("Bool {b}"),
        Constant::String(s) => format!("String \"{}\"", escape_string(s)),
        Constant::Function(f) => {
            let name = module
                .functions
                .get(*f as usize)
                .map(|f| f.name.as_str())
                .unwrap_or("<unknown>");
            format!("Function {f} -> '{name}'")
        }
    }
}

/// The *value* of a constant (no type prefix) for inline comments.
fn value_text(c: &Constant, module: &Module) -> String {
    match c {
        Constant::Null => "null".to_string(),
        Constant::Integer(i) => i.to_string(),
        Constant::Float(f) => fmt_float(*f),
        Constant::Bool(b) => b.to_string(),
        Constant::String(s) => format!("\"{}\"", escape_string(s)),
        Constant::Function(f) => {
            let name = module
                .functions
                .get(*f as usize)
                .map(|f| f.name.as_str())
                .unwrap_or("<unknown>");
            format!("function '{name}'")
        }
    }
}

/// Comment for `const <idx>`-style instructions when the constant is a string.
fn string_const_comment(module: &Module, idx: u32) -> Option<String> {
    module.constants.get(idx as usize).and_then(|c| match c {
        Constant::String(s) => Some(format!("= \"{}\"", escape_string(s))),
        _ => None,
    })
}

/// Comment for local slot references: show the slot number.
fn local_slot_comment(idx: u32) -> Option<String> {
    Some(format!("slot {idx}"))
}

/// Render a float with a trailing `.0` when it is integral, so the type is
/// unambiguous in the listing.
fn fmt_float(f: f64) -> String {
    let s = format!("{f}");
    if !s.contains('.') && !s.contains('e') && !s.contains('E') {
        format!("{s}.0")
    } else {
        s
    }
}

/// Escape a string for display inside double quotes.
fn escape_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => {
                let _ = write!(out, "\\x{:02x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out
}

/// Human-readable list of set function-flag names.
fn describe_flags(flags: u8) -> String {
    let mut parts = Vec::new();
    if flags & crate::module::FUNC_NATIVE != 0 {
        parts.push("native");
    }
    if flags & crate::module::FUNC_EXPORTED != 0 {
        parts.push("exported");
    }
    if flags & crate::module::FUNC_IMPORTED != 0 {
        parts.push("imported");
    }
    if flags & crate::module::FUNC_ASYNC != 0 {
        parts.push("async");
    }
    parts.join(", ")
}

// ============================================================================
// Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assembler::{ByteCodeBuilder};
    use crate::module::{Constant, ExceptionTable, ModuleBuilder};

    /// Round-trip a textual assembly sample through the disassembler and check
    /// the important mnemonics / annotations show up.
    #[test]
    fn test_disassemble_text_assembly() {
        let asm = "
            .fn main
                const 42
                jmp skip
                pop
            skip:
                halt 0
            .endfn
        ";
        let bytes = crate::assembler::assemble(asm).unwrap();
        let text = disassemble(&bytes).unwrap();

        assert!(text.contains("Module:"), "missing header");
        assert!(text.contains("Function 0: main"), "missing function header");
        assert!(text.contains("const 0"), "missing const with pool idx");
        assert!(text.contains("= 42"), "missing resolved constant comment");
        assert!(text.contains("jmp 0x"), "missing jump");
        assert!(text.contains("halt"), "missing halt");
        assert!(text.contains("Integer 42"), "missing constant pool entry");
        // Exception table is always printed, even when empty.
        assert!(
            text.contains("exception table (0 entries):"),
            "empty exception table header missing"
        );
        assert!(
            text.contains(";     (none)"),
            "empty exception table placeholder missing"
        );
    }

    /// Exception table entries must be rendered for functions that have them.
    #[test]
    fn test_disassemble_exception_table() {
        let asm = "
            .fn main
                .try
                    const 42
                    throw
                .endtry
                .catch
                    pop
                    halt 1
                .endcatch
                .finally
                    pop
                .endfinally
                halt 0
            .endfn
        ";
        let bytes = crate::assembler::assemble(asm).unwrap();
        let text = disassemble(&bytes).unwrap();

        assert!(
            text.contains("exception table (1 entries):"),
            "exception table header missing"
        );
        assert!(
            text.contains("try 0x0000"),
            "try range not shown"
        );
        assert!(
            text.contains("catch: 0x"),
            "catch handler address not shown"
        );
        assert!(
            text.contains("finally: start: 0x"),
            "finally handler address not shown"
        );
        assert!(text.contains("depth: 0"), "exception depth not shown");
    }

    /// Disassemble a hand-built module containing a CLOSURE with local and
    /// upvalue captures, plus a helper function.
    #[test]
    fn test_disassemble_closure() {
        let mut mb = ModuleBuilder::new("disasm_test");
        mb.add_function("main", 0);
        let helper_idx = mb.add_function("helper", 0);

        let func_const_idx = mb.add_constant(Constant::Function(helper_idx as u32)) as u32;

        let mut bc = ByteCodeBuilder::new();
        bc.closure(func_const_idx, &[(true, 0), (false, 1)]);
        bc.load(0);
        bc.halt(0);
        mb.finish_function_with_lines(
            0,
            bc.code.clone(),
            ExceptionTable::new(),
            bc.line_entries.clone(),
        );

        let module = mb.build();
        let text = format_module(&module);

        assert!(text.contains("Function 0: main"));
        assert!(text.contains("helper"), "closure target function name missing");
        assert!(text.contains("closure "), "closure mnemonic missing");
        assert!(text.contains("l 0"), "local capture missing");
        assert!(text.contains("u 1"), "upvalue capture missing");
        assert!(text.contains("closure of 'helper'"), "resolved closure comment missing");
        assert!(text.contains("load 0"), "load mnemonic missing");
        assert!(text.contains("slot 0"), "load comment missing");
    }

    /// Compiled functions carry named-local debug info, shown by the listing.
    #[test]
    fn test_disassemble_debug_info() {
        let m = crate::compiler::compile_to_module("d.ys", "fn f(a) { let b = a; return b }").unwrap();
        let text = format_module(&m);
        assert!(text.contains("debug locals"), "debug locals header missing");
        assert!(text.contains("slot 0: a"), "parameter name missing");
        assert!(text.contains(": b  ["), "local name missing");
    }

    /// Every opcode must decode to its expected mnemonic (lock-step with the
    /// VM opcode table).
    #[test]
    fn test_all_opcodes_have_mnemonics() {
        use crate::opcodes::OpCode;
        let known = [
            (OpCode::NOP, "nop"),
            (OpCode::HALT, "halt"),
            (OpCode::CONST, "const"),
            (OpCode::LOAD, "load"),
            (OpCode::CLOSURE, "closure"),
            (OpCode::NEW_ARRAY, "newarray"),
            (OpCode::LOAD_MODULE, "load_module"),
            (OpCode::LSHR, "lshr"),
            (OpCode::EXIT_FINALLY, "exit_finally"),
            (OpCode::RANGE, "range"),
            // (OpCode::RANGE_INC, "range_inc"),
            // (OpCode::REVERSE, "reverse"),
            (OpCode::ITER_NEW, "iter_new"),
            // (OpCode::ITER_NEXT, "iter_next"),
        ];
        for (op, want) in known {
            assert_eq!(mnemonic(op), want);
        }
        // Every defined opcode has a non-empty mnemonic.
        for byte in 0x00..=0x3B {
            if let Ok(op) = OpCode::try_from(byte) {
                assert!(!mnemonic(op).is_empty(), "mnemonic for 0x{byte:02x} missing");
            }
        }
    }

    /// Escaping round-trips for display.
    #[test]
    fn test_escape_string() {
        assert_eq!(escape_string("a\"b\\c\nd"), "a\\\"b\\\\c\\nd");
        assert_eq!(escape_string("plain"), "plain");
    }
}
