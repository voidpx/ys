use std::collections::{HashMap, HashSet};
use crate::module::*;

/// Exception types for the VM
#[derive(Debug, Clone, PartialEq)]
pub enum Exception {
    RuntimeError(String),
    TypeError(String),
    ReferenceError(String),
    DivisionByZero,
    StackUnderflow,
    NullPointer,
    Custom(String),
}

impl Exception {
    pub fn to_string(&self) -> String {
        match self {
            Exception::RuntimeError(s) => format!("RuntimeError: {}", s),
            Exception::TypeError(s) => format!("TypeError: {}", s),
            Exception::ReferenceError(s) => format!("ReferenceError: {}", s),
            Exception::DivisionByZero => "Error: Division by zero".to_string(),
            Exception::StackUnderflow => "Error: Stack underflow".to_string(),
            Exception::NullPointer => "Error: Null pointer dereference".to_string(),
            Exception::Custom(s) => format!("Error: {}", s),
        }
    }
}

/// Stack frame information for debugging
#[derive(Debug, Clone)]
pub struct StackFrame {
    pub function_name: String,
    pub instruction_pointer: usize,
}

impl StackFrame {
    pub fn new(function_name: String, instruction_pointer: usize) -> Self {
        StackFrame {
            function_name,
            instruction_pointer,
        }
    }

    pub fn format(&self) -> String {
        format!("  at {}() [ip: 0x{:x}]", self.function_name, self.instruction_pointer)
    }
}

/// Handler for a try block
#[derive(Debug, Clone)]
pub struct ExceptionHandler {
    pub catch_address: usize,  // Address to jump to for catch block
    pub finally_address: Option<usize>,  // Optional finally block
    pub stack_level: usize,    // Stack level when handler was set
}

#[derive(Debug, Copy, Clone, PartialEq)]
pub enum Value {
    Null,
    Integer(i64),
    Float(f64),
    Bool(bool),
    StringRef(usize), // Index into Heap
    ObjectRef(usize), // Index into Heap
    ArrayRef(usize),  // Index into Heap
    ByteArrayRef(usize), // Index into Heap
    ClosureRef(usize), // Index into Heap (Closure object)
}

impl Value {
    pub fn format(&self, heap: &VMHeap) -> String {
        let mut visited = HashSet::new();
        self.format_recursive(heap, &mut visited)
    }

    fn format_recursive(&self, heap: &VMHeap, visited: &mut HashSet<usize>) -> String {
        match self {
            Value::Null => "null".to_string(),
            Value::Integer(i) => i.to_string(),
            Value::Float(f) => f.to_string(),
            Value::Bool(b) => b.to_string(),
            Value::StringRef(idx) => {
                match heap.get_string(*idx) {
                    Ok(s) => format!("\"{}\"", s),
                    Err(_) => format!("StringRef(<invalid index {}>)", idx),
                }
            }
            Value::ArrayRef(idx) => {
                match heap.get_array(*idx) {
                    Ok(array) => {
                        let mut parts = Vec::new();
                        for v in array {
                            parts.push(v.format_recursive(heap, visited));
                        }
                        format!("[ {} ]", parts.join(", "))
                    }
                    Err(_) => format!("ArrayRef(<invalid index {}>)", idx),
                }
            }
            Value::ByteArrayRef(idx) => {
                match heap.get_byte_array(*idx) {
                    Ok(bytes) => format!("ByteArrayRef(<{} bytes>)", bytes.len()),
                    Err(_) => format!("ByteArrayRef(<invalid index {}>)", idx),
                }
            }
            Value::ObjectRef(idx) => {
                if !visited.insert(*idx) {
                    return format!("<Ref Cycle ObjectRef({})>", idx);
                }
                match heap.get_object(*idx) {
                    Ok(map) => {
                        let mut parts = Vec::new();
                        for (k, v) in map {
                            let v_str = v.format_recursive(heap, visited);
                            parts.push(format!("\"{}\": {}", k, v_str));
                        }
                        parts.sort(); // Deterministic output
                        format!("{{ {} }}", parts.join(", "))
                    }
                    Err(_) => format!("ObjectRef(<invalid index {}>)", idx),
                }
            }
            Value::ClosureRef(idx) => {
                format!("<closure at {}>", idx)
            }
        }
    }
}

#[derive(Debug, Clone)]
pub enum UpValue {
    Open {
        frame_index: usize,
        slot_index: usize,
    },
    Closed(Value),
}

impl UpValue {
    pub fn new(frame_index: usize, slot_index: usize) -> Self {
        UpValue::Open { frame_index, slot_index }
    }

    pub fn new_closed(v: Value) -> Self {
        UpValue::Closed(v)
    }

    pub fn close(&mut self, value: Value) {
        *self = UpValue::Closed(value);
    }
}

#[derive(Debug, Clone)]
pub struct Closure {
    pub function_address: usize, // Index of function in module.functions
    pub upvalues: Vec<usize>,
}

#[derive(Debug, Clone)]
pub enum HeapObject {
    Free,
    String(String),
    Object(HashMap<String, Value>),
    Array(Vec<Value>),
    ByteArray(Vec<u8>),
    Closure(Closure),
    UpValue(UpValue),
}

pub struct VMHeap {
    pub objects: Vec<HeapObject>,
    pub free_list: Vec<usize>,
    pub allocations_since_gc: usize,
    pub gc_threshold: usize,
}

impl VMHeap {
    pub fn new() -> Self {
        VMHeap {
            objects: Vec::new(),
            free_list: Vec::new(),
            allocations_since_gc: 0,
            gc_threshold: 10,
        }
    }

    pub fn alloc_upvalue(&mut self, s: UpValue) -> usize {
        self.alloc(HeapObject::UpValue(s))
    }

    pub fn alloc_string(&mut self, s: String) -> usize {
        self.alloc(HeapObject::String(s))
    }

    pub fn alloc_object(&mut self) -> usize {
        self.alloc(HeapObject::Object(HashMap::new()))
    }

    pub fn alloc_array(&mut self, array: Vec<Value>) -> usize {
        self.alloc(HeapObject::Array(array))
    }

    pub fn alloc_byte_array(&mut self, bytes: Vec<u8>) -> usize {
        self.alloc(HeapObject::ByteArray(bytes))
    }

    pub fn alloc_closure(&mut self, function_address: usize, upvalues: Vec<usize>) -> usize {
        self.alloc(HeapObject::Closure(Closure {
            function_address,
            upvalues,
        }))
    }

    fn alloc(&mut self, obj: HeapObject) -> usize {
        self.allocations_since_gc += 1;
        if let Some(idx) = self.free_list.pop() {
            self.objects[idx] = obj;
            idx
        } else {
            let idx = self.objects.len();
            self.objects.push(obj);
            idx
        }
    }

    pub fn get_upvalue(&self, idx: usize) -> Result<&UpValue, String> {
        match self.objects.get(idx) {
            Some(HeapObject::UpValue(s)) => Ok(s),
            _ => Err(format!("Heap index {} is not an UpValue", idx)),
        }
    }

    pub fn get_upvalue_mut(&mut self, idx: usize) -> Result<&mut UpValue, String> {
        match self.objects.get_mut(idx) {
            Some(HeapObject::UpValue(s)) => Ok(s),
            _ => Err(format!("Heap index {} is not an UpValue", idx)),
        }
    }

    pub fn get_string(&self, idx: usize) -> Result<&String, String> {
        match self.objects.get(idx) {
            Some(HeapObject::String(s)) => Ok(s),
            _ => Err(format!("Heap index {} is not a String", idx)),
        }
    }

    pub fn get_string_mut(&mut self, idx: usize) -> Result<&mut String, String> {
        match self.objects.get_mut(idx) {
            Some(HeapObject::String(s)) => Ok(s),
            _ => Err(format!("Heap index {} is not a String", idx)),
        }
    }

    pub fn get_object_mut(&mut self, idx: usize) -> Result<&mut HashMap<String, Value>, String> {
        match self.objects.get_mut(idx) {
            Some(HeapObject::Object(map)) => Ok(map),
            _ => Err(format!("Heap index {} is not an Object", idx)),
        }
    }

    pub fn get_object(&self, idx: usize) -> Result<&HashMap<String, Value>, String> {
        match self.objects.get(idx) {
            Some(HeapObject::Object(map)) => Ok(map),
            _ => Err(format!("Heap index {} is not an Object", idx)),
        }
    }

    pub fn get_byte_array_mut(&mut self, idx: usize) -> Result<&mut Vec<u8>, String> {
        match self.objects.get_mut(idx) {
            Some(HeapObject::ByteArray(bytes)) => Ok(bytes),
            _ => Err(format!("Heap index {} is not a ByteArray", idx)),
        }
    }

    pub fn get_byte_array(&self, idx: usize) -> Result<&Vec<u8>, String> {
        match self.objects.get(idx) {
            Some(HeapObject::ByteArray(bytes)) => Ok(bytes),
            _ => Err(format!("Heap index {} is not a ByteArray", idx)),
        }
    }

    pub fn get_array(&self, idx: usize) -> Result<&Vec<Value>, String> {
        match self.objects.get(idx) {
            Some(HeapObject::Array(array)) => Ok(array),
            _ => Err(format!("Heap index {} is not an Array", idx)),
        }
    }

    pub fn get_array_mut(&mut self, idx: usize) -> Result<&mut Vec<Value>, String> {
        match self.objects.get_mut(idx) {
            Some(HeapObject::Array(array)) => Ok(array),
            _ => Err(format!("Heap index {} is not an Array", idx)),
        }
    }

    pub fn get_closure(&self, idx: usize) -> Result<&Closure, String> {
        match self.objects.get(idx) {
            Some(HeapObject::Closure(closure)) => Ok(closure),
            _ => Err(format!("Heap index {} is not a Closure", idx)),
        }
    }

    pub fn get_closure_mut(&mut self, idx: usize) -> Result<&mut Closure, String> {
        match self.objects.get_mut(idx) {
            Some(HeapObject::Closure(closure)) => Ok(closure),
            _ => Err(format!("Heap index {} is not a Closure", idx)),
        }
    }
}

pub struct Stack {
    pub data: Vec<Value>,
}

impl Stack {
    pub fn new() -> Self {
        Stack { data: Vec::new() }
    }

    pub fn push(&mut self, val: Value) {
        self.data.push(val);
    }

    pub fn pop(&mut self) -> Result<Value, String> {
        self.data.pop().ok_or_else(|| "Stack underflow".to_string())
    }

    pub fn peek(&self) -> Result<Value, String> {
        self.data.last().cloned().ok_or_else(|| "Stack is empty".to_string())
    }

    pub fn len(&self) -> usize {
        self.data.len()
    }

    pub fn is_empty(&self) -> bool {
        self.data.is_empty()
    }
}

#[derive(Debug, Clone)]
pub struct CallFrame {
    pub func_index: usize,
    pub ip: usize,
    pub return_address: usize,
    /// Each local is `(value, upvalue_heap_index)`. The second element is `-1` when
    /// the slot is not captured, or the heap index of the `UpValue` object that
    /// captures this slot. It serves to dedupe captures of the same slot and to
    /// close upvalues when the frame pops.
    pub local_variables: Vec<(Value, i64)>,
    pub closure: Value,
    pub function_name: String,
}

#[allow(non_camel_case_types)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum OpCode {
    NOP = 0x00,
    CONST = 0x01,
    LOAD = 0x02,
    STORE = 0x03,
    POP = 0x04,
    ADD = 0x05,
    SUB = 0x06,
    MUL = 0x07,
    DIV = 0x08,
    EQ = 0x09,
    LT = 0x0A,
    CALL = 0x0B,
    RET = 0x0C,
    JZ = 0x0D,
    JMP = 0x0E,
    HALT = 0x0F,
    DUP = 0x10,
    NEW_OBJ = 0x11,
    GET_ATTR = 0x12,
    SET_ATTR = 0x13,
    AND = 0x14,
    OR = 0x15,
    XOR = 0x16,
    NOT = 0x17,
    SHL = 0x18,
    SHR = 0x19,
    THROW = 0x1A,
    TRY = 0x1B,
    CATCH_POP = 0x1C,
    CLOSURE = 0x1D,
    LOAD_UPVALUE = 0x1E,
    STORE_UPVALUE = 0x1F,
    EXIT_FINALLY = 0x21,
}

impl TryFrom<u8> for OpCode {
    type Error = String;

    fn try_from(value: u8) -> Result<Self, Self::Error> {
        match value {
            0x00 => Ok(OpCode::NOP),
            0x01 => Ok(OpCode::CONST),
            0x02 => Ok(OpCode::LOAD),
            0x03 => Ok(OpCode::STORE),
            0x04 => Ok(OpCode::POP),
            0x05 => Ok(OpCode::ADD),
            0x06 => Ok(OpCode::SUB),
            0x07 => Ok(OpCode::MUL),
            0x08 => Ok(OpCode::DIV),
            0x09 => Ok(OpCode::EQ),
            0x0A => Ok(OpCode::LT),
            0x0B => Ok(OpCode::CALL),
            0x0C => Ok(OpCode::RET),
            0x0D => Ok(OpCode::JZ),
            0x0E => Ok(OpCode::JMP),
            0x0F => Ok(OpCode::HALT),
            0x10 => Ok(OpCode::DUP),
            0x11 => Ok(OpCode::NEW_OBJ),
            0x12 => Ok(OpCode::GET_ATTR),
            0x13 => Ok(OpCode::SET_ATTR),
            0x14 => Ok(OpCode::AND),
            0x15 => Ok(OpCode::OR),
            0x16 => Ok(OpCode::XOR),
            0x17 => Ok(OpCode::NOT),
            0x18 => Ok(OpCode::SHL),
            0x19 => Ok(OpCode::SHR),
            0x1A => Ok(OpCode::THROW),
            0x1B => Ok(OpCode::TRY),
            0x1C => Ok(OpCode::CATCH_POP),
            0x1D => Ok(OpCode::CLOSURE),
            0x1E => Ok(OpCode::LOAD_UPVALUE),
            0x1F => Ok(OpCode::STORE_UPVALUE),
            0x21 => Ok(OpCode::EXIT_FINALLY),
            _ => Err(format!("Invalid opcode: 0x{:02X}", value)),
        }
    }
}

pub struct VM {
    pub module: Module,
    pub stack: Stack,
    pub call_stack: Vec<CallFrame>,
    pub heap: VMHeap,
    pub halted: bool,
    pub exit_code: i64,
    pub debug: bool,
    pub current_exception: Option<Exception>,
    /// When set, EXIT_FINALLY will re-throw this message instead of resuming.
    pub pending_rethrow: Option<String>,
    pub stack_trace: Vec<StackFrame>,
    pub function_map: HashMap<usize, String>,
    /// Name -> native implementation. Native functions receive pre-popped
    /// arguments and the heap (for formatting); they return `Some(value)` to
    /// push onto the operand stack or `None` for void calls.
    pub native_functions: HashMap<String, fn(&mut Self, &[Value]) -> Result<Option<Value>, String>>,
}

impl VM {
    pub fn make_closure(&mut self, function_address: usize, upvalues: Vec<usize>) -> Value {
        Self::make_closure0(&mut self.heap, function_address, upvalues)
    }

    pub fn make_closure0(heap: &mut VMHeap, function_address: usize, upvalues: Vec<usize>) -> Value {
        let closure_idx = heap.alloc_closure(function_address, upvalues);
        Value::ClosureRef(closure_idx)
    }

    pub fn new(bytecode: Vec<u8>) -> Self {
        let module = if bytecode.starts_with(b"YS") {
            Module::from_bytes(&bytecode).unwrap_or_else(|e| {
                panic!("Failed to parse module: {}", e);
            })
        } else {
            // Legacy / raw instructions fallback wrapper
            let mut mod_obj = Module::new("main".to_string(), 1);
            mod_obj.add_function(Function::new(
                "main".to_string(),
                0,
                0,
                bytecode,
                ExceptionTable::new(),
            ));
            mod_obj
        };

        Self::new_from_module(module)
    }

    pub fn new_from_module(module: Module) -> Self {
        let mut heap = VMHeap::new();

        let entry_idx = module
            .load_function("main")
            .or_else(|| module.load_function("__main"))
            .map(|(idx, _)| idx)
            .unwrap_or(0);

        let entry_fn_name = module.functions[entry_idx].name.clone();
        let start_closure = Self::make_closure0(&mut heap, entry_idx, vec![]);

        let mut vm = VM {
            module,
            stack: Stack::new(),
            call_stack: vec![CallFrame {
                func_index: entry_idx,
                ip: 0,
                return_address: 0,
                local_variables: Vec::new(),
                closure: start_closure,
                function_name: entry_fn_name,
            }],
            heap,
            halted: false,
            exit_code: 0,
            debug: false,
            current_exception: None,
            pending_rethrow: None,
            stack_trace: Vec::new(),
            function_map: HashMap::new(),
            native_functions: HashMap::new(),
        };
        vm.native_functions.insert("print".to_string(), native_print);
        vm
    }

    pub fn register_function(&mut self, offset: usize, name: String) {
        self.function_map.insert(offset, name);
    }

    pub fn ip(&self) -> usize {
        self.call_stack.last().map_or(0, |f| f.ip)
    }

    pub fn run(&mut self) -> Result<i64, String> {
        while !self.halted && !self.call_stack.is_empty() {
            // Opportunistic tracing garbage collection between steps.
            // Stack values and call-frame locals/closures are roots, so any
            // object still referenced from them survives collection.
            if self.heap.allocations_since_gc >= self.heap.gc_threshold {
                self.collect_garbage();
            }

            if let Err(e) = self.step() {
                self.capture_stack_trace();

                // Check exception table for current function or parent functions
                if !self.handle_exception(&e) {
                    let error_with_trace = self.format_error_with_trace(&e);
                    return Err(error_with_trace);
                }
            }
        }
        Ok(self.exit_code)
    }

    fn handle_exception(&mut self, error_msg: &str) -> bool {
        self.pending_rethrow = None;
        self.current_exception = Some(if error_msg.starts_with("Division by zero") {
            Exception::DivisionByZero
        } else if error_msg.starts_with("Stack underflow") {
            Exception::StackUnderflow
        } else {
            Exception::RuntimeError(error_msg.to_string())
        });

        // Unwind call stack searching for a matching exception table entry
        while let Some(frame) = self.call_stack.last() {
            let func = &self.module.functions[frame.func_index];
            let current_ip = frame.ip as u32;

            // Find the innermost matching entry (highest depth)
            let entry = func.exception_table.entries.iter()
                .filter(|e| current_ip >= e.start_ip && current_ip <= e.end_ip)
                .max_by_key(|e| e.depth);

            if let Some(entry) = entry {
                if let Some(catch_ip) = entry.catch_ip {
                    // Catch handles the exception; finally (if any) runs via
                    // the normal-path jump after the catch body.
                    let stack_msg = self.heap.alloc_string(error_msg.to_string());
                    let active_frame = self.call_stack.last_mut().unwrap();
                    active_frame.ip = catch_ip as usize;
                    self.stack.push(Value::StringRef(stack_msg));
                    return true;
                }
                if let Some(finally_ip) = entry.finally_ip {
                    // Run finally body with pending rethrow so EXIT_FINALLY
                    // propagates the exception afterward.
                    self.pending_rethrow = Some(error_msg.to_string());
                    let active_frame = self.call_stack.last_mut().unwrap();
                    active_frame.ip = finally_ip as usize;
                    return true;
                }
                // Entry with neither catch nor finally — skip (shouldn't exist)
            }

            // Pop frame if not caught here
            if self.call_stack.len() > 1 {
                let popped = self.call_stack.pop().unwrap();
                self.close_frame_upvalues(&popped);
            } else {
                break;
            }
        }

        false
    }

    pub fn step(&mut self) -> Result<(), String> {
        if self.halted || self.call_stack.is_empty() {
            return Ok(());
        }

        let frame = self.call_stack.last_mut().unwrap();
        let func_idx = frame.func_index;
        let func = &self.module.functions[func_idx];

        if frame.ip >= func.instructions.len() {
            // Reached end of function instructions
            if self.call_stack.len() <= 1 {
                self.halted = true;
                return Ok(());
            } else {
                let frame = self.call_stack.pop().unwrap();
                self.close_frame_upvalues(&frame);
                let last_frame = self.call_stack.last_mut().unwrap();
                last_frame.ip = frame.return_address;
                return Ok(());
            }
        }

        let opcode_byte = func.instructions[frame.ip];
        frame.ip += 1;
        let opcode = OpCode::try_from(opcode_byte)?;

        if self.debug {
            println!("[VM DEBUG] Fn={} IP={:<4} Op={:?}", func.name, frame.ip - 1, opcode);
        }

        match opcode {
            OpCode::NOP => {}
            OpCode::HALT => {
                self.halted = true;
                let frame = self.call_stack.last_mut().unwrap();
                let func = &self.module.functions[frame.func_index];
                let code = if frame.ip < func.instructions.len() {
                    let c = func.instructions[frame.ip];
                    frame.ip += 1;
                    c as i64
                } else {
                    0
                };
                self.exit_code = code;
            }
            OpCode::CONST => {
                let const_idx = self.fetch_u32()? as usize;
                let constant = self.module.constants.get(const_idx)
                    .ok_or_else(|| format!("Invalid constant index {}", const_idx))?;
                match constant {
                    Constant::Null => self.stack.push(Value::Null),
                    Constant::Integer(i) => self.stack.push(Value::Integer(*i)),
                    Constant::Float(f) => self.stack.push(Value::Float(*f)),
                    Constant::String(s) => {
                        let idx = self.heap.alloc_string(s.clone());
                        self.stack.push(Value::StringRef(idx));
                    }
                    Constant::Function(fn_idx) => {
                        let closure_val = self.make_closure(*fn_idx as usize, vec![]);
                        self.stack.push(closure_val);
                    }
                }
            }
            OpCode::LOAD => {
                let idx = self.fetch_u32()? as usize;
                let frame = self.call_stack.last().unwrap();
                if idx >= frame.local_variables.len() {
                    return Err(format!("Local variable index {} out of bounds", idx));
                }
                self.stack.push(frame.local_variables[idx].0);
            }
            OpCode::STORE => {
                let idx = self.fetch_u32()? as usize;
                let val = self.stack.pop()?;
                let frame = self.call_stack.last_mut().unwrap();
                if idx >= frame.local_variables.len() {
                    frame.local_variables.resize(idx + 1, (val, -1));
                } else {
                    frame.local_variables[idx].0 = val;
                }
            }
            OpCode::POP => {
                self.stack.pop()?;
            }
            OpCode::DUP => {
                let val = self.stack.peek()?;
                self.stack.push(val);
            }
            OpCode::ADD => {
                let b = self.stack.pop()?;
                let a = self.stack.pop()?;
                match (&a, &b) {
                    (Value::Integer(x), Value::Integer(y)) => self.stack.push(Value::Integer(x + y)),
                    (Value::Float(x), Value::Float(y)) => self.stack.push(Value::Float(x + y)),
                    (Value::Integer(x), Value::Float(y)) => self.stack.push(Value::Float(*x as f64 + y)),
                    (Value::Float(x), Value::Integer(y)) => self.stack.push(Value::Float(x + *y as f64)),
                    (Value::StringRef(x), Value::StringRef(y)) => {
                        let s1 = self.heap.get_string(*x)?.to_string();
                        let s2 = self.heap.get_string(*y)?.to_string();
                        let new_s = s1 + &s2;
                        let new_idx = self.heap.alloc_string(new_s);
                        self.stack.push(Value::StringRef(new_idx));
                    }
                    _ => return Err(format!("Invalid types for ADD: {:?} and {:?}", a, b)),
                }
            }
            OpCode::SUB => {
                let b = self.stack.pop()?;
                let a = self.stack.pop()?;
                match (&a, &b) {
                    (Value::Integer(x), Value::Integer(y)) => self.stack.push(Value::Integer(x - y)),
                    (Value::Float(x), Value::Float(y)) => self.stack.push(Value::Float(x - y)),
                    (Value::Integer(x), Value::Float(y)) => self.stack.push(Value::Float(*x as f64 - y)),
                    (Value::Float(x), Value::Integer(y)) => self.stack.push(Value::Float(x - *y as f64)),
                    _ => return Err(format!("Invalid types for SUB: {:?} and {:?}", a, b)),
                }
            }
            OpCode::MUL => {
                let b = self.stack.pop()?;
                let a = self.stack.pop()?;
                match (&a, &b) {
                    (Value::Integer(x), Value::Integer(y)) => self.stack.push(Value::Integer(x * y)),
                    (Value::Float(x), Value::Float(y)) => self.stack.push(Value::Float(x * y)),
                    (Value::Integer(x), Value::Float(y)) => self.stack.push(Value::Float(*x as f64 * y)),
                    (Value::Float(x), Value::Integer(y)) => self.stack.push(Value::Float(x * *y as f64)),
                    _ => return Err(format!("Invalid types for MUL: {:?} and {:?}", a, b)),
                }
            }
            OpCode::DIV => {
                let b = self.stack.pop()?;
                let a = self.stack.pop()?;
                match (&a, &b) {
                    (Value::Integer(x), Value::Integer(y)) => {
                        if *y == 0 {
                            return Err("Division by zero".to_string());
                        }
                        self.stack.push(Value::Integer(x / y));
                    }
                    (Value::Float(x), Value::Float(y)) => {
                        if *y == 0.0 {
                            return Err("Division by zero".to_string());
                        }
                        self.stack.push(Value::Float(x / y));
                    }
                    (Value::Integer(x), Value::Float(y)) => {
                        if *y == 0.0 {
                            return Err("Division by zero".to_string());
                        }
                        self.stack.push(Value::Float(*x as f64 / y));
                    }
                    (Value::Float(x), Value::Integer(y)) => {
                        if *y == 0 {
                            return Err("Division by zero".to_string());
                        }
                        self.stack.push(Value::Float(x / *y as f64));
                    }
                    _ => return Err(format!("Invalid types for DIV: {:?} and {:?}", a, b)),
                }
            }
            OpCode::EQ => {
                let b = self.stack.pop()?;
                let a = self.stack.pop()?;
                let eq = self.values_equal(&a, &b);
                self.stack.push(Value::Integer(if eq { 1 } else { 0 }));
            }
            OpCode::LT => {
                let b = self.stack.pop()?;
                let a = self.stack.pop()?;
                let lt = self.values_less_than(&a, &b)?;
                self.stack.push(Value::Integer(if lt { 1 } else { 0 }));
            }
            OpCode::JMP => {
                let addr = self.fetch_u32()? as usize;
                let frame = self.call_stack.last_mut().unwrap();
                frame.ip = addr;
            }
            OpCode::JZ => {
                let addr = self.fetch_u32()? as usize;
                let val = self.stack.pop()?;
                let is_zero = match val {
                    Value::Null => true,
                    Value::Integer(x) => x == 0,
                    Value::Float(x) => x == 0.0,
                    Value::Bool(x) => !x,
                    _ => false,
                };
                if is_zero {
                    let frame = self.call_stack.last_mut().unwrap();
                    frame.ip = addr;
                }
            }
            OpCode::CALL => {
                let closure_val = self.stack.pop()?;
                let func_idx = match closure_val {
                    Value::ClosureRef(idx) => {
                        let closure_obj = self.heap.get_closure(idx)?;
                        closure_obj.function_address
                    }
                    Value::Integer(i) => i as usize,
                    _ => return Err(format!("CALL target must be closure or function index, got {:?}", closure_val)),
                };

                let num_args = self.fetch_u32()? as usize;
                let fn_name = self.module.functions.get(func_idx)
                    .map(|f| f.name.clone())
                    .unwrap_or_else(|| format!("func_{}", func_idx));

                // Native call: pop arguments, invoke handler, push optional result
                if self.native_functions.contains_key(&fn_name) {
                    let native_fn = self.native_functions[&fn_name];
                    let mut call_args = Vec::with_capacity(num_args);
                    for _ in 0..num_args {
                        call_args.push(self.stack.pop()?);
                    }
                    call_args.reverse();
                    if let Some(result) = native_fn(self, &call_args)? {
                        self.stack.push(result);
                    }
                    return Ok(());
                }

                let mut args = Vec::with_capacity(num_args);
                for _ in 0..num_args {
                    args.push((self.stack.pop()?, -1));
                }
                args.reverse();

                let ret_addr = self.call_stack.last().unwrap().ip;
                self.call_stack.push(CallFrame {
                    func_index: func_idx,
                    ip: 0,
                    return_address: ret_addr,
                    local_variables: args,
                    closure: closure_val,
                    function_name: fn_name,
                });
            }
            OpCode::RET => {
                if self.call_stack.len() <= 1 {
                    self.halted = true;
                } else {
                    let frame = self.call_stack.pop().unwrap();
                    self.close_frame_upvalues(&frame);
                    let last_frame = self.call_stack.last_mut().unwrap();
                    last_frame.ip = frame.return_address;
                }
            }
            OpCode::NEW_OBJ => {
                let idx = self.heap.alloc_object();
                self.stack.push(Value::ObjectRef(idx));
            }
            OpCode::GET_ATTR => {
                let key_val = self.stack.pop()?;
                let key = match key_val {
                    Value::StringRef(idx) => self.heap.get_string(idx)?.to_string(),
                    _ => return Err(format!("GET_ATTR attribute name must be a string, got {:?}", key_val)),
                };
                let obj_val = self.stack.pop()?;
                let obj_idx = match obj_val {
                    Value::ObjectRef(idx) => idx,
                    _ => return Err(format!("GET_ATTR target must be an object, got {:?}", obj_val)),
                };
                let obj_map = self.heap.get_object(obj_idx)?;
                let val = obj_map.get(&key).cloned().unwrap_or(Value::Null);
                self.stack.push(val);
            }
            OpCode::SET_ATTR => {
                let val = self.stack.pop()?;
                let key_val = self.stack.pop()?;
                let key = match key_val {
                    Value::StringRef(idx) => self.heap.get_string(idx)?.to_string(),
                    _ => return Err(format!("SET_ATTR attribute name must be a string, got {:?}", key_val)),
                };
                let obj_val = self.stack.pop()?;
                let obj_idx = match obj_val {
                    Value::ObjectRef(idx) => idx,
                    _ => return Err(format!("SET_ATTR target must be an object, got {:?}", obj_val)),
                };
                let obj_map = self.heap.get_object_mut(obj_idx)?;
                obj_map.insert(key, val);
            }
            OpCode::AND => {
                let b = self.stack.pop()?;
                let a = self.stack.pop()?;
                match (&a, &b) {
                    (Value::Integer(x), Value::Integer(y)) => self.stack.push(Value::Integer(x & y)),
                    _ => return Err(format!("Invalid types for bitwise AND: {:?} and {:?}", a, b)),
                }
            }
            OpCode::OR => {
                let b = self.stack.pop()?;
                let a = self.stack.pop()?;
                match (&a, &b) {
                    (Value::Integer(x), Value::Integer(y)) => self.stack.push(Value::Integer(x | y)),
                    _ => return Err(format!("Invalid types for bitwise OR: {:?} and {:?}", a, b)),
                }
            }
            OpCode::XOR => {
                let b = self.stack.pop()?;
                let a = self.stack.pop()?;
                match (&a, &b) {
                    (Value::Integer(x), Value::Integer(y)) => self.stack.push(Value::Integer(x ^ y)),
                    _ => return Err(format!("Invalid types for bitwise XOR: {:?} and {:?}", a, b)),
                }
            }
            OpCode::NOT => {
                let a = self.stack.pop()?;
                match &a {
                    Value::Integer(x) => self.stack.push(Value::Integer(!x)),
                    _ => return Err(format!("Invalid type for bitwise NOT: {:?}", a)),
                }
            }
            OpCode::SHL => {
                let b = self.stack.pop()?;
                let a = self.stack.pop()?;
                match (&a, &b) {
                    (Value::Integer(x), Value::Integer(y)) => self.stack.push(Value::Integer(x << y)),
                    _ => return Err(format!("Invalid types for bitwise SHL: {:?} and {:?}", a, b)),
                }
            }
            OpCode::SHR => {
                let b = self.stack.pop()?;
                let a = self.stack.pop()?;
                match (&a, &b) {
                    (Value::Integer(x), Value::Integer(y)) => self.stack.push(Value::Integer(x >> y)),
                    _ => return Err(format!("Invalid types for bitwise SHR: {:?} and {:?}", a, b)),
                }
            }
            OpCode::THROW => {
                let msg_val = self.stack.pop()?;
                let msg = match msg_val {
                    Value::StringRef(idx) => self.heap.get_string(idx)?.to_string(),
                    _ => format!("{:?}", msg_val),
                };
                return Err(msg);
            }
            OpCode::TRY => {
                let _catch_addr = self.fetch_u32()?;
            }
            OpCode::CATCH_POP => {
                // Handled in handle_exception
            }
            OpCode::CLOSURE => {
                let func_const_idx = self.fetch_u32()? as usize;
                let func_idx = match self.module.constants.get(func_const_idx) {
                    Some(Constant::Function(idx)) => *idx as usize,
                    _ => return Err(format!("CLOSURE target constant {} is not a function", func_const_idx)),
                };

                // Closures over native functions are not supported
                let func_name = self.module.functions.get(func_idx)
                    .map(|f| f.name.as_str())
                    .unwrap_or("");
                if self.native_functions.contains_key(func_name) {
                    return Err(format!("Cannot create closure over native function '{}'", func_name));
                }

                let num_upvalues = self.fetch_u32()? as usize;
                let mut upvalues = Vec::with_capacity(num_upvalues);

                for _ in 0..num_upvalues {
                    let descriptor = self.fetch_u32()?;
                    let is_local = (descriptor & (1 << 31)) == 0;
                    let index = (descriptor & !(1 << 31)) as usize;

                    if is_local {
                        // Capture a local of the current frame. The slot's `.1` field
                        // records the UpValue heap index; if it already holds one we
                        // reuse it so two closures capturing the same slot share a
                        // single UpValue object (and it gets closed exactly once).
                        let frame_idx = self.call_stack.len() - 1;
                        let uv_idx = {
                            let frame = &mut self.call_stack[frame_idx];
                            if index >= frame.local_variables.len() {
                                frame.local_variables.resize(index + 1, (Value::Null, -1));
                            }
                            if frame.local_variables[index].1 >= 0 {
                                frame.local_variables[index].1 as usize
                            } else {
                                let uv_idx = self.heap.alloc_upvalue(UpValue::new(frame_idx, index));
                                frame.local_variables[index].1 = uv_idx as i64;
                                uv_idx
                            }
                        };
                        upvalues.push(uv_idx);
                    } else {
                        // Capture an upvalue already held by the current frame's closure.
                        let current_frame = self.call_stack.last().unwrap();
                        match current_frame.closure {
                            Value::ClosureRef(closure_idx) => {
                                let parent_closure = self.heap.get_closure(closure_idx)?;
                                let parent_uv_idx = parent_closure.upvalues[index];
                                upvalues.push(parent_uv_idx);
                            }
                            _ => {
                                return Err(format!(
                                    "CLOSURE: cannot capture upvalue {} in non-closure frame",
                                    index
                                ))
                            }
                        }
                    }
                }

                let closure_val = self.make_closure(func_idx, upvalues);
                self.stack.push(closure_val);
            }
            OpCode::LOAD_UPVALUE => {
                let uv_slot = self.fetch_u32()? as usize;
                let current_frame = self.call_stack.last().unwrap();
                let closure_idx = match current_frame.closure {
                    Value::ClosureRef(idx) => idx,
                    _ => return Err("LOAD_UPVALUE caller must be closure".to_string()),
                };

                let closure = self.heap.get_closure(closure_idx)?;
                let uv_idx = closure.upvalues[uv_slot];

                let val = match self.heap.get_upvalue(uv_idx)? {
                    UpValue::Closed(val) => *val,
                    UpValue::Open { frame_index, slot_index } => {
                        self.call_stack[*frame_index].local_variables[*slot_index].0
                    }
                };
                self.stack.push(val);
            }
            OpCode::STORE_UPVALUE => {
                let uv_slot = self.fetch_u32()? as usize;
                let val = self.stack.pop()?;
                let current_frame = self.call_stack.last().unwrap();
                let closure_idx = match current_frame.closure {
                    Value::ClosureRef(idx) => idx,
                    _ => return Err("STORE_UPVALUE caller must be closure".to_string()),
                };

                let closure = self.heap.get_closure(closure_idx)?;
                let uv_idx = closure.upvalues[uv_slot];

                match self.heap.get_upvalue_mut(uv_idx)? {
                    UpValue::Closed(v) => *v = val,
                    UpValue::Open { frame_index, slot_index } => {
                        let frame_idx = *frame_index;
                        let slot_idx = *slot_index;
                        self.call_stack[frame_idx].local_variables[slot_idx].0 = val;
                    }
                }
            }
            OpCode::EXIT_FINALLY => {
                let resume = self.fetch_u32()? as usize;
                if let Some(msg) = self.pending_rethrow.take() {
                    return Err(msg);
                }
                let frame = self.call_stack.last_mut().unwrap();
                frame.ip = resume;
            }
        }

        Ok(())
    }

    fn fetch_u32(&mut self) -> Result<u32, String> {
        let frame = self.call_stack.last_mut().ok_or("No active call frame")?;
        let func = &self.module.functions[frame.func_index];
        if frame.ip + 4 > func.instructions.len() {
            return Err("Unexpected EOF reading u32 operand".to_string());
        }
        let bytes = &func.instructions[frame.ip..frame.ip + 4];
        frame.ip += 4;
        Ok(u32::from_le_bytes(bytes.try_into().unwrap()))
    }

    /// Close every open upvalue owned by `frame`, converting them from `Open` (a
    /// live slot reference) to `Closed` (a snapshot of the value). Must be called
    /// whenever a frame is popped (RET, implicit end, or exception unwind) so that
    /// closures surviving past the frame's lifetime still read the correct value.
    fn close_frame_upvalues(&mut self, frame: &CallFrame) {
        for (value, uv_idx) in &frame.local_variables {
            if *uv_idx >= 0 {
                if let Ok(uv) = self.heap.get_upvalue_mut(*uv_idx as usize) {
                    uv.close(*value);
                }
            }
        }
    }

    fn values_equal(&self, a: &Value, b: &Value) -> bool {
        match (a, b) {
            (Value::Null, Value::Null) => true,
            (Value::Integer(x), Value::Integer(y)) => x == y,
            (Value::Float(x), Value::Float(y)) => x == y,
            (Value::Bool(x), Value::Bool(y)) => x == y,
            (Value::StringRef(x), Value::StringRef(y)) => {
                if x == y {
                    return true;
                }
                match (self.heap.get_string(*x), self.heap.get_string(*y)) {
                    (Ok(s1), Ok(s2)) => s1 == s2,
                    _ => false,
                }
            }
            (Value::ObjectRef(x), Value::ObjectRef(y)) => x == y,
            (Value::ArrayRef(x), Value::ArrayRef(y)) => x == y,
            _ => false,
        }
    }

    fn values_less_than(&self, a: &Value, b: &Value) -> Result<bool, String> {
        match (a, b) {
            (Value::Integer(x), Value::Integer(y)) => Ok(x < y),
            (Value::Float(x), Value::Float(y)) => Ok(x < y),
            (Value::Integer(x), Value::Float(y)) => Ok((*x as f64) < *y),
            (Value::Float(x), Value::Integer(y)) => Ok(*x < (*y as f64)),
            _ => Err(format!("Invalid comparison between {:?} and {:?}", a, b)),
        }
    }

    pub fn collect_garbage(&mut self) {
        let mut roots = HashSet::new();
        for val in &self.stack.data {
            self.add_root_value(val, &mut roots);
        }
        for frame in &self.call_stack {
            self.add_root_value(&frame.closure, &mut roots);
            for (var, _) in &frame.local_variables {
                self.add_root_value(var, &mut roots);
            }
        }

        let mut marked = HashSet::new();
        let mut worklist: Vec<usize> = roots.into_iter().collect();

        while let Some(idx) = worklist.pop() {
            if marked.insert(idx) {
                if let Some(obj) = self.heap.objects.get(idx) {
                    match obj {
                        HeapObject::Object(map) => {
                            for val in map.values() {
                                if let Some(ref_idx) = self.get_heap_ref(val) {
                                    worklist.push(ref_idx);
                                }
                            }
                        }
                        HeapObject::Array(arr) => {
                            for val in arr {
                                if let Some(ref_idx) = self.get_heap_ref(val) {
                                    worklist.push(ref_idx);
                                }
                            }
                        }
                        HeapObject::Closure(c) => {
                            for &uv in &c.upvalues {
                                worklist.push(uv);
                            }
                        }
                        HeapObject::UpValue(UpValue::Closed(v)) => {
                            if let Some(ref_idx) = self.get_heap_ref(v) {
                                worklist.push(ref_idx);
                            }
                        }
                        _ => {}
                    }
                }
            }
        }

        for i in 0..self.heap.objects.len() {
            if !marked.contains(&i) && !matches!(self.heap.objects[i], HeapObject::Free) {
                self.heap.objects[i] = HeapObject::Free;
                self.heap.free_list.push(i);
            }
        }
        self.heap.allocations_since_gc = 0;
    }

    fn add_root_value(&self, val: &Value, roots: &mut HashSet<usize>) {
        if let Some(idx) = self.get_heap_ref(val) {
            roots.insert(idx);
        }
    }

    fn get_heap_ref(&self, val: &Value) -> Option<usize> {
        match val {
            Value::StringRef(idx) | Value::ObjectRef(idx) | Value::ArrayRef(idx) | Value::ByteArrayRef(idx) | Value::ClosureRef(idx) => Some(*idx),
            _ => None,
        }
    }

    fn capture_stack_trace(&mut self) {
        self.stack_trace.clear();
        for frame in &self.call_stack {
            self.stack_trace.push(StackFrame::new(
                frame.function_name.clone(),
                frame.ip,
            ));
        }
    }

    fn format_error_with_trace(&self, error: &str) -> String {
        let mut msg = format!("{}\nStack trace:", error);
        for frame in self.stack_trace.iter().rev() {
            msg.push_str(&format!("\n{}", frame.format()));
        }
        msg
    }
}

// ---- Native / built-in functions ----

/// `print(...)` — renders each argument to stdout separated by a space and
/// returns nothing.
fn native_print(vm: &mut VM, args: &[Value]) -> Result<Option<Value>, String> {
    let parts: Vec<String> = args.iter().map(|a| a.format(&vm.heap)).collect();
    println!("{}", parts.join(" "));
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assembler::assemble;

    #[test]
    fn test_basic_arithmetic() {
        let asm = "
            const 10
            const 20
            add
            halt 0
        ";
        let bc = assemble(asm).unwrap();
        let mut vm = VM::new(bc);
        assert_eq!(vm.run().unwrap(), 0);
        assert_eq!(vm.stack.pop().unwrap(), Value::Integer(30));
    }

    #[test]
    fn test_objects_and_attributes() {
        let asm = "
            newobj
            dup
            const \"name\"
            const \"ys\"
            setattr
            dup
            const \"name\"
            getattr
            halt 0
        ";
        let bc = assemble(asm).unwrap();
        let mut vm = VM::new(bc);
        assert_eq!(vm.run().unwrap(), 0);
        let val = vm.stack.pop().unwrap();
        assert!(matches!(val, Value::StringRef(_)));
        if let Value::StringRef(idx) = val {
            assert_eq!(vm.heap.get_string(idx).unwrap(), "ys");
        }
    }

    #[test]
    fn test_vm_function_calls() {
        let asm = "
            .fn func
                const 42
                ret
            .endfn
            .fn main
                call func 0
                halt 0
            .endfn
        ";
        let bc = assemble(asm).unwrap();
        let mut vm = VM::new(bc);
        assert_eq!(vm.run().unwrap(), 0);
        assert_eq!(vm.stack.pop().unwrap(), Value::Integer(42));
    }

    #[test]
    fn test_float_and_mixed_arithmetic() {
        let asm = "
            const 10
            const 3.5
            add
            const 2
            mul
            const 7
            sub
            const 4
            div
            halt 0
        ";
        let bc = assemble(asm).unwrap();
        let mut vm = VM::new(bc);
        assert_eq!(vm.run().unwrap(), 0);
        assert_eq!(vm.stack.pop().unwrap(), Value::Float(5.0));
    }

    #[test]
    fn test_string_concat() {
        let asm = "
            const \"Hello\"
            const \" World\"
            add
            halt 0
        ";
        let bc = assemble(asm).unwrap();
        let mut vm = VM::new(bc);
        assert_eq!(vm.run().unwrap(), 0);
        let val = vm.stack.pop().unwrap();
        match val {
            Value::StringRef(idx) => assert_eq!(vm.heap.get_string(idx).unwrap(), "Hello World"),
            other => panic!("expected string, got {:?}", other),
        }
    }

    #[test]
    fn test_string_equality() {
        let asm = "
            const \"abc\"
            const \"abc\"
            eq
            const \"abc\"
            const \"def\"
            eq
            add
            halt 0
        ";
        let bc = assemble(asm).unwrap();
        let mut vm = VM::new(bc);
        assert_eq!(vm.run().unwrap(), 0);
        assert_eq!(vm.stack.pop().unwrap(), Value::Integer(1));
    }

    #[test]
    fn test_bitwise_ops() {
        let asm = "
            const 12
            const 10
            and
            const 12
            const 10
            or
            const 12
            const 10
            xor
            const 0
            not
            const 1
            const 4
            shl
            const 16
            const 2
            shr
            halt 0
        ";
        let bc = assemble(asm).unwrap();
        let mut vm = VM::new(bc);
        assert_eq!(vm.run().unwrap(), 0);
        assert_eq!(vm.stack.pop().unwrap(), Value::Integer(4));
    }

    #[test]
    fn test_comparisons_and_type_mismatch() {
        // 5 == 5 => 1, 3 < 5 => 1, 1 + 1 = 2, then 7 < 3 => 0, 2 - 0 = 2
        let asm = "
            const 5
            const 5
            eq
            const 3
            const 5
            lt
            add
            const 7
            const 3
            lt
            sub
            halt 0
        ";
        let bc = assemble(asm).unwrap();
        let mut vm = VM::new(bc);
        assert_eq!(vm.run().unwrap(), 0);
        assert_eq!(vm.stack.pop().unwrap(), Value::Integer(2));

        // Mixed int/float equality is false
        let asm = "
            const 1
            const 1.0
            eq
            halt 0
        ";
        let bc = assemble(asm).unwrap();
        let mut vm = VM::new(bc);
        assert_eq!(vm.run().unwrap(), 0);
        assert_eq!(vm.stack.pop().unwrap(), Value::Integer(0));
    }

    #[test]
    fn test_control_flow_loop() {
        let asm = "
            const 0
            store 0
        loop:
            load 0
            const 10
            lt
            jz done
            load 0
            const 1
            add
            store 0
            jmp loop
        done:
            load 0
            halt 0
        ";
        let bc = assemble(asm).unwrap();
        let mut vm = VM::new(bc);
        assert_eq!(vm.run().unwrap(), 0);
        assert_eq!(vm.stack.pop().unwrap(), Value::Integer(10));
    }

    #[test]
    fn test_jz_treats_null_as_false() {
        let asm = "
            const null
            jz skip
            const 1
            halt 0
        skip:
            const 99
            halt 0
        ";
        let bc = assemble(asm).unwrap();
        let mut vm = VM::new(bc);
        assert_eq!(vm.run().unwrap(), 0);
        assert_eq!(vm.stack.pop().unwrap(), Value::Integer(99));
    }

    #[test]
    fn test_halt_exit_code() {
        let asm = "
            const 1
            halt 7
        ";
        let bc = assemble(asm).unwrap();
        let mut vm = VM::new(bc);
        assert_eq!(vm.run().unwrap(), 7);
    }

    #[test]
    fn test_nested_objects_and_missing_attr() {
        let asm = "
            newobj
            store 0
            load 0
            const \"name\"
            const \"ys\"
            setattr
            load 0
            const \"name\"
            getattr
            store 1
            load 0
            const \"missing\"
            getattr
            store 2
            load 1
            halt 0
        ";
        let bc = assemble(asm).unwrap();
        let mut vm = VM::new(bc);
        assert_eq!(vm.run().unwrap(), 0);
        let val = vm.stack.pop().unwrap();
        match val {
            Value::StringRef(idx) => assert_eq!(vm.heap.get_string(idx).unwrap(), "ys"),
            other => panic!("expected string, got {:?}", other),
        }
        let missing = vm.call_stack[0].local_variables[2].0;
        assert_eq!(missing, Value::Null);
    }

    #[test]
    fn test_function_args_and_return() {
        let asm = "
            .fn _fn_double
                load 0
                load 0
                add
                ret
            .endfn
            .fn main
                const 21
                call _fn_double 1
                halt 0
            .endfn
        ";
        let bc = assemble(asm).unwrap();
        let mut vm = VM::new(bc);
        assert_eq!(vm.run().unwrap(), 0);
        assert_eq!(vm.stack.pop().unwrap(), Value::Integer(42));
    }

    #[test]
    fn test_recursion_factorial() {
        let asm = "
            .fn fact
                load 0
                const 1
                lt
                jz recurse
                const 1
                ret
            recurse:
                load 0
                const 1
                sub
                call fact 1
                load 0
                mul
                ret
            .endfn
            .fn main
                const 5
                call fact 1
                halt 0
            .endfn
        ";
        let bc = assemble(asm).unwrap();
        let mut vm = VM::new(bc);
        assert_eq!(vm.run().unwrap(), 0);
        assert_eq!(vm.stack.pop().unwrap(), Value::Integer(120));
    }

    #[test]
    fn test_closures_capture_after_return() {
        // make() returns a closure that captures its locals 0 (10) and 1 (11).
        // After make returns, the upvalues must be closed so the inner closure
        // still sees 10 and 11 (this exercises the upvalue-closing fix).
        let asm = "
            .fn main
                closure make
                call 0
                store 0
                const 1
                const 3
                load 0
                call 2
                halt 0
            .endfn
            .fn make
                const 10
                store 0
                const 11
                store 1
                closure inner l 0 l 1
                ret
            .endfn
            .fn inner
                load 0
                load 1
                add
                store 2
                load_upvalue 0
                load_upvalue 1
                add
                load 2
                add
                ret
            .endfn
        ";
        let bc = assemble(asm).unwrap();
        let mut vm = VM::new(bc);
        assert_eq!(vm.run().unwrap(), 0);
        assert_eq!(vm.stack.pop().unwrap(), Value::Integer(25));
    }

    #[test]
    fn test_closure_shared_upvalue_store() {
        let asm = "
            .fn main
                closure counter
                call 0
                halt 0
            .endfn
            .fn counter
                const 0
                store 0
                closure inc l 0
                store 1
                closure get l 0
                store 2
                load 1
                call 0
                load 1
                call 0
                load 2
                call 0
                ret
            .endfn
            .fn inc
                load_upvalue 0
                const 1
                add
                store_upvalue 0
                ret
            .endfn
            .fn get
                load_upvalue 0
                ret
            .endfn
        ";
        let bc = assemble(asm).unwrap();
        let mut vm = VM::new(bc);
        assert_eq!(vm.run().unwrap(), 0);
        assert_eq!(vm.stack.pop().unwrap(), Value::Integer(2));
    }

    #[test]
    fn test_throw_caught_by_exception_table() {
        let asm = "
            .fn main
                .try
                    const \"boom\"
                    throw
                .endtry
                .catch
                    store 0
                    load 0
                    halt 1
                .endcatch
                halt 0
            .endfn
        ";
        let bc = assemble(asm).unwrap();
        let mut vm = VM::new(bc);
        assert_eq!(vm.run().unwrap(), 1);
        assert_eq!(
            vm.current_exception,
            Some(Exception::RuntimeError("boom".to_string()))
        );
        let val = vm.stack.pop().unwrap();
        match val {
            Value::StringRef(idx) => assert_eq!(vm.heap.get_string(idx).unwrap(), "boom"),
            other => panic!("expected string, got {:?}", other),
        }
    }

    #[test]
    fn test_division_by_zero_caught() {
        let asm = "
            .fn main
                .try
                    const 1
                    const 0
                    div
                .endtry
                .catch
                    pop
                    halt 2
                .endcatch
                halt 0
            .endfn
        ";
        let bc = assemble(asm).unwrap();
        let mut vm = VM::new(bc);
        assert_eq!(vm.run().unwrap(), 2);
        assert_eq!(vm.current_exception, Some(Exception::DivisionByZero));
    }

    #[test]
    fn test_uncaught_exception_propagates() {
        let asm = "
            .fn main
                const \"oops\"
                throw
                halt 0
            .endfn
        ";
        let bc = assemble(asm).unwrap();
        let mut vm = VM::new(bc);
        let err = vm.run().unwrap_err();
        assert!(err.contains("oops"), "error was: {}", err);
        assert!(err.contains("Stack trace"), "expected a stack trace in: {}", err);
    }

    #[test]
    fn test_exception_unwind_across_functions() {
        let asm = "
            .fn _fn_inner
                const \"from inner\"
                throw
                const null
                ret
            .endfn
            .fn _fn_outer
                call _fn_inner 0
                pop
                const null
                ret
            .endfn
            .fn main
                .try
                    call _fn_outer 0
                .endtry
                .catch
                    store 0
                    halt 5
                .endcatch
                halt 0
            .endfn
        ";
        let bc = assemble(asm).unwrap();
        let mut vm = VM::new(bc);
        assert_eq!(vm.run().unwrap(), 5);
        let caught = vm.call_stack[0].local_variables[0].0;
        match caught {
            Value::StringRef(idx) => assert_eq!(vm.heap.get_string(idx).unwrap(), "from inner"),
            other => panic!("expected string, got {:?}", other),
        }
    }

    #[test]
    fn test_stack_underflow_error() {
        let asm = "
            .fn main
                pop
                halt 0
            .endfn
        ";
        let bc = assemble(asm).unwrap();
        let mut vm = VM::new(bc);
        let err = vm.run().unwrap_err();
        assert!(err.contains("Stack underflow"), "error was: {}", err);
    }

    #[test]
    fn test_gc_frees_unreferenced_objects() {
        let asm = "
            main:
                newobj
                store 0
                newobj
                store 1
                const null
                store 1
                load 0
                halt 0
        ";
        let bc = assemble(asm).unwrap();
        let mut vm = VM::new(bc);
        assert_eq!(vm.run().unwrap(), 0);
        // Heap layout: [0] = entry closure for main, [1] = object A, [2] = object B
        assert_eq!(vm.heap.allocations_since_gc, 3);

        vm.collect_garbage();

        assert!(matches!(vm.heap.objects[0], HeapObject::Closure(_)));
        assert!(matches!(vm.heap.objects[1], HeapObject::Object(_)));
        assert!(matches!(vm.heap.objects[2], HeapObject::Free));
        assert!(vm.heap.free_list.contains(&2));
    }

    #[test]
    fn test_gc_keeps_reachable_cyclic_references() {
        let asm = "
            main:
                newobj
                store 0
                newobj
                store 1
                load 0
                const \"ref\"
                load 1
                setattr
                load 1
                const \"ref\"
                load 0
                setattr
                load 0
                halt 0
        ";
        let bc = assemble(asm).unwrap();
        let mut vm = VM::new(bc);
        assert_eq!(vm.run().unwrap(), 0);

        vm.collect_garbage();

        // Heap layout: [0] = entry closure, [1] = A, [2] = B, [3]/[4] = "ref" strings
        // A (1) is a root and B (2) is reachable via A.ref -> both survive
        assert!(matches!(vm.heap.objects[0], HeapObject::Closure(_)));
        assert!(matches!(vm.heap.objects[1], HeapObject::Object(_)));
        assert!(matches!(vm.heap.objects[2], HeapObject::Object(_)));
        // The "ref" strings were orphaned
        assert!(vm.heap.free_list.contains(&3));
        assert!(vm.heap.free_list.contains(&4));
    }

    #[test]
    fn test_gc_frees_orphaned_cycle() {
        let asm = "
            main:
                newobj
                store 0
                newobj
                store 1
                load 0
                const \"ref\"
                load 1
                setattr
                load 1
                const \"ref\"
                load 0
                setattr
                const null
                store 0
                const null
                store 1
                halt 0
        ";
        let bc = assemble(asm).unwrap();
        let mut vm = VM::new(bc);
        assert_eq!(vm.run().unwrap(), 0);

        vm.collect_garbage();

        // Heap layout: [0] = entry closure, [1] = A, [2] = B, [3]/[4] = "ref" strings
        // Both A and B are unreachable (only reference each other) -> freed
        assert!(matches!(vm.heap.objects[0], HeapObject::Closure(_)));
        assert!(vm.heap.free_list.contains(&1));
        assert!(vm.heap.free_list.contains(&2));
    }

    #[test]
    fn test_try_finally_rethrows() {
        // try with finally (no catch) → finally runs, then exception rethrows
        let asm = "
            .fn main
                .try
                    const \"boom\"
                    throw
                .endtry
                .finally
                    const 42
                    pop
                .endfinally
                halt 0
            .endfn
        ";
        let bc = assemble(asm).unwrap();
        let mut vm = VM::new(bc);
        let err = vm.run().unwrap_err();
        assert!(err.contains("boom"), "expected rethrow, got: {}", err);
    }

    #[test]
    fn test_try_catch_finally_catch_handles_then_finally_runs() {
        // try + catch + finally: catch handles, then finally runs normally,
        // then execution resumes after the block.
        let asm = "
            .fn main
                .try
                    const \"boom\"
                    throw
                .endtry
                .catch
                    store 0
                .endcatch
                .finally
                    const 99
                .endfinally
                halt 0
            .endfn
        ";
        let bc = assemble(asm).unwrap();
        let mut vm = VM::new(bc);
        assert_eq!(vm.run().unwrap(), 0);
        assert_eq!(vm.stack.pop().unwrap(), Value::Integer(99));
        // local 0 should have the caught message
        match vm.call_stack[0].local_variables.get(0).map(|v| v.0) {
            Some(Value::StringRef(idx)) => assert_eq!(vm.heap.get_string(idx).unwrap(), "boom"),
            other => panic!("expected caught string, got {:?}", other),
        }
    }

    #[test]
    fn test_nested_try_inner_finally_outer_catch() {
        // inner try with finally, outer try with catch.
        // Exception in inner body → inner finally runs (rethrows) → outer catch catches.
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
                    store 0
                    halt 7
                .endcatch
                halt 0
            .endfn
        ";
        let bc = assemble(asm).unwrap();
        let mut vm = VM::new(bc);
        assert_eq!(vm.run().unwrap(), 7);
        let caught = vm.call_stack[0].local_variables[0].0;
        match caught {
            Value::StringRef(idx) => assert_eq!(vm.heap.get_string(idx).unwrap(), "nested"),
            other => panic!("expected string, got {:?}", other),
        }
    }

    #[test]
    fn test_try_finally_then_catch_outside() {
        // Top-level try+finally, with a SEPARATE try+catch wrapping it.
        let asm = "
            .fn main
                .try
                    .try
                        const \"inner\"
                        throw
                    .endtry
                    .finally
                        const 0
                        pop
                    .endfinally
                .endtry
                .catch
                    store 0
                    halt 3
                .endcatch
                halt 0
            .endfn
        ";
        let bc = assemble(asm).unwrap();
        let mut vm = VM::new(bc);
        assert_eq!(vm.run().unwrap(), 3);
    }

    #[test]
    fn test_module_round_trip_execution() {
        let asm = "
            const 6
            const 7
            mul
            halt 0
        ";
        let bc = assemble(asm).unwrap();
        let mod1 = Module::from_bytes(&bc).unwrap();
        let bytes2 = mod1.to_bytes();
        assert_eq!(bc, bytes2);

        let mut vm = VM::new(bytes2);
        assert_eq!(vm.run().unwrap(), 0);
        assert_eq!(vm.stack.pop().unwrap(), Value::Integer(42));
    }

    #[test]
    fn test_native_print_called() {
        let asm = "
            .fn main
                const \"Hello\"
                call print 1
                halt 0
            .endfn
        ";
        let bc = assemble(asm).unwrap();
        let mut vm = VM::new(bc);
        assert_eq!(vm.run().unwrap(), 0);
    }

    #[test]
    fn test_native_print_multiple_args() {
        let asm = "
            .fn main
                const 1
                const 2
                const \"three\"
                call print 3
                halt 0
            .endfn
        ";
        let bc = assemble(asm).unwrap();
        let mut vm = VM::new(bc);
        assert_eq!(vm.run().unwrap(), 0);
    }

    #[test]
    fn test_closure_over_native_errors() {
        let asm = "
            .fn main
                closure print
                halt
            .endfn
        ";
        let bc = assemble(asm).unwrap();
        let mut vm = VM::new(bc);
        let err = vm.run().unwrap_err();
        assert!(err.contains("Cannot create closure over native function"));
    }
}