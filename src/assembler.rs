use std::collections::HashMap;

use crate::module::{Constant, ExceptionEntry, ExceptionTable, Function, LineEntry, Module};
use crate::opcodes::OpCode;

/// XXX: not working properly for now

// ============================================================================
// Public ByteCode Builder API
// ============================================================================

/// Low-level bytecode emitter. Writes raw instructions into a `Vec<u8>`.
#[derive(Debug, Clone)]
pub struct ByteCodeBuilder {
    pub code: Vec<u8>,
    /// Maps bytecode offsets to source line numbers (1-based).
    pub line_entries: Vec<LineEntry>,
    /// Current source line; set before emitting instructions.
    current_line: u32,
    /// The most recently emitted opcode (operands don't update this).
    last_op: Option<OpCode>,
}

impl ByteCodeBuilder {
    pub fn new() -> Self {
        ByteCodeBuilder {
            code: Vec::new(),
            line_entries: Vec::new(),
            current_line: 0,
            last_op: None,
        }
    }

    pub fn len(&self) -> usize {
        self.code.len()
    }

    /// The most recently emitted opcode, if any.
    ///
    /// Operands (and the extra `HALT` exit-code byte) do not change this, so it
    /// can be used to test whether a body ends in `RET`/`HALT`.
    pub fn last_opcode(&self) -> Option<OpCode> {
        self.last_op
    }

    /// Set the source line for subsequent instructions.
    pub fn mark_line(&mut self, line: u32) {
        if line != self.current_line {
            self.current_line = line;
            self.line_entries.push(LineEntry {
                offset: self.code.len() as u32,
                line,
            });
        }
    }

    // ---- helpers ----

    fn emit_op_code(&mut self, b: u8) {
        self.last_op = OpCode::try_from(b).ok();
        self.code.push(b);
    }

    fn emit_u32(&mut self, v: u32) {
        self.code.extend_from_slice(&v.to_le_bytes());
    }

    // ---- opcodes ----

    pub fn nop(&mut self) { self.emit_op_code(OpCode::NOP as u8); }
    pub fn pop(&mut self) { self.emit_op_code(OpCode::POP as u8); }
    pub fn add(&mut self)  { self.emit_op_code(OpCode::ADD as u8); }
    pub fn sub(&mut self)  { self.emit_op_code(OpCode::SUB as u8); }
    pub fn mul(&mut self)  { self.emit_op_code(OpCode::MUL as u8); }
    pub fn div(&mut self)  { self.emit_op_code(OpCode::DIV as u8); }
    pub fn modulo(&mut self) { self.emit_op_code(OpCode::MOD as u8); }
    pub fn eq(&mut self)   { self.emit_op_code(OpCode::EQ as u8); }
    pub fn lt(&mut self)   { self.emit_op_code(OpCode::LT as u8); }
    pub fn ret(&mut self)  { self.emit_op_code(OpCode::RET as u8); }
    pub fn dup(&mut self)  { self.emit_op_code(OpCode::DUP as u8); }
    pub fn new_obj(&mut self)   { self.emit_op_code(OpCode::NEW_OBJ as u8); }
    pub fn get_attr(&mut self)  { self.emit_op_code(OpCode::GET_ATTR as u8); }
    pub fn set_attr(&mut self)  { self.emit_op_code(OpCode::SET_ATTR as u8); }
    pub fn bit_and(&mut self)   { self.emit_op_code(OpCode::AND as u8); }
    pub fn bit_or(&mut self)    { self.emit_op_code(OpCode::OR as u8); }
    pub fn bit_xor(&mut self)   { self.emit_op_code(OpCode::XOR as u8); }
    pub fn bit_not(&mut self)   { self.emit_op_code(OpCode::NOT as u8); }
    pub fn shl(&mut self)       { self.emit_op_code(OpCode::SHL as u8); }
    pub fn shr(&mut self)       { self.emit_op_code(OpCode::SHR as u8); }
    pub fn lshr(&mut self)      { self.emit_op_code(OpCode::LSHR as u8); }
    pub fn throw(&mut self)     { self.emit_op_code(OpCode::THROW as u8); }
    // pub fn yield_(&mut self)    { self.emit_u8(OpCode::YIELD as u8); }
    // pub fn async_call(&mut self, nargs: u32) { self.emit_u8(OpCode::ASYNC_CALL as u8); self.emit_u32(nargs); }
    // pub fn await_(&mut self)   { self.emit_u8(OpCode::AWAIT as u8); }

    pub fn halt(&mut self, code: u8) {
        self.emit_op_code(OpCode::HALT as u8);
        // Push the exit-code operand directly so it doesn't clobber `last_op`.
        self.code.push(code);
    }

    pub fn load(&mut self, index: u32) {
        self.emit_op_code(OpCode::LOAD as u8);
        self.emit_u32(index);
    }

    pub fn store(&mut self, index: u32) {
        self.emit_op_code(OpCode::STORE as u8);
        self.emit_u32(index);
    }

    pub fn load_upvalue(&mut self, index: u32) {
        self.emit_op_code(OpCode::LOAD_UPVALUE as u8);
        self.emit_u32(index);
    }

    pub fn store_upvalue(&mut self, index: u32) {
        self.emit_op_code(OpCode::STORE_UPVALUE as u8);
        self.emit_u32(index);
    }

    pub fn jz(&mut self, offset: u32) {
        self.emit_op_code(OpCode::JZ as u8);
        self.emit_u32(offset);
    }

    pub fn jmp(&mut self, offset: u32) {
        self.emit_op_code(OpCode::JMP as u8);
        self.emit_u32(offset);
    }

    /// The `const` opcode takes a constant-pool index (u32).
    pub fn const_idx(&mut self, pool_idx: u32) {
        self.emit_op_code(OpCode::CONST as u8);
        self.emit_u32(pool_idx);
    }

    /// Emit a dedicated small-integer push for `0..=9` (`const_0`..`const_9`).
    ///
    /// Panics if `n > 9`; callers must use `const_idx` for other values.
    pub fn const_small_int(&mut self, n: u8) {
        let op = match n {
            0 => OpCode::CONST_0,
            1 => OpCode::CONST_1,
            2 => OpCode::CONST_2,
            3 => OpCode::CONST_3,
            4 => OpCode::CONST_4,
            5 => OpCode::CONST_5,
            6 => OpCode::CONST_6,
            7 => OpCode::CONST_7,
            8 => OpCode::CONST_8,
            9 => OpCode::CONST_9,
            _ => panic!("const_small_int expects 0..=9, got {}", n),
        };
        self.emit_op_code(op as u8);
    }

    /// Emit `const_true` (1 byte).
    pub fn const_true(&mut self) { self.emit_op_code(OpCode::CONST_TRUE as u8); }

    /// Emit `const_false` (1 byte).
    pub fn const_false(&mut self) { self.emit_op_code(OpCode::CONST_FALSE as u8); }

    // call or async call, e.g. yr
    pub fn call(&mut self, num_args: u32, yr: bool) {
        self.emit_op_code(if yr {OpCode::YR} else {OpCode::CALL} as u8);
        self.emit_u32(num_args);
    }

    pub fn await_yr(&mut self) {
        self.emit_op_code(OpCode::AWAIT as u8);
    }

    /// Emit CLOSURE: func_pool_idx, num_upvalues, then (is_local | (index << 1)) pairs.
    /// `descriptors`: each is `(is_local: bool, index: u32)`.
    pub fn closure(&mut self, func_pool_idx: u32, descriptors: &[(bool, u32)]) {
        self.emit_op_code(OpCode::CLOSURE as u8);
        self.emit_u32(func_pool_idx);
        self.emit_u32(descriptors.len() as u32);
        for &(is_local, idx) in descriptors {
            let encoded: u32 = if is_local { idx } else { idx | (1 << 31) };
            self.emit_u32(encoded);
        }
    }

    /// Emit EXIT_FINALLY <resume_addr>
    pub fn exit_finally(&mut self, resume_addr: u32) {
        self.emit_op_code(OpCode::EXIT_FINALLY as u8);
        self.emit_u32(resume_addr);
    }

    /// Emit NEW_ARRAY <num_elements> — pops N values and creates an array.
    pub fn new_array(&mut self, num_elems: u32) {
        self.emit_op_code(OpCode::NEW_ARRAY as u8);
        self.emit_u32(num_elems);
    }

    /// Emit LOAD_MODULE <module_name_const_idx> — loads a module and pushes
    /// a closure for its main function onto the stack.
    pub fn load_module(&mut self, module_name_idx: u32) {
        self.emit_op_code(OpCode::LOAD_MODULE as u8);
        self.emit_u32(module_name_idx);
    }

    pub fn array_len(&mut self) {
        self.emit_op_code(OpCode::ARRAY_LEN as u8);
    }

    pub fn array_get(&mut self) {
        self.emit_op_code(OpCode::ARRAY_GET as u8);
    }
    pub fn array_push(&mut self) {
        self.emit_op_code(OpCode::ARRAY_PUSH as u8);
    }
    pub fn array_set(&mut self) {
        self.emit_op_code(OpCode::ARRAY_SET as u8);
    }
    pub fn tostr(&mut self) {
        self.emit_op_code(OpCode::TOSTR as u8);
    }
    pub fn is_obj(&mut self) {
        self.emit_op_code(OpCode::IS_OBJ as u8);
    }

    pub fn object_keys(&mut self) {
        self.emit_op_code(OpCode::OBJECT_KEYS as u8);
    }

    /// Emit RANGE (exclusive `a .. b`) — pops end then start, pushes a RangeRef.
    pub fn range(&mut self) { self.emit_op_code(OpCode::RANGE as u8); }

    /// Emit RANGE_INC (inclusive `a ..= b`) — pops end then start, pushes a RangeRef.
    pub fn range_inc(&mut self) { self.emit_op_code(OpCode::RANGE_INC as u8); }

    /// Emit REVERSE — pops a range/array, pushes its reversed copy.
    pub fn reverse(&mut self) { self.emit_op_code(OpCode::REVERSE as u8); }

    /// Emit ITER_NEW — pops an iterable, pushes a fresh iterator over it.
    pub fn iter_new(&mut self) { self.emit_op_code(OpCode::ITER_NEW as u8); }

    /// Emit ITER_NEXT — pops an iterator, pushes next value + Bool(true),
    /// or just Bool(false) when exhausted.
    pub fn iter_next(&mut self) { self.emit_op_code(OpCode::ITER_NEXT as u8); }
}




#[derive(Debug, Clone)]
enum Statement {
    Instruction {
        name: String,
        args: Vec<String>,
        line_num: usize,
    },
    Label {
        name: String,
        line_num: usize,
    },
    Directive {
        name: String,
        args: Vec<String>,
        line_num: usize,
    },
}


pub const TRY:&str = ".try";
pub const END_TRY:&str = ".endtry";
pub const CATCH:&str = ".catch";
pub const END_CATCH:&str = ".endcatch";
pub const FINALLY:&str = ".finally";
pub const END_FINALLY:&str = ".endfinally";

pub fn assemble(source: &str) -> Result<Vec<u8>, String> {
    let module = assemble_to_module(source)?;
    Ok(module.to_bytes())
}

pub fn assemble_to_module(source: &str) -> Result<Module, String> {
    let mut statements = Vec::new();

    // Pass 1: Tokenize lines into instructions, labels, and directives
    for (line_idx, line) in source.lines().enumerate() {
        let line_num = line_idx + 1;

        // Strip comments (; or #)
        let cleaned = match (line.find(';'), line.find('#')) {
            (Some(i1), Some(i2)) => &line[..std::cmp::min(i1, i2)],
            (Some(i1), None) => &line[..i1],
            (None, Some(i2)) => &line[..i2],
            (None, None) => line,
        };

        let cleaned = cleaned.trim();
        if cleaned.is_empty() {
            continue;
        }

        if cleaned.starts_with('.') {
            let args = tokenize_line(cleaned, line_num)?;
            if !args.is_empty() {
                statements.push(Statement::Directive {
                    name: args[0].to_lowercase(),
                    args: args[1..].to_vec(),
                    line_num,
                });
            }
        } else if cleaned.ends_with(':') {
            let label_name = cleaned[..cleaned.len() - 1].trim().to_string();
            if label_name.is_empty() {
                return Err(format!("Empty label name on line {}", line_num));
            }
            statements.push(Statement::Label {
                name: label_name,
                line_num,
            });
        } else {
            let args = tokenize_line(cleaned, line_num)?;
            if args.is_empty() {
                continue;
            }
            let name = args[0].to_lowercase();
            let inst_args = args[1..].to_vec();

            statements.push(Statement::Instruction {
                name,
                args: inst_args,
                line_num,
            });
        }
    }

    // Split into functions by .fn/.endfn directives
    let (functions, entry_name) = split_functions(&statements)?;

    // Build module + function name -> index map
    let mut module = Module::new("main".to_string(), 1);
    let mut func_name_to_idx = HashMap::new();

    // Order: entry function first
    let mut ordered: Vec<String> = functions.iter().map(|(n, _, _)| n.clone()).collect();
    if let Some(pos) = ordered.iter().position(|n| *n == entry_name) {
        ordered.swap(0, pos);
    }

    // Build a map from function name -> declared upvalue count
    let mut upvalue_counts: HashMap<String, u32> = HashMap::new();
    for (name, uv, _) in &functions {
        upvalue_counts.insert(name.clone(), *uv);
    }

    // Detect extra function names referenced by `closure` / `call` instructions
    let mut closure_fn_names: Vec<String> = Vec::new();
    for (_, _, stmts) in &functions {
        for stmt in stmts {
            if let Statement::Instruction { name, args, .. } = stmt {
                if name == "closure" && !args.is_empty() {
                    let t = args[0].clone();
                    if !ordered.contains(&t) && !closure_fn_names.contains(&t) {
                        closure_fn_names.push(t);
                    }
                } else if (name == "call" || name == "yr") && args.len() >= 2 {
                    let t = args[0].clone();
                    if !ordered.contains(&t) && !closure_fn_names.contains(&t) {
                        closure_fn_names.push(t);
                    }
                }
            }
        }
    }
    for name in &closure_fn_names {
        if !ordered.contains(name) {
            ordered.push(name.clone());
            upvalue_counts.entry(name.clone()).or_insert(0);
        }
    }

    for name in &ordered {
        let idx = module.functions.len();
        func_name_to_idx.insert(name.clone(), idx);
        let uv = upvalue_counts.get(name).copied().unwrap_or(0);
        module.functions.push(Function::new(
            name.clone(), 0, uv, vec![], ExceptionTable::new(),
        ));
    }

    // Assemble each function
    for name in &ordered {
        let stmts = functions
            .iter()
            .find(|(n, _, _)| n == name)
            .map(|(_, _, s)| s.clone())
            .unwrap_or_default();
        let (instructions, exception_table) =
            assemble_function(&stmts, &func_name_to_idx, &mut module)?;
        let idx = func_name_to_idx[name];
        module.functions[idx].instructions = instructions;
        module.functions[idx].exception_table = exception_table;
    }

    Ok(module)
}

// ---- Function splitting by .fn / .endfn ----

fn split_functions(
    statements: &[Statement],
) -> Result<(Vec<(String, u32, Vec<Statement>)>, String), String> {
    let mut funcs: Vec<(String, u32, Vec<Statement>)> = Vec::new();
    let mut current: Option<(String, u32)> = None;
    let mut current_stmts: Vec<Statement> = Vec::new();

    for stmt in statements {
        if let Statement::Directive { name, args, line_num } = stmt {
            match name.as_str() {
                ".fn" => {
                    if current.is_some() {
                        return Err(format!(
                            ".fn nested inside a function; missing .endfn before line {}",
                            line_num
                        ));
                    }
                    let fn_name = args.first().ok_or_else(|| {
                        format!(".fn requires a function name on line {}", line_num)
                    })?.clone();
                    let num_upvalues: u32 = if let Some(arg) = args.get(1) {
                        arg.parse::<u32>().map_err(|_| {
                            format!(
                                "Invalid upvalue count '{}' in .fn directive on line {}",
                                arg, line_num
                            )
                        })?
                    } else {
                        0
                    };
                    current = Some((fn_name, num_upvalues));
                    current_stmts = Vec::new();
                }
                ".endfn" => {
                    let (name, upvals) = current.take().ok_or_else(|| {
                        format!(".endfn without matching .fn on line {}", line_num)
                    })?;
                    funcs.push((name, upvals, std::mem::take(&mut current_stmts)));
                }
                _ => {
                    if current.is_some() {
                        current_stmts.push(stmt.clone());
                    }
                }
            }
        } else if current.is_some() {
            current_stmts.push(stmt.clone());
        }
    }

    if current.is_some() {
        return Err(".fn without matching .endfn".to_string());
    }

    if funcs.is_empty() {
        // Fallback: every statement goes into a single "main" function
        return Ok((vec![("main".to_string(), 0, statements.to_vec())], "main".to_string()));
    }

    let entry = if funcs.iter().any(|(n, _, _)| n == "main") {
        "main".to_string()
    } else if funcs.iter().any(|(n, _, _)| n == "__main") {
        "__main".to_string()
    } else {
        funcs[0].0.clone()
    };

    Ok((funcs, entry))
}

// ---- Tree data structures for try / catch / finally ----

#[derive(Debug, Clone)]
enum BodyItem {
    Stmt(Statement),
    Try(Box<TryNode>),
}

#[derive(Debug, Clone)]
struct TryNode {
    id: usize,
    try_body: Vec<BodyItem>,
    catch_body: Option<Vec<BodyItem>>,
    finally_body: Option<Vec<BodyItem>>,
}

/// Offsets and metadata for one try block, filled during offset pass.
#[derive(Debug, Clone, Default)]
struct TryLayout {
    depth: u32,
    start_ip: u32,
    end_ip: u32,
    catch_ip: Option<u32>,
    finally_ip: Option<u32>,
    after_block: u32,
}

// ---- Emit-item list (per function) ----

enum Emit {
    Inst { name: String, args: Vec<String>, line_num: usize },
    Label { name: String, line_num: usize },
    TryStart { id: usize },
    TryEnd { id: usize },
    CatchStart { id: usize },
    FinallyStart { id: usize },
    FinallyEnd { id: usize },
    JumpFinally { id: usize },
    JumpAfter { id: usize },
    AfterBlock { id: usize },
}

// ---- Per-function assembler ----

fn assemble_function(
    stmts: &[Statement],
    func_name_to_idx: &HashMap<String, usize>,
    module: &mut Module,
) -> Result<(Vec<u8>, ExceptionTable), String> {
    // 1. Parse statements into a try-node tree
    let mut nodes: Vec<TryNode> = Vec::new();
    let mut idx = 0;
    let body = parse_body(stmts, &mut idx, &mut nodes)?;

    // 2. Linearize tree into a flat emit list
    let mut emit = Vec::new();
    let mut layouts: Vec<TryLayout> = vec![TryLayout::default(); nodes.len()];
    linearize(&body, &mut emit, &nodes, &mut layouts, 0)?;

    // 3. Offset pass
    let mut labels = HashMap::new();
    let mut offset: u32 = 0;
    for item in &emit {
        match item {
            Emit::Label { name, line_num } => {
                if labels.contains_key(name) {
                    return Err(format!(
                        "Duplicate local label '{}' on line {}", name, line_num
                    ));
                }
                labels.insert(name.clone(), offset);
            }
            Emit::Inst { name, args, line_num } => {
                offset += get_instruction_size(name, args, *line_num)?;
            }
            Emit::TryStart { id } => layouts[*id].start_ip = offset,
            Emit::TryEnd { id } => layouts[*id].end_ip = offset,
            Emit::CatchStart { id } => layouts[*id].catch_ip = Some(offset),
            Emit::FinallyStart { id } => layouts[*id].finally_ip = Some(offset),
            Emit::FinallyEnd { .. } => offset += 5, // EXIT_FINALLY <u32 resume>
            Emit::JumpFinally { .. } | Emit::JumpAfter { .. } => offset += 5, // jmp <u32>
            Emit::AfterBlock { id } => layouts[*id].after_block = offset,
        }
    }

    // 4. Exception table
    let mut exception_table = ExceptionTable::new();
    for (_id, layout) in layouts.iter().enumerate() {
        exception_table.add(ExceptionEntry {
            start_ip: layout.start_ip,
            end_ip: layout.end_ip,
            catch_ip: layout.catch_ip,
            finally_ip: layout.finally_ip,
            depth: layout.depth,
        });
    }

    // 5. Emit bytes
    let mut instructions = Vec::new();
    for item in &emit {
        match item {
            Emit::Inst { name, args, line_num } => {
                assemble_instruction(
                    name, args, *line_num,
                    &mut instructions, &labels, func_name_to_idx, module,
                )?;
            }
            Emit::Label { .. } => {}
            Emit::JumpFinally { id } => {
                let target = layouts[*id].finally_ip.expect("finally must exist");
                instructions.push(OpCode::JMP as u8);
                instructions.extend_from_slice(&target.to_le_bytes());
            }
            Emit::JumpAfter { id } => {
                instructions.push(OpCode::JMP as u8);
                instructions.extend_from_slice(&layouts[*id].after_block.to_le_bytes());
            }
            Emit::FinallyEnd { id } => {
                let resume = layouts[*id].after_block;
                instructions.push(OpCode::EXIT_FINALLY as u8);
                instructions.extend_from_slice(&resume.to_le_bytes());
            }
            _ => {}
        }
    }

    Ok((instructions, exception_table))
}

// ---- Tree parse ----

fn parse_body(
    stmts: &[Statement],
    idx: &mut usize,
    nodes: &mut Vec<TryNode>,
) -> Result<Vec<BodyItem>, String> {
    let mut items = Vec::new();
    while *idx < stmts.len() {
        let stmt = &stmts[*idx];
        match stmt {
            Statement::Directive { name, line_num, .. } => match name.as_str() {
                ".try" => {
                    *idx += 1;
                    let try_body = parse_body(stmts, idx, nodes)?;
                    expect_directive(stmts, idx, END_TRY, *line_num)?;
                    let mut catch_body = None;
                    if peek_directive(stmts, *idx, CATCH) {
                        *idx += 1;
                        let cb = parse_body(stmts, idx, nodes)?;
                        expect_directive(stmts, idx, END_CATCH, *line_num)?;
                        catch_body = Some(cb);
                    }
                    let mut finally_body = None;
                    if peek_directive(stmts, *idx, FINALLY) {
                        *idx += 1;
                        let fb = parse_body(stmts, idx, nodes)?;
                        expect_directive(stmts, idx, END_FINALLY, *line_num)?;
                        finally_body = Some(fb);
                    }
                    let id = nodes.len();
                    nodes.push(TryNode { id, try_body, catch_body, finally_body });
                    items.push(BodyItem::Try(Box::new(nodes[id].clone())));
                }
                ".endtry" | ".endcatch" | ".endfinally" | ".endfn" => {
                    return Ok(items);
                }
                ".catch" | ".finally" => {
                    return Err(format!(
                        "Unexpected '{}' without matching '{}' on line {}",
                        name, TRY, line_num
                    ));
                }
                _ => {
                    items.push(BodyItem::Stmt(stmt.clone()));
                    *idx += 1;
                }
            },
            Statement::Instruction { .. } | Statement::Label { .. } => {
                items.push(BodyItem::Stmt(stmt.clone()));
                *idx += 1;
            }
        }
    }
    Ok(items)
}

fn peek_directive(stmts: &[Statement], idx: usize, name: &str) -> bool {
    matches!(stmts.get(idx), Some(Statement::Directive { name: n, .. }) if n == name)
}

fn expect_directive(
    stmts: &[Statement],
    idx: &mut usize,
    name: &str,
    _open_line: usize,
) -> Result<(), String> {
    let stmt = stmts.get(*idx);
    match stmt {
        Some(Statement::Directive { name: n, line_num, .. }) if n == name => {
            *idx += 1;
            Ok(())
        }
        _ => Err(format!(
            "Expected '{}', got {}",
            name,
            match stmt {
                Some(Statement::Directive { name: n, line_num, .. }) =>
                    format!("'{}' on line {}", n, line_num),
                Some(_) => "non-directive".to_string(),
                None => "end of input".to_string(),
            }
        )),
    }
}

// ---- Linearize tree into emit list ----

fn linearize(
    items: &[BodyItem],
    emit: &mut Vec<Emit>,
    _nodes: &[TryNode],
    layouts: &mut [TryLayout],
    depth: u32,
) -> Result<(), String> {
    for item in items {
        match item {
            BodyItem::Stmt(Statement::Instruction { name, args, line_num }) => {
                emit.push(Emit::Inst {
                    name: name.clone(),
                    args: args.clone(),
                    line_num: *line_num,
                });
            }
            BodyItem::Stmt(Statement::Label { name, line_num }) => {
                emit.push(Emit::Label { name: name.clone(), line_num: *line_num });
            }
            BodyItem::Stmt(Statement::Directive { .. }) => {
                // Other directives are consumed by the parser; ignore stray ones.
            }
            BodyItem::Try(node) => {
                let id = node.id;
                layouts[id].depth = depth;
                emit.push(Emit::TryStart { id });
                linearize(&node.try_body, emit, _nodes, layouts, depth + 1)?;
                emit.push(Emit::TryEnd { id });
                // jmp at end of try body: normal path enters finally or skips catch
                if node.finally_body.is_some() {
                    emit.push(Emit::JumpFinally { id });
                } else if node.catch_body.is_some() {
                    emit.push(Emit::JumpAfter { id });
                }
                if let Some(ref catch_body) = node.catch_body {
                    emit.push(Emit::CatchStart { id });
                    linearize(catch_body, emit, _nodes, layouts, depth + 1)?;
                    if node.finally_body.is_some() {
                        emit.push(Emit::JumpFinally { id });
                    }
                }
                if let Some(ref finally_body) = node.finally_body {
                    emit.push(Emit::FinallyStart { id });
                    linearize(finally_body, emit, _nodes, layouts, depth + 1)?;
                    emit.push(Emit::FinallyEnd { id }); // EXIT_FINALLY <resume>
                }
                emit.push(Emit::AfterBlock { id });
            }
        }
    }
    Ok(())
}

fn get_instruction_size(name: &str, args: &[String], line_num: usize) -> Result<u32, String> {
    let size = match name {
        "nop" | "pop" | "add" | "sub" | "mul" | "div" | "eq" | "lt" | "ret" | "dup" |
        "newobj" | "getattr" | "setattr" | "and" | "or" | "xor" | "not" | "shl" | "shr" | "lshr" | "throw" |
        "range" | "range_inc" | "reverse" | "iter_new" | "iter_next" | "await" => {
            if !args.is_empty() {
                return Err(format!("'{}' expects no arguments, got {} on line {}", name, args.len(), line_num));
            }
            1
        }
        "const_0" | "const_1" | "const_2" | "const_3" | "const_4" | "const_5" | "const_6"
        | "const_7" | "const_8" | "const_9" | "const_true" | "const_false" => {
            if !args.is_empty() {
                return Err(format!("'{}' expects no arguments, got {} on line {}", name, args.len(), line_num));
            }
            1
        }
        "load_upvalue" | "store_upvalue" | "load" | "store" | "jz" | "jmp" => {
            if args.len() != 1 {
                return Err(format!("'{}' expects 1 argument, got {} on line {}", name, args.len(), line_num));
            }
            5
        }
        "halt" => {
            if args.len() > 1 {
                return Err(format!("'halt' expects at most 1 argument, got {} on line {}", args.len(), line_num));
            }
            2
        }
        "const" => {
            if args.len() != 1 {
                return Err(format!("'const' expects 1 argument, got {} on line {}", args.len(), line_num));
            }
            5
        }
        "call" | "yr" => {
            if args.len() == 1 {
                5
            } else if args.len() == 2 {
                10
            } else {
                return Err(format!("'{}' expects 1 or 2 arguments, got {} on line {}", name, args.len(), line_num));
            }
        }
        "closure" => {
            if args.is_empty() {
                return Err(format!("'closure' expects at least 1 argument, got 0 on line {}", line_num));
            }
            // Remaining args must be (kind, index) pairs, e.g. "l 0" or "u 1"
            if (args.len() - 1) % 2 != 0 {
                return Err(format!(
                    "'closure' expects upvalue (kind, index) pairs, got malformed args on line {}",
                    line_num
                ));
            }
            let n_upvalues = (args.len() - 1) / 2;
            for i in 0..n_upvalues {
                let kind = &args[1 + 2 * i];
                if kind != "l" && kind != "u" {
                    return Err(format!(
                        "'closure' upvalue kind must be 'l' or 'u', got '{}' on line {}",
                        kind, line_num
                    ));
                }
                args[2 + 2 * i]
                    .parse::<u32>()
                    .map_err(|_| {
                        format!(
                            "'closure' invalid upvalue index '{}' on line {}",
                            args[2 + 2 * i],
                            line_num
                        )
                    })?;
            }
            1 + 4 + 4 + 4 * n_upvalues as u32
        }
        _ => return Err(format!("Unknown instruction '{}' on line {}", name, line_num)),
    };
    Ok(size)
}

fn assemble_instruction(
    name: &str,
    args: &[String],
    line_num: usize,
    bytecode: &mut Vec<u8>,
    local_labels: &HashMap<String, u32>,
    func_name_to_idx: &HashMap<String, usize>,
    module: &mut Module,
) -> Result<(), String> {
    match name {
        "nop" => bytecode.push(OpCode::NOP as u8),
        "pop" => bytecode.push(OpCode::POP as u8),
        "add" => bytecode.push(OpCode::ADD as u8),
        "sub" => bytecode.push(OpCode::SUB as u8),
        "mul" => bytecode.push(OpCode::MUL as u8),
        "div" => bytecode.push(OpCode::DIV as u8),
        "eq" => bytecode.push(OpCode::EQ as u8),
        "lt" => bytecode.push(OpCode::LT as u8),
        "ret" => bytecode.push(OpCode::RET as u8),
        "dup" => bytecode.push(OpCode::DUP as u8),
        "newobj" => bytecode.push(OpCode::NEW_OBJ as u8),
        "getattr" => bytecode.push(OpCode::GET_ATTR as u8),
        "setattr" => bytecode.push(OpCode::SET_ATTR as u8),
        "and" => bytecode.push(OpCode::AND as u8),
        "or" => bytecode.push(OpCode::OR as u8),
        "xor" => bytecode.push(OpCode::XOR as u8),
        "not" => bytecode.push(OpCode::NOT as u8),
        "shl" => bytecode.push(OpCode::SHL as u8),
        "shr" => bytecode.push(OpCode::SHR as u8),
        "lshr" => bytecode.push(OpCode::LSHR as u8),
        "throw" => bytecode.push(OpCode::THROW as u8),
        // "yield" => bytecode.push(OpCode::YIELD as u8),
        "range" => bytecode.push(OpCode::RANGE as u8),
        "range_inc" => bytecode.push(OpCode::RANGE_INC as u8),
        "reverse" => bytecode.push(OpCode::REVERSE as u8),
        "iter_new" => bytecode.push(OpCode::ITER_NEW as u8),
        "iter_next" => bytecode.push(OpCode::ITER_NEXT as u8),
        "const_0" => bytecode.push(OpCode::CONST_0 as u8),
        "const_1" => bytecode.push(OpCode::CONST_1 as u8),
        "const_2" => bytecode.push(OpCode::CONST_2 as u8),
        "const_3" => bytecode.push(OpCode::CONST_3 as u8),
        "const_4" => bytecode.push(OpCode::CONST_4 as u8),
        "const_5" => bytecode.push(OpCode::CONST_5 as u8),
        "const_6" => bytecode.push(OpCode::CONST_6 as u8),
        "const_7" => bytecode.push(OpCode::CONST_7 as u8),
        "const_8" => bytecode.push(OpCode::CONST_8 as u8),
        "const_9" => bytecode.push(OpCode::CONST_9 as u8),
        "const_true" => bytecode.push(OpCode::CONST_TRUE as u8),
        "const_false" => bytecode.push(OpCode::CONST_FALSE as u8),
        "halt" => {
            bytecode.push(OpCode::HALT as u8);
            if args.is_empty() {
                bytecode.push(0);
            } else {
                let code = args[0].parse::<u8>()
                    .map_err(|e| format!("Failed to parse exit code '{}' on line {}: {}", args[0], line_num, e))?;
                bytecode.push(code);
            }
        }
        "load" | "store" => {
            bytecode.push(if name == "load" { OpCode::LOAD as u8 } else { OpCode::STORE as u8 });
            let idx = args[0].parse::<u32>()
                .map_err(|e| format!("Failed to parse index '{}' on line {}: {}", args[0], line_num, e))?;
            bytecode.extend_from_slice(&idx.to_le_bytes());
        }
        "load_upvalue" | "store_upvalue" => {
            bytecode.push(if name == "load_upvalue" { OpCode::LOAD_UPVALUE as u8 } else { OpCode::STORE_UPVALUE as u8 });
            let idx = args[0].parse::<u32>()
                .map_err(|e| format!("Failed to parse index '{}' on line {}: {}", args[0], line_num, e))?;
            bytecode.extend_from_slice(&idx.to_le_bytes());
        }
        "const" => {
            let arg = &args[0];
            let constant = if arg == "null" {
                Constant::Null
            } else if arg.starts_with('"') && arg.ends_with('"') {
                let s = parse_string_literal(arg)?;
                Constant::String(s)
            } else if arg.starts_with('\'') && arg.ends_with('\'') {
                let ch = parse_char_literal(arg)?;
                Constant::Integer(ch as i64)
            } else if arg.contains('.') {
                let f = arg.parse::<f64>()
                    .map_err(|e| format!("Failed to parse float '{}' on line {}: {}", arg, line_num, e))?;
                Constant::Float(f)
            } else if let Ok(i) = parse_int(arg) {
                Constant::Integer(i)
            } else if let Some(&fn_idx) = func_name_to_idx.get(arg) {
                Constant::Function(fn_idx as u32)
            } else {
                return Err(format!("Invalid const argument '{}' on line {}", arg, line_num));
            };

            let const_idx = module.add_constant(constant) as u32;
            bytecode.push(OpCode::CONST as u8);
            bytecode.extend_from_slice(&const_idx.to_le_bytes());
        }
        "jz" | "jmp" => {
            bytecode.push(if name == "jz" { OpCode::JZ as u8 } else { OpCode::JMP as u8 });
            let target_name = &args[0];
            let offset = local_labels.get(target_name)
                .cloned()
                .or_else(|| func_name_to_idx.get(target_name).map(|&idx| idx as u32))
                .ok_or_else(|| format!("Undefined label '{}' on line {}", target_name, line_num))?;
            bytecode.extend_from_slice(&offset.to_le_bytes());
        }
        "await" => bytecode.push(OpCode::AWAIT as u8),
        "call" | "yr" => {
            let op = if name == "yr" { OpCode::YR } else { OpCode::CALL };
            if args.len() == 1 {
                let num_args = args[0].parse::<u32>()
                    .map_err(|e| format!("Failed to parse num_args '{}' on line {}: {}", args[0], line_num, e))?;
                bytecode.push(op as u8);
                bytecode.extend_from_slice(&num_args.to_le_bytes());
            } else if args.len() == 2 {
                let func_name = &args[0];
                let num_args = args[1].parse::<u32>()
                    .map_err(|e| format!("Failed to parse num_args '{}' on line {}: {}", args[1], line_num, e))?;
                let &fn_idx = func_name_to_idx.get(func_name)
                    .ok_or_else(|| format!("Undefined function '{}' on line {}", func_name, line_num))?;

                let const_idx = module.add_constant(Constant::Function(fn_idx as u32)) as u32;
                bytecode.push(OpCode::CONST as u8);
                bytecode.extend_from_slice(&const_idx.to_le_bytes());

                bytecode.push(op as u8);
                bytecode.extend_from_slice(&num_args.to_le_bytes());
            }
        }
        "closure" => {
            let func_name = &args[0];
            let &fn_idx = func_name_to_idx.get(func_name)
                .ok_or_else(|| format!("Undefined function '{}' on line {}", func_name, line_num))?;

            let func_const_idx = module.add_constant(Constant::Function(fn_idx as u32)) as u32;
            let num_upvalues = ((args.len() - 1) / 2) as u32;

            bytecode.push(OpCode::CLOSURE as u8);
            bytecode.extend_from_slice(&func_const_idx.to_le_bytes());
            bytecode.extend_from_slice(&num_upvalues.to_le_bytes());

            for i in 0..(num_upvalues as usize) {
                let is_local_arg = &args[1 + 2 * i];
                let index_arg = &args[2 + 2 * i];
                let is_local = is_local_arg.eq("l");
                let mut index = index_arg.parse::<u32>()
                    .map_err(|e| format!("Failed to parse index '{}' on line {}: {}", index_arg, line_num, e))?;
                if !is_local {
                    index |= 1 << 31;
                }
                bytecode.extend_from_slice(&index.to_le_bytes());
            }
        }
        _ => unreachable!(),
    }
    Ok(())
}

fn tokenize_line(s: &str, line_num: usize) -> Result<Vec<String>, String> {
    let mut tokens = Vec::new();
    let mut chars = s.chars().peekable();

    while let Some(&c) = chars.peek() {
        if c.is_whitespace() {
            chars.next();
        } else if c == '"' {
            let mut str_tok = String::new();
            str_tok.push(chars.next().unwrap());
            let mut closed = false;
            while let Some(sc) = chars.next() {
                str_tok.push(sc);
                if sc == '\\' {
                    if let Some(esc) = chars.next() {
                        str_tok.push(esc);
                    }
                } else if sc == '"' {
                    closed = true;
                    break;
                }
            }
            if !closed {
                return Err(format!("Unterminated string literal on line {}", line_num));
            }
            tokens.push(str_tok);
        } else if c == '\'' {
            let mut char_tok = String::new();
            char_tok.push(chars.next().unwrap());
            let mut closed = false;
            while let Some(sc) = chars.next() {
                char_tok.push(sc);
                if sc == '\\' {
                    if let Some(esc) = chars.next() {
                        char_tok.push(esc);
                    }
                } else if sc == '\'' {
                    closed = true;
                    break;
                }
            }
            if !closed {
                return Err(format!("Unterminated char literal on line {}", line_num));
            }
            tokens.push(char_tok);
        } else {
            let mut tok = String::new();
            while let Some(&rc) = chars.peek() {
                if rc.is_whitespace() {
                    break;
                }
                tok.push(chars.next().unwrap());
            }
            tokens.push(tok);
        }
    }

    Ok(tokens)
}

fn parse_string_literal(s: &str) -> Result<String, String> {
    if !s.starts_with('"') || !s.ends_with('"') || s.len() < 2 {
        return Err("String literal must be enclosed in double quotes".to_string());
    }
    let content = &s[1..s.len() - 1];
    let mut chars = content.chars().peekable();
    let mut result = String::new();

    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n') => result.push('\n'),
                Some('r') => result.push('\r'),
                Some('t') => result.push('\t'),
                Some('\\') => result.push('\\'),
                Some('\'') => result.push('\''),
                Some('"') => result.push('"'),
                Some(other) => return Err(format!("Unknown escape sequence \\{}", other)),
                None => return Err("Dangling escape sequence".to_string()),
            }
        } else {
            result.push(c);
        }
    }
    Ok(result)
}

fn parse_char_literal(s: &str) -> Result<char, String> {
    if !s.starts_with('\'') || !s.ends_with('\'') || s.len() < 3 {
        return Err("Char literal must be enclosed in single quotes".to_string());
    }
    let content = &s[1..s.len() - 1];
    let mut chars = content.chars();
    let first = chars.next().ok_or_else(|| "Empty char literal".to_string())?;

    if first == '\\' {
        let esc = chars.next().ok_or_else(|| "Dangling escape sequence in char".to_string())?;
        let res = match esc {
            'n' => '\n',
            'r' => '\r',
            't' => '\t',
            '\\' => '\\',
            '\'' => '\'',
            '"' => '"',
            other => return Err(format!("Unknown escape sequence \\{}", other)),
        };
        if chars.next().is_some() {
            return Err("Char literal contains multiple characters".to_string());
        }
        Ok(res)
    } else {
        if chars.next().is_some() {
            return Err("Char literal contains multiple characters".to_string());
        }
        Ok(first)
    }
}

fn parse_int(s: &str) -> Result<i64, String> {
    if s.starts_with("0x") || s.starts_with("0X") {
        u64::from_str_radix(&s[2..], 16)
            .map(|val| val as i64)
            .map_err(|e| e.to_string())
    } else {
        s.parse::<i64>().map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_assemble_simple() {
        let asm = "
            nop
            pop
            halt
        ";
        let bc = assemble(asm).unwrap();
        let module = Module::from_bytes(&bc).unwrap();
        assert_eq!(module.functions.len(), 1);
        let insts = &module.functions[0].instructions;
        let expected = vec![0x00, 0x02, 0x01, 0x00];
        assert_eq!(insts, &expected);
    }

    #[test]
    fn test_assemble_try_catch_labels() {
        let asm = "
            .fn main
                .try
                    const \"Error message\"
                    throw
                .endtry
                .catch
                    store 0
                    halt 1
                .endcatch
                halt 0
            .endfn
        ";
        let bc = assemble(asm).unwrap();
        let module = Module::from_bytes(&bc).unwrap();
        let func = &module.functions[0];
        assert_eq!(func.exception_table.entries.len(), 1);
        let entry = &func.exception_table.entries[0];
        assert_eq!(entry.depth, 0);
        assert!(entry.catch_ip.is_some(), "should have catch_ip");
        assert!(entry.finally_ip.is_none());
    }

    #[test]
    fn test_assemble_constants() {
        let asm = "
            const null
            const 42
            const 3.14
            const \"hello\"
            const 'A'
            const 0x1F
            halt
        ";
        let bc = assemble(asm).unwrap();
        let module = Module::from_bytes(&bc).unwrap();

        let expected = vec![
            Constant::Null,
            Constant::Integer(42),
            Constant::Float(3.14),
            Constant::String("hello".to_string()),
            Constant::Integer(65), // 'A'
            Constant::Integer(31), // 0x1F
        ];
        assert_eq!(module.constants.constants, expected);
        assert_eq!(module.functions[0].instructions.len(), 6 * 5 + 2);
    }

    #[test]
    fn test_assemble_compact_constants() {
        let asm = "
            const_0
            const_1
            const_2
            const_3
            const_4
            const_5
            const_6
            const_7
            const_8
            const_9
            const_true
            const_false
            halt 0
        ";
        let bc = assemble(asm).unwrap();
        let module = Module::from_bytes(&bc).unwrap();

        let expected: Vec<u8> = vec![
            OpCode::CONST_0 as u8,
            OpCode::CONST_1 as u8,
            OpCode::CONST_2 as u8,
            OpCode::CONST_3 as u8,
            OpCode::CONST_4 as u8,
            OpCode::CONST_5 as u8,
            OpCode::CONST_6 as u8,
            OpCode::CONST_7 as u8,
            OpCode::CONST_8 as u8,
            OpCode::CONST_9 as u8,
            OpCode::CONST_TRUE as u8,
            OpCode::CONST_FALSE as u8,
            OpCode::HALT as u8,
            0x00,
        ];
        assert_eq!(module.functions[0].instructions, expected);

        // The inline forms need no constant-pool entries.
        assert!(module.constants.constants.is_empty());
    }

    #[test]
    fn test_assemble_compact_constants_reject_args() {
        assert!(assemble("const_5 1\nhalt 0").is_err());
        assert!(assemble("const_true 1\nhalt 0").is_err());
    }

    #[test]
    fn test_assemble_compact_const_label_offsets() {
        // A label placed after single-byte consts must resolve correctly, i.e.
        // the sizing pass must treat const_* as 1 byte.
        let asm = "
            const_0
            const_1
            const_2
            jz end
            const_3
        end:
            halt 0
        ";
        let bc = assemble(asm).unwrap();
        let module = Module::from_bytes(&bc).unwrap();
        let insts = &module.functions[0].instructions;

        // const_0..const_2 = 3 bytes; `jz` is opcode + u32, so the target
        // operand lives at indices 4..8 and should point past `const_3` (offset 9).
        assert_eq!(insts[3], OpCode::JZ as u8);
        let target = u32::from_le_bytes([insts[4], insts[5], insts[6], insts[7]]);
        assert_eq!(target, 9);
        assert_eq!(insts[8], OpCode::CONST_3 as u8);
    }

    #[test]
    fn test_exception_table_directives() {
        // try + catch
        let asm = "
            .fn main
                .try
                    nop
                .endtry
                .catch
                    halt
                .endcatch
                halt
            .endfn
        ";
        let bc = assemble(asm).unwrap();
        let module = Module::from_bytes(&bc).unwrap();
        let func = &module.functions[0];
        assert_eq!(func.exception_table.entries.len(), 1);
        let e = &func.exception_table.entries[0];
        assert!(e.catch_ip.is_some());
        assert!(e.finally_ip.is_none());
        assert_eq!(e.depth, 0);

        // try + finally
        let asm = "
            .fn main
                .try
                    nop
                .endtry
                .finally
                    nop
                .endfinally
                halt
            .endfn
        ";
        let bc = assemble(asm).unwrap();
        let module = Module::from_bytes(&bc).unwrap();
        let func = &module.functions[0];
        assert_eq!(func.exception_table.entries.len(), 1);
        let e = &func.exception_table.entries[0];
        assert!(e.catch_ip.is_none());
        assert!(e.finally_ip.is_some());

        // try + catch + finally
        let asm = "
            .fn main
                .try
                    nop
                .endtry
                .catch
                    nop
                .endcatch
                .finally
                    nop
                .endfinally
                halt
            .endfn
        ";
        let bc = assemble(asm).unwrap();
        let module = Module::from_bytes(&bc).unwrap();
        let func = &module.functions[0];
        assert_eq!(func.exception_table.entries.len(), 1);
        let e = &func.exception_table.entries[0];
        assert!(e.catch_ip.is_some());
        assert!(e.finally_ip.is_some());
        assert_eq!(e.depth, 0);
    }

    #[test]
    fn test_nested_try_directives() {
        // Nested try blocks: inner finally, outer catch
        let asm = "
            .fn main
                .try
                    .try
                        const \"nested\"
                        throw
                    .endtry
                    .finally
                        nop
                    .endfinally
                .endtry
                .catch
                    halt
                .endcatch
                halt
            .endfn
        ";
        let bc = assemble(asm).unwrap();
        let module = Module::from_bytes(&bc).unwrap();
        let func = &module.functions[0];
        assert_eq!(func.exception_table.entries.len(), 2);
        // inner entry has deeper depth
        let inner = func.exception_table.entries.iter().max_by_key(|e| e.depth).unwrap();
        assert_eq!(inner.depth, 1);
        assert!(inner.finally_ip.is_some());
        let outer = func.exception_table.entries.iter().min_by_key(|e| e.depth).unwrap();
        assert_eq!(outer.depth, 0);
        assert!(outer.catch_ip.is_some());
    }

    #[test]
    fn test_assemble_errors() {
        // Unknown instruction
        assert!(assemble("bogus\n").is_err());
        // `yield` was removed along with the async keyword
        assert!(assemble("yield\n").is_err());
        // Undefined label
        assert!(assemble("jmp nowhere\n").is_err());
        // Unexpected argument
        assert!(assemble("add 1\n").is_err());
        // Missing required argument
        assert!(assemble("load\n").is_err());
        // Unterminated string literal
        assert!(assemble("const \"abc\n").is_err());
        // Invalid constant
        assert!(assemble("const bogus\n").is_err());
        // Invalid exit code for halt
        assert!(assemble("halt notanumber\n").is_err());
        // Duplicate local label
        let dup = "
            dup_lab:
                nop
            dup_lab:
                nop
            halt
        ";
        assert!(assemble(dup).is_err());
        // Empty label name
        assert!(assemble(":\n").is_err());
        // call with too many args
        assert!(assemble("call a 1 2\n").is_err());
        // closure with missing upvalue index
        assert!(assemble("closure inner l\n").is_err());
    }

    #[test]
    fn test_assemble_yr_and_await() {
        let asm = "
        .fn __init__@0
            yr worker 0
            await
            const 42
            eq
            jz fail
            const_1
            ret
        fail:
            const_0
            ret
        .endfn
        .fn worker
            const 42
            ret
        .endfn
        ";
        let bc = assemble(asm).unwrap();

        // `yr`/`await` must round-trip through the disassembler vocabulary.
        let text = crate::disassembler::disassemble(&bc).unwrap();
        assert!(text.contains("yr 0"), "disassembly missing `yr`:\n{}", text);
        assert!(text.contains("await"), "disassembly missing `await`:\n{}", text);
        // AWAIT is a 1-byte instruction: the `const 42` after it must still decode.
        assert!(text.contains("; = 42"), "`await` mis-sized, disassembly misaligned:\n{}", text);

        // The routine returns 42, so the awaited value equals 42 -> exit code 1.
        let vm = crate::vm::YsVM::new(crate::vm::YsVMConfig::new(false));
        assert_eq!(vm.try_run_bc(&bc).unwrap(), 1);
    }

    #[test]
    fn test_halt_exit_code_encoding() {
        let bc = assemble("halt 42\n").unwrap();
        let module = Module::from_bytes(&bc).unwrap();
        assert_eq!(module.functions[0].instructions, vec![0x01, 42]);

        let bc = assemble("halt\n").unwrap();
        let module = Module::from_bytes(&bc).unwrap();
        assert_eq!(module.functions[0].instructions, vec![0x01, 0]);
    }

    #[test]
    fn test_module_round_trip() {
        let asm = "
            .fn main
                const 1
                const 2
                add
                halt 3
            .endfn
            .fn _fn_double
                load 0
                load 0
                add
                ret
            .endfn
        ";
        let bc = assemble(asm).unwrap();
        let module = Module::from_bytes(&bc).unwrap();
        let reb = module.to_bytes();
        assert_eq!(bc, reb);

        let decoded = Module::from_bytes(&reb).unwrap();
        assert_eq!(decoded.name, "main");
        assert_eq!(decoded.functions.len(), 2);
        assert_eq!(decoded.functions[0].name, "main");
        assert_eq!(decoded.functions[1].name, "_fn_double");
        assert_eq!(decoded.constants.constants, module.constants.constants);
        assert_eq!(
            decoded.functions[0].instructions,
            module.functions[0].instructions
        );
    }

    #[test]
    fn test_fn_directive_with_upvalue_count() {
        let asm = "
            .fn counter 2
                ret
            .endfn
            .fn main
                halt
            .endfn
        ";
        let bc = assemble(asm).unwrap();
        let module = Module::from_bytes(&bc).unwrap();
        let counter = module.functions.iter().find(|f| f.name == "counter").unwrap();
        assert_eq!(counter.num_upvalues, 2);
    }

    #[test]
    fn test_fn_directive_bad_upvalue_count() {
        assert!(assemble(".fn foo abc\nhalt\n.endfn\n").is_err());
    }
}
