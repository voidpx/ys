use std::{collections::HashMap, fmt::Debug, io::Read, ops::DerefMut, sync::Arc};

use crate::compiler::{compile, compile_to_module};
use crate::vm::YsErrorKind::{CompileError, RuntimeError};
use crate::vm::{Value, YsError, YsErrorKind, YsVM, cur_vm};
use crate::utility::Monitored;

pub enum CallResult {
    Return(Option<Value>),
    Yield
}

pub trait ModuleInterpreter: Debug + Sync + Send {
    fn call(&self, vm: Arc<YsVM>, module: &Module, func: &Function, args: &[Value]) -> Result<CallResult, YsError>;
}

pub trait ModuleLoader: Debug + Sync + Send {
    fn name(&self) -> &'static str;
    fn load_module(&self, bc: &mut dyn Read) -> Result<Module, YsError>;
    fn resolve(&self, path: &str) -> Result<Box<dyn Read>, YsError>;
    fn resolve_load(&self, path: &str) -> Result<Module, YsError> {
        let mut r = self.resolve(path)?;
        self.load_module(r.deref_mut())
    }
}

pub static YS_MLOADER: YsModuleLoader = YsModuleLoader {};

#[derive(Debug, Copy, Clone)]
pub struct YsModuleLoader;

impl ModuleLoader for YsModuleLoader {

    fn name(&self) -> &'static str {
        "YS"
    }

    fn load_module(&self, bc: &mut dyn Read) -> Result<Module, YsError> {
        let mut v: Vec<u8> = Vec::new();
        let r = bc.read_to_end(&mut v);
        if let Ok(_) = r {
            let module = if v.starts_with(b"YS") {
                let r = Module::from_bytes(&v);
                if let Ok(m) = r {
                    m
                } else {
                    return Err(YsError::with_kind_message(&cur_vm(), YsErrorKind::RuntimeError, "Not a valid Ys byte code module".to_string()));
                }
            } else {
                // YS source code, compile and load
                let mut src = String::new();
                let r = bc.read_to_string(&mut src);
                if let Err(e) = r {
                    return Err(YsError::with_kind_message(&cur_vm(), RuntimeError, e.to_string()));
                }
                
                let c = compile_to_module(&src);
                if let Err(e) = c {
                    return Err(YsError::with_kind_message(&cur_vm(), CompileError, e.to_string())); 
                }

                return Err(YsError::with_kind_message(&cur_vm(), YsErrorKind::RuntimeError, "Not a valid Ys byte code module".to_string()));
            };
            Ok(module)
        } else {
            let e = r.unwrap_err();
            Err(YsError::with_message(&cur_vm(), e.to_string()))
        }

    }

    fn resolve(&self, path: &str) -> Result<Box<dyn Read>, YsError> {
        let f = std::fs::File::open(path);
        if let Ok(r) = f {
            return Ok(Box::new(r));
        } else if let Err(e) = f {
            return Err(YsError::with_message(&cur_vm(), e.to_string()));
        } else {
            panic!("unreachable");
        }
    }
    
    fn resolve_load(&self, path: &str) -> Result<Module, YsError> {
        let mut r = self.resolve(path)?;
        self.load_module(r.deref_mut())
    }
}

#[derive(Debug)]
pub struct ModuleBuilder {
    pub module: Module,
    pub func_name_to_idx: HashMap<String, usize>,
}

impl ModuleBuilder {
    pub fn new(name: &str) -> Self {
        ModuleBuilder {
            module: Module::new(name.to_string(), 1),
            func_name_to_idx: HashMap::new(),
        }
    }

    /// Add a constant to the pool and return its index.
    pub fn add_constant(&mut self, c: Constant) -> usize {
        self.module.add_constant(c)
    }

    /// Reserve a new function slot and return its index.
    pub fn add_function(&mut self, name: &str, num_upvalues: u32) -> usize {
        let idx = self.module.add_function(Function::new(
            name.to_string(),
            0,
            num_upvalues,
            vec![],
            ExceptionTable::new(),
        ));
        self.func_name_to_idx.insert(name.to_string(), idx);
        idx
    }

    /// Get the function index for a name.  If it doesn't exist yet, add it
    /// (with 0 upvalues as default — callers should use `add_function` with
    /// the real upvalue count before finalising).
    pub fn get_or_add_function(&mut self, name: &str, num_upvalues: u32) -> usize {
        if let Some(&idx) = self.func_name_to_idx.get(name) {
            idx
        } else {
            self.add_function(name, num_upvalues)
        }
    }

    /// Set function flags (e.g. FUNC_ASYNC).
    pub fn set_function_flags(&mut self, idx: usize, flags: u8) {
        self.module.functions[idx].flags |= flags;
    }

    /// Finish a function with instructions, exception table, and line table.
    pub fn finish_function_with_lines(
        &mut self, idx: usize, bytecode: Vec<u8>, exception_table: ExceptionTable,
        line_entries: Vec<LineEntry>,
    ) {
        self.module.functions[idx].instructions = bytecode;
        self.module.functions[idx].exception_table = exception_table;
        self.module.functions[idx].line_table = line_entries;
    }

    /// build it
    pub fn build(self) -> Module {
        self.module
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Constant {
    Null,
    Integer(i64),
    Float(f64),
    Bool(bool),
    String(String),
    Function(u32), // Index of the function in Module.functions
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ConstantPool {
    pub constants: Vec<Constant>,
}

impl ConstantPool {
    pub fn new() -> Self {
        ConstantPool {
            constants: Vec::new(),
        }
    }

    pub fn add(&mut self, constant: Constant) -> usize {
        if let Some(idx) = self.constants.iter().position(|c| c == &constant) {
            idx
        } else {
            self.constants.push(constant);
            self.constants.len() - 1
        }
    }

    pub fn get(&self, index: usize) -> Option<&Constant> {
        self.constants.get(index)
    }

    pub fn len(&self) -> usize {
        self.constants.len()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ExceptionEntry {
    /// Start (inclusive) of the protected try-body byte range.
    pub start_ip: u32,
    /// End (inclusive) of the protected try-body byte range.
    pub end_ip: u32,
    /// Address of the catch handler, if this try has a `catch`.
    pub catch_ip: Option<u32>,
    /// Address of the finally block, if this try has a `finally`.
    pub finally_ip: Option<u32>,
    /// Nesting depth of the try block (0 = outermost). Used to pick the
    /// innermost matching handler for an exception.
    pub depth: u32,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ExceptionTable {
    pub entries: Vec<ExceptionEntry>,
}

impl ExceptionTable {
    pub fn new() -> Self {
        ExceptionTable {
            entries: Vec::new(),
        }
    }

    pub fn add(&mut self, entry: ExceptionEntry) {
        self.entries.push(entry);
    }
}

/// Function flag bits (stored in `Function.flags`).
pub const FUNC_NATIVE: u8   = 0x01; // Built-in native function (no bytecode)
pub const FUNC_EXPORTED: u8 = 0x02; // Exported from this module
pub const FUNC_IMPORTED: u8 = 0x04; // Imported from another module
pub const FUNC_ASYNC: u8   = 0x08; // Async function (can use await/yield)

/// Maps a bytecode offset to a source line number (1-based).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LineEntry {
    pub offset: u32,
    pub line: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Function {
    pub name: String,
    pub num_args: u32,
    pub num_upvalues: u32,
    pub flags: u8,
    pub instructions: Vec<u8>,
    pub exception_table: ExceptionTable,
    /// Sorted by offset; maps bytecode IP ranges to source lines.
    pub line_table: Vec<LineEntry>,
}

impl Function {
    pub fn new(
        name: String,
        num_args: u32,
        num_upvalues: u32,
        instructions: Vec<u8>,
        exception_table: ExceptionTable,
    ) -> Self {
        Function {
            name,
            num_args,
            num_upvalues,
            flags: 0,
            instructions,
            exception_table,
            line_table: Vec::new(),
        }
    }

    pub fn with_flags(mut self, flags: u8) -> Self {
        self.flags = flags;
        self
    }

    pub fn is_native(&self) -> bool   { self.flags & FUNC_NATIVE != 0 }
    pub fn is_exported(&self) -> bool { self.flags & FUNC_EXPORTED != 0 }
    pub fn is_imported(&self) -> bool { self.flags & FUNC_IMPORTED != 0 }
    pub fn is_async(&self) -> bool    { self.flags & FUNC_ASYNC != 0 }
}

#[derive(Debug)]
pub struct Module {
    pub name: String,
    pub version: u16,
    pub constants: ConstantPool,
    pub functions: Vec<Function>,
    pub exports: Vec<u32>, // point to constant pool Strings that specify the identifiers to exports
    pub interpreter: Option<&'static dyn ModuleInterpreter>,

    initialized: Monitored<bool>, 
}

impl Module {
    pub fn new(name: String, version: u16) -> Self {
        Module {
            name,
            version,
            constants: ConstantPool::new(),
            functions: Vec::new(),
            exports: Vec::new(),
            interpreter: None,

            initialized: Monitored::new(false)
        }
    }

    pub fn wait_for_init(&self) {
        self.initialized.wait_until(|b| *b);
    }

    pub fn init_done(&self) {
        self.initialized.do_mut(|b| {*b = true}, true);
    }

    pub fn load_function(&self, name: &str) -> Option<(usize, &Function)> {
        self.functions.iter().enumerate().find(|(_, f)| f.name == name)
    }

    pub fn add_constant(&mut self, constant: Constant) -> usize {
        self.constants.add(constant)
    }

    pub fn add_function(&mut self, function: Function) -> usize {
        self.functions.push(function);
        self.functions.len() - 1
    }

    pub fn get_constant(&self, idx: usize) -> Option<&Constant> {
        self.constants.get(idx)
    }

    pub fn get_function(&self, idx: usize) -> Option<&Function> {
        self.functions.get(idx)
    }

    /// Serialize module to binary bytecode format
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut buf = Vec::new();

        // 1. Magic Header "YS" (2 bytes)
        buf.extend_from_slice(b"YS");

        // 2. Version (2 bytes u16 LE)
        buf.extend_from_slice(&self.version.to_le_bytes());

        // 3. Module Name string
        write_string(&mut buf, &self.name);

        // 4. Constant Pool
        let num_consts = self.constants.len() as u32;
        buf.extend_from_slice(&num_consts.to_le_bytes());
        for c in &self.constants.constants {
            match c {
                Constant::Null => {
                    buf.push(0x00);
                }
                Constant::Integer(i) => {
                    buf.push(0x01);
                    buf.extend_from_slice(&i.to_le_bytes());
                }
                Constant::Float(f) => {
                    buf.push(0x02);
                    buf.extend_from_slice(&f.to_le_bytes());
                }
                Constant::Bool(b) => {
                    buf.push(0x05);
                    buf.push(if *b { 1 } else { 0 });
                }
                Constant::String(s) => {
                    buf.push(0x03);
                    write_string(&mut buf, s);
                }
                Constant::Function(idx) => {
                    buf.push(0x04);
                    buf.extend_from_slice(&idx.to_le_bytes());
                }
            }
        }

        // 5. exports
        let num_exports = self.exports.len() as u32;
        buf.extend_from_slice(&num_exports.to_le_bytes());
        for i in 0..num_exports {
            buf.extend_from_slice(&self.exports[i as usize].to_le_bytes());
        }

        // 6. Functions
        let num_funcs = self.functions.len() as u32;
        buf.extend_from_slice(&num_funcs.to_le_bytes());
        for f in &self.functions {
            write_string(&mut buf, &f.name);
            buf.push(f.flags);
            buf.extend_from_slice(&f.num_args.to_le_bytes());
            buf.extend_from_slice(&f.num_upvalues.to_le_bytes());

            // Instructions
            let inst_len = f.instructions.len() as u32;
            buf.extend_from_slice(&inst_len.to_le_bytes());
            buf.extend_from_slice(&f.instructions);

            // Exception Table
            let num_entries = f.exception_table.entries.len() as u32;
            buf.extend_from_slice(&num_entries.to_le_bytes());
            for entry in &f.exception_table.entries {
                buf.extend_from_slice(&entry.start_ip.to_le_bytes());
                buf.extend_from_slice(&entry.end_ip.to_le_bytes());
                // catch_ip (Option<u32>)
                if let Some(ci) = entry.catch_ip {
                    buf.push(1);
                    buf.extend_from_slice(&ci.to_le_bytes());
                } else {
                    buf.push(0);
                }
                // finally_ip (Option<u32>)
                if let Some(fi) = entry.finally_ip {
                    buf.push(1);
                    buf.extend_from_slice(&fi.to_le_bytes());
                } else {
                    buf.push(0);
                }
                // depth
                buf.extend_from_slice(&entry.depth.to_le_bytes());
            }

            // Line Table
            let num_lines = f.line_table.len() as u32;
            buf.extend_from_slice(&num_lines.to_le_bytes());
            for le in &f.line_table {
                buf.extend_from_slice(&le.offset.to_le_bytes());
                buf.extend_from_slice(&le.line.to_le_bytes());
            }
        }

        buf
    }

    /// Deserialize module from binary bytecode format
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, String> {
        let mut cursor = 0;

        if bytes.len() < 4 {
            return Err("Bytecode too short for header".to_string());
        }

        // 1. Magic Header check
        if &bytes[0..2] != b"YS" {
            return Err(format!(
                "Invalid bytecode header: expected 'YS', got {:?}",
                &bytes[0..2]
            ));
        }
        cursor += 2;

        // 2. Version
        let version = u16::from_le_bytes([bytes[cursor], bytes[cursor + 1]]);
        cursor += 2;

        // 3. Module Name
        let name = read_string(bytes, &mut cursor)?;

        // 4. Constant Pool
        let num_consts = read_u32(bytes, &mut cursor)?;
        let mut constants = ConstantPool::new();
        for _ in 0..num_consts {
            if cursor >= bytes.len() {
                return Err("Unexpected end of bytecode in constant pool".to_string());
            }
            let tag = bytes[cursor];
            cursor += 1;
            match tag {
                0x00 => {
                    constants.add(Constant::Null);
                }
                0x01 => {
                    let i = read_i64(bytes, &mut cursor)?;
                    constants.add(Constant::Integer(i));
                }
                0x02 => {
                    let f = read_f64(bytes, &mut cursor)?;
                    constants.add(Constant::Float(f));
                }
                0x05 => {
                    let b = read_byte(bytes, &mut cursor)? != 0;
                    constants.add(Constant::Bool(b));
                }
                0x03 => {
                    let s = read_string(bytes, &mut cursor)?;
                    constants.add(Constant::String(s));
                }
                0x04 => {
                    let idx = read_u32(bytes, &mut cursor)?;
                    constants.add(Constant::Function(idx));
                }
                _ => return Err(format!("Unknown constant tag 0x{:02x}", tag)),
            }
        }

        // 5. exports
        let num_exports = read_u32(bytes, &mut cursor)?;
        let mut exports = Vec::with_capacity(num_exports as usize);
        for _ in 0..num_exports {
            let i = read_u32(bytes, &mut cursor)?;
            if i as usize >= constants.len() {
                return Err(format!("Invalid export index: {}", i));
            }
            let Constant::String(_) = constants.get(i as usize).unwrap() else {
                return Err(format!("Export at index: {} is not an identifier", i));
            };
            exports.push(i);
        }

        // 6. Functions
        let num_funcs = read_u32(bytes, &mut cursor)?;
        let mut functions = Vec::with_capacity(num_funcs as usize);
        for _ in 0..num_funcs {
            let func_name = read_string(bytes, &mut cursor)?;
            let flags = read_byte(bytes, &mut cursor)?;
            let num_args = read_u32(bytes, &mut cursor)?;
            let num_upvalues = read_u32(bytes, &mut cursor)?;

            let inst_len = read_u32(bytes, &mut cursor)? as usize;
            if cursor + inst_len > bytes.len() {
                return Err("Unexpected end of bytecode in function instructions".to_string());
            }
            let instructions = bytes[cursor..cursor + inst_len].to_vec();
            cursor += inst_len;

            let num_entries = read_u32(bytes, &mut cursor)?;
            let mut exception_table = ExceptionTable::new();
            for _ in 0..num_entries {
                let start_ip = read_u32(bytes, &mut cursor)?;
                let end_ip = read_u32(bytes, &mut cursor)?;
                // catch_ip
                let catch_ip = if read_byte(bytes, &mut cursor)? == 1 {
                    Some(read_u32(bytes, &mut cursor)?)
                } else {
                    None
                };
                // finally_ip
                let finally_ip = if read_byte(bytes, &mut cursor)? == 1 {
                    Some(read_u32(bytes, &mut cursor)?)
                } else {
                    None
                };
                let depth = read_u32(bytes, &mut cursor)?;

                exception_table.add(ExceptionEntry {
                    start_ip,
                    end_ip,
                    catch_ip,
                    finally_ip,
                    depth,
                });
            }

            // Line Table
            let num_lines = read_u32(bytes, &mut cursor)?;
            let mut line_table = Vec::with_capacity(num_lines as usize);
            for _ in 0..num_lines {
                let offset = read_u32(bytes, &mut cursor)?;
                let line = read_u32(bytes, &mut cursor)?;
                line_table.push(LineEntry { offset, line });
            }

            functions.push(Function {
                name: func_name,
                num_args,
                num_upvalues,
                flags,
                instructions,
                exception_table,
                line_table,
            });
        }

        Ok(Module {
            name,
            version,
            constants,
            functions,
            exports,
            interpreter: None,
            initialized: Monitored::new(false)
        })
    }
}

// Helpers for binary serialization/deserialization
fn write_string(buf: &mut Vec<u8>, s: &str) {
    let bytes = s.as_bytes();
    let len = bytes.len() as u32;
    buf.extend_from_slice(&len.to_le_bytes());
    buf.extend_from_slice(bytes);
}

fn read_u32(bytes: &[u8], cursor: &mut usize) -> Result<u32, String> {
    if *cursor + 4 > bytes.len() {
        return Err("Unexpected EOF reading u32".to_string());
    }
    let val = u32::from_le_bytes(bytes[*cursor..*cursor + 4].try_into().unwrap());
    *cursor += 4;
    Ok(val)
}

fn read_byte(bytes: &[u8], cursor: &mut usize) -> Result<u8, String> {
    if *cursor >= bytes.len() {
        return Err("Unexpected EOF reading byte".to_string());
    }
    let val = bytes[*cursor];
    *cursor += 1;
    Ok(val)
}

fn read_i64(bytes: &[u8], cursor: &mut usize) -> Result<i64, String> {
    if *cursor + 8 > bytes.len() {
        return Err("Unexpected EOF reading i64".to_string());
    }
    let val = i64::from_le_bytes(bytes[*cursor..*cursor + 8].try_into().unwrap());
    *cursor += 8;
    Ok(val)
}

fn read_f64(bytes: &[u8], cursor: &mut usize) -> Result<f64, String> {
    if *cursor + 8 > bytes.len() {
        return Err("Unexpected EOF reading f64".to_string());
    }
    let val = f64::from_le_bytes(bytes[*cursor..*cursor + 8].try_into().unwrap());
    *cursor += 8;
    Ok(val)
}

fn read_string(bytes: &[u8], cursor: &mut usize) -> Result<String, String> {
    let len = read_u32(bytes, cursor)? as usize;
    if *cursor + len > bytes.len() {
        return Err("Unexpected EOF reading string".to_string());
    }
    let s = String::from_utf8(bytes[*cursor..*cursor + len].to_vec())
        .map_err(|e| format!("Invalid UTF-8 string: {}", e))?;
    *cursor += len;
    Ok(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_module_serialization_deserialization() {
        let mut module = Module::new("test_mod".to_string(), 1);
        let c1 = module.add_constant(Constant::Integer(42));
        let c2 = module.add_constant(Constant::Float(3.14));
        let c3 = module.add_constant(Constant::String("hello".to_string()));
        let f0_idx = module.add_function(Function::new(
            "main".to_string(),
            0,
            0,
            vec![
                OpCode::CONST as u8, c1 as u8,
                OpCode::CONST as u8, c2 as u8,
                OpCode::CONST as u8, c3 as u8,
                OpCode::HALT as u8, 0x00,
            ],
            ExceptionTable::new(),
        ));
        let _ = module.add_constant(Constant::Function(f0_idx as u32));

        let bytes = module.to_bytes();
        let decoded = Module::from_bytes(&bytes).unwrap();

        assert_eq!(decoded.name, "test_mod");
        assert_eq!(decoded.version, 1);
        assert_eq!(decoded.constants.len(), 4);
        assert_eq!(decoded.functions.len(), 1);
        assert_eq!(decoded.functions[0].name, "main");
    }

    #[test]
    fn test_function_flags_roundtrip() {
        let mut module = Module::new("test".to_string(), 1);
        module.add_function(Function::new(
            "main".to_string(), 0, 0,
            vec![OpCode::HALT as u8, 0],
            ExceptionTable::new(),
        ));
        // Add functions with different flag combinations
        module.add_function(Function::new(
            "native_fn".to_string(), 0, 0,
            vec![OpCode::RET as u8],
            ExceptionTable::new(),
        ).with_flags(FUNC_NATIVE));
        module.add_function(Function::new(
            "exported_fn".to_string(), 0, 0,
            vec![OpCode::RET as u8],
            ExceptionTable::new(),
        ).with_flags(FUNC_EXPORTED));
        module.add_function(Function::new(
            "combo_fn".to_string(), 0, 0,
            vec![OpCode::RET as u8],
            ExceptionTable::new(),
        ).with_flags(FUNC_NATIVE | FUNC_EXPORTED));

        let bytes = module.to_bytes();
        let decoded = Module::from_bytes(&bytes).unwrap();

        assert_eq!(decoded.functions.len(), 4);
        assert_eq!(decoded.functions[0].flags, 0);
        assert_eq!(decoded.functions[1].flags, FUNC_NATIVE);
        assert!(decoded.functions[1].is_native());
        assert!(!decoded.functions[1].is_exported());
        assert_eq!(decoded.functions[2].flags, FUNC_EXPORTED);
        assert!(decoded.functions[2].is_exported());
        assert!(!decoded.functions[2].is_native());
        assert_eq!(decoded.functions[3].flags, FUNC_NATIVE | FUNC_EXPORTED);
        assert!(decoded.functions[3].is_native());
        assert!(decoded.functions[3].is_exported());
    }

    #[test]
    fn test_flag_constants_are_distinct() {
        // Verify bits are distinct (no overlap)
        assert_eq!(FUNC_NATIVE & FUNC_EXPORTED, 0);
        assert_eq!(FUNC_NATIVE & FUNC_IMPORTED, 0);
        assert_eq!(FUNC_EXPORTED & FUNC_IMPORTED, 0);
        // Verify bit values
        assert_eq!(FUNC_NATIVE, 0x01);
        assert_eq!(FUNC_EXPORTED, 0x02);
        assert_eq!(FUNC_IMPORTED, 0x04);
    }

    #[test]
    fn test_exception_table_roundtrip() {
        let mut module = Module::new("test".to_string(), 1);
        let mut exn = ExceptionTable::new();
        exn.add(ExceptionEntry {
            start_ip: 0,
            end_ip: 10,
            catch_ip: Some(11),
            finally_ip: Some(20),
            depth: 0,
        });
        exn.add(ExceptionEntry {
            start_ip: 5,
            end_ip: 8,
            catch_ip: None,
            finally_ip: Some(15),
            depth: 1,
        });
        module.add_function(Function::new(
            "main".to_string(), 0, 0,
            vec![OpCode::HALT as u8, 0],
            exn,
        ));

        let bytes = module.to_bytes();
        let decoded = Module::from_bytes(&bytes).unwrap();

        assert_eq!(decoded.functions[0].exception_table.entries.len(), 2);
        let e0 = &decoded.functions[0].exception_table.entries[0];
        assert_eq!(e0.start_ip, 0);
        assert_eq!(e0.end_ip, 10);
        assert_eq!(e0.catch_ip, Some(11));
        assert_eq!(e0.finally_ip, Some(20));
        assert_eq!(e0.depth, 0);
        let e1 = &decoded.functions[0].exception_table.entries[1];
        assert_eq!(e1.depth, 1);
        assert_eq!(e1.catch_ip, None);
    }

    #[test]
    fn test_constant_pool_deduplication() {
        let mut pool = ConstantPool::new();
        let a = pool.add(Constant::Integer(42));
        let b = pool.add(Constant::Integer(42));
        let c = pool.add(Constant::String("hi".to_string()));
        let d = pool.add(Constant::String("hi".to_string()));
        assert_eq!(a, b, "same integer should get same index");
        assert_eq!(c, d, "same string should get same index");
        assert_eq!(pool.len(), 2);
    }

    #[test]
    fn test_function_with_flags_builder() {
        let f = Function::new("test".to_string(), 1, 2, vec![], ExceptionTable::new())
            .with_flags(FUNC_EXPORTED | FUNC_NATIVE);
        assert!(f.is_native());
        assert!(f.is_exported());
        assert!(!f.is_imported());
        assert_eq!(f.num_args, 1);
        assert_eq!(f.num_upvalues, 2);
    }

    use crate::opcodes::OpCode;
}
