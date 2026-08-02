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

// #[derive(Debug, Copy, Clone)]
// pub enum UpValueInner {
// }

#[derive(Debug, Clone)]
pub enum UpValue {
    // pub value: Cell<UpValueInner>,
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

    pub fn new_closed(v:Value) -> Self {
        UpValue::Closed(v)
    }

    pub fn close(
        &mut self,
        value: Value,
    ) {
        *self = UpValue::Closed(value);
    }
}

#[derive(Debug, Clone)]
pub struct Closure {
    pub function_address: usize,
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
    pub closure: Value,
    pub return_address: usize,
    pub local_variables: Vec<(Value, i32)>,
    pub function_name: String,  // Name of the function for debugging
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
            _ => Err(format!("Invalid opcode: 0x{:02X}", value)),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Instruction {
    pub opcode: OpCode,
    pub operands: Vec<Value>,
}

pub struct VM {
    pub instructions: Vec<u8>,
    pub ip: usize,
    pub stack: Stack,
    pub call_stack: Vec<CallFrame>,
    pub heap: VMHeap,
    pub halted: bool,
    pub exit_code: i64,
    pub debug: bool,
    pub exception_handlers: Vec<ExceptionHandler>,
    pub current_exception: Option<Exception>,
    pub stack_trace: Vec<StackFrame>,           // Call stack for debugging
    pub function_map: HashMap<usize, String>,   // IP -> function name mapping
}

impl VM {
    pub fn make_closure(&mut self, function_address: usize, upvalues: Vec<usize>) -> Value {
        Self::make_closure0(&mut self.heap, function_address, upvalues)
    }

    pub fn make_closure0(heap:&mut VMHeap, function_address: usize, upvalues: Vec<usize>) -> Value {
        let closure_idx = heap.alloc_closure(function_address, upvalues);
        Value::ClosureRef(closure_idx)
    }

    pub fn new(instrucitons: Vec<u8>) -> Self {
        let mut heap = VMHeap::new();
        let start_ip: usize = 0;
        let start = Self::make_closure0(&mut heap, start_ip, vec![]);
        VM {
            instructions: instrucitons,
            ip: start_ip,
            stack: Stack::new(),
            call_stack: vec![CallFrame {
                closure: start,
                return_address: 0,
                local_variables: Vec::new(),
                function_name: "<__start>".to_string(),
                // upvalue_refs: vec![],
            }],
            heap: heap,
            halted: false,
            exit_code: 0,
            debug: false,
            exception_handlers: Vec::new(),
            current_exception: None,
            stack_trace: Vec::new(),
            function_map: HashMap::new(),
        }
    }

    pub fn run(&mut self) -> Result<i64, String> {
        while !self.halted && self.ip < self.instructions.len() {
            if let Err(e) = self.step() {
                // Capture stack trace
                self.capture_stack_trace();
                
                // Check if we have an exception handler
                if self.exception_handlers.is_empty() {
                    let error_with_trace = self.format_error_with_trace(&e);
                    return Err(error_with_trace);
                }
                
                // Convert error string to exception
                self.current_exception = Some(if e.starts_with("Division by zero") {
                    Exception::DivisionByZero
                } else if e.starts_with("Stack underflow") {
                    Exception::StackUnderflow
                } else {
                    Exception::RuntimeError(e.clone())
                });
                
                if self.debug {
                    println!("[VM EXCEPTION] {:?}", self.current_exception);
                }
                
                // Jump to catch handler
                if let Some(handler) = self.exception_handlers.pop() {
                    // Clean up stack to handler's level
                    while self.stack.len() > handler.stack_level {
                        let _ = self.stack.pop();
                    }
                    self.ip = handler.catch_address;
                } else {
                    let error_with_trace = self.format_error_with_trace(&e);
                    return Err(error_with_trace);
                }
            }
        }
        Ok(self.exit_code)
    }

    pub fn get_current_closure(&self) -> Result<&Closure, String> {
        let current_frame = self.call_stack.last().ok_or("No active call frame")?;
        let idx = match current_frame.closure {
            Value::ClosureRef(i) => i,
            _ => return Err("Invalid closure".to_string())
        };
        return self.heap.get_closure(idx);
    }

    pub fn step(&mut self) -> Result<(), String> {
        if self.halted {
            return Ok(());
        }

        let inst = self.nexti()?;

        if self.debug {
            println!("[VM DEBUG] IP={:<4} Op={:?} Operands={:?}", self.ip - 1, inst.opcode, inst.operands);
        }

        match inst.opcode {
            OpCode::NOP => {}
            OpCode::HALT => {
                self.halted = true;
                let code = match inst.operands[0] {
                    Value::Integer(c) => c,
                    _ => 0,
                };
                self.exit_code = code;
            }
            OpCode::CONST => {
                self.stack.push(inst.operands[0].clone());
            }
            OpCode::LOAD => {
                let idx = match inst.operands[0] {
                    Value::Integer(i) => i as usize,
                    _ => return Err("Invalid operand for LOAD".to_string()),
                };
                let current_frame = self.call_stack.last()
                    .ok_or_else(|| "No active call frame".to_string())?;
                if idx >= current_frame.local_variables.len() {
                    return Err(format!("Local variable index {} out of bounds (len {})", idx, current_frame.local_variables.len()));
                }
                self.stack.push(current_frame.local_variables[idx].0);
            }
            OpCode::STORE => {
                let idx = match inst.operands[0] {
                    Value::Integer(i) => i as usize,
                    _ => return Err("Invalid operand for STORE".to_string()),
                };
                let val = self.stack.pop()?;
                let current_frame = self.call_stack.last_mut()
                    .ok_or_else(|| "No active call frame".to_string())?;
                if idx >= current_frame.local_variables.len() {
                    current_frame.local_variables.resize(idx + 1, (val, -1));
                } else {
                    current_frame.local_variables[idx].0 = val;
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
                let addr = match inst.operands[0] {
                    Value::Integer(i) => i as usize,
                    _ => return Err("Invalid operand for JMP".to_string()),
                };
                self.ip = addr;
            }
            OpCode::JZ => {
                let addr = match inst.operands[0] {
                    Value::Integer(i) => i as usize,
                    _ => return Err("Invalid operand for JZ".to_string()),
                };
                let val = self.stack.pop()?;
                let is_zero = match val {
                    Value::Null => true,
                    Value::Integer(x) => x == 0,
                    Value::Float(x) => x == 0.0,
                    Value::Bool(x) => x == false,
                    Value::StringRef(_) => false,
                    Value::ObjectRef(_) => false,
                    Value::ArrayRef(_) => false,
                    Value::ByteArrayRef(_) => false,
                    Value::ClosureRef(_) => false,
                };
                if is_zero {
                    self.ip = addr;
                }
            }
            OpCode::CALL => {
                let closure = self.stack.pop()?; // Pop the function reference
                let addr = match closure {
                    Value::ClosureRef(idx) => {
                        let closure_obj = self.heap.get_closure(idx)?;
                        closure_obj.function_address
                    }
                    _ => return Err(format!("CALL target must be a closure, got {:?}", closure)),
                };

                let num_args = match inst.operands[0] {
                    Value::Integer(i) => i as usize,
                    _ => return Err("Invalid operand for CALL args".to_string()),
                };

                let mut args = Vec::with_capacity(num_args);
                for _ in 0..num_args {
                    args.push((self.stack.pop()?, -1));
                }
                args.reverse();

                // Lookup function name for debugging
                let function_name = self.lookup_function(addr);

                let new_frame = CallFrame {
                    closure: closure,
                    return_address: self.ip,
                    local_variables: args,
                    function_name,
                    // upvalue_refs: vec![],
                };
                self.call_stack.push(new_frame);
                self.ip = addr;
            }
            OpCode::RET => {
                if self.call_stack.len() <= 1 {
                    self.halted = true;
                } else {
                    let frame = self.call_stack.pop().unwrap();
                    let mut gc_done = false;
                    for i in frame.local_variables {
                        if i.1 >= 0 {
                            if !gc_done {
                                self.collect_garbage(); // gc first, and close upvalues
                                gc_done = true;
                            }
                            self.heap.get_upvalue_mut(i.1 as usize)?.close(i.0);

                        }
                    }

                    self.ip = frame.return_address;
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
                let catch_addr = match inst.operands[0] {
                    Value::Integer(i) => i as usize,
                    _ => return Err("Invalid operand for TRY".to_string()),
                };
                let handler = ExceptionHandler {
                    catch_address: catch_addr,
                    finally_address: None,
                    stack_level: self.stack.len(),
                };
                self.exception_handlers.push(handler);
            }
            OpCode::CATCH_POP => {
                // Pop the exception handler
                if !self.exception_handlers.is_empty() {
                    self.exception_handlers.pop();
                }
                // Push the caught exception message onto the stack
                if let Some(exc) = self.current_exception.take() {
                    let msg = exc.to_string();
                    let idx = self.heap.alloc_string(msg);
                    self.stack.push(Value::StringRef(idx));
                } else {
                    self.stack.push(Value::Null);
                }
            }
            OpCode::CLOSURE => {
                let func_addr = match inst.operands[0] {
                    Value::Integer(i) => i as usize,
                    _ => return Err("Invalid operand for CLOSURE address".to_string()),
                };
                let num_captures = inst.operands.len() - 1; // remaining are captures
                let mut upvalues = vec![];
                for i in 0..num_captures {
                    let cap = match inst.operands[1 + i] { 
                        Value::Integer(idx) => idx as u32,
                        _ => return Err("Invalid closure capture".to_string())
                    };
                    let mut idx:usize = cap as usize;
                    let mut up = false;
                    if cap & (1<<31) != 0 {
                        idx = (cap & 0x7FFFFFFF) as usize;
                        up = true;
                    }
                    if up {
                        // Upvalue capture
                        let c = self.get_current_closure()?;
                        let i = c.upvalues.get(idx).ok_or("upvalue not found")?;
                        // let uv = self.heap.get_upvalue(*i)?;
                        
                        upvalues.push(*i);
                    } else {
                        // Local variable capture
                        let frame_index = self.call_stack.len() - 1;
                        let current_frame = self.call_stack.last_mut().ok_or("No active call frame")?;
                        let lv = current_frame.local_variables.get_mut(idx).ok_or("local variable not found")?;
                        let ui: usize;
                        if lv.1 >= 0 { // already captured
                            ui = lv.1 as usize;
                        } else {
                            let uv = UpValue::new(frame_index, idx);
                            ui = self.heap.alloc_upvalue(uv);
                            lv.1 = ui as i32;
                        }
                        upvalues.push(ui);
                    }
                }
                let closure_idx = self.heap.alloc_closure(func_addr, upvalues);
                self.stack.push(Value::ClosureRef(closure_idx));
            }
            OpCode::LOAD_UPVALUE | OpCode::STORE_UPVALUE => {
                let upvalue_idx = match inst.operands[0] {
                    Value::Integer(i) => i as usize,
                    _ => return Err("Invalid operand for LOAD_UPVALUE".to_string()),
                };
                let current_frame = self.call_stack.last()
                    .ok_or_else(|| "No active call frame".to_string())?;
                let closure = match &current_frame.closure {
                    Value::ClosureRef(idx) => self.heap.get_closure(*idx)?,
                    _ => return Err("Current frame does not have a closure".to_string()),
                };
                if upvalue_idx >= closure.upvalues.len() {
                    return Err(format!("Upvalue index {} out of bounds", upvalue_idx));
                }
                let i = closure.upvalues[upvalue_idx];
                let uv = self.heap.get_upvalue_mut(i)?;
                match uv {
                    UpValue::Open { frame_index, slot_index } => {
                        let frame = self.call_stack.get_mut(*frame_index)
                            .ok_or_else(|| format!("Invalid frame index {} for upvalue", *frame_index))?;
                        if *slot_index >= frame.local_variables.len() {
                            return Err(format!("Invalid slot index {} for upvalue", *slot_index));
                        }
                        if inst.opcode == OpCode::LOAD_UPVALUE {
                            let val = frame.local_variables[*slot_index];
                            self.stack.push(val.0);
                        } else {
                            let new_val = self.stack.pop()?;
                            frame.local_variables[*slot_index].0 = new_val;
                        }
                        
                    }
                    UpValue::Closed(v) => {
                        if inst.opcode == OpCode::LOAD_UPVALUE {
                            self.stack.push(*v);
                        } else {
                            let new_val = self.stack.pop()?;
                            uv.close(new_val);
                        }
                    }
                };
            }
        }

        self.maybe_gc();

        Ok(())
    }

    pub fn nexti(&mut self) -> Result<Instruction, String> {
        if self.ip >= self.instructions.len() {
            return Err("Unexpected end of instructions".to_string());
        }
        let opcode_byte = self.instructions[self.ip];
        self.ip += 1;

        let opcode = OpCode::try_from(opcode_byte)?;

        let operands = match opcode {
            OpCode::NOP | OpCode::POP | OpCode::ADD | OpCode::SUB |
            OpCode::MUL | OpCode::DIV | OpCode::EQ | OpCode::LT |
            OpCode::RET | OpCode::DUP | OpCode::NEW_OBJ |
            OpCode::GET_ATTR | OpCode::SET_ATTR |
            OpCode::AND | OpCode::OR | OpCode::XOR | OpCode::NOT |
            OpCode::SHL | OpCode::SHR | OpCode::THROW | OpCode::CATCH_POP => {
                vec![]
            }
            OpCode::CLOSURE => {
                let addr_bytes = self.read_bytes::<8>()?;
                let addr = u64::from_le_bytes(addr_bytes);
                let num_captures_bytes = self.read_bytes::<4>()?;
                let num_captures = u32::from_le_bytes(num_captures_bytes);
                let mut operands = vec![];
                operands.push(Value::Integer(addr as i64));
                // let mut upvalues: Vec<UpValue> = Vec::new();
                for _ in 0..num_captures {
                    let bcap = self.read_bytes::<4>()?;
                    let cap = u32::from_le_bytes(bcap);
                    operands.push(Value::Integer(cap as i64));
                }
                operands
            }
            OpCode::TRY => {
                let addr_bytes = self.read_bytes::<8>()?;
                let addr = u64::from_le_bytes(addr_bytes);
                vec![Value::Integer(addr as i64)]
            }
            OpCode::HALT => {
                let code_byte = self.read_bytes::<1>()?[0];
                vec![Value::Integer(code_byte as i64)]
            }
            OpCode::CONST => {
                if self.ip >= self.instructions.len() {
                    return Err("Missing const type tag".to_string());
                }
                let type_tag = self.instructions[self.ip];
                self.ip += 1;

                let val = match type_tag {
                    0x00 => Value::Null,
                    0x01 => {
                        let bytes = self.read_bytes::<8>()?;
                        Value::Integer(i64::from_le_bytes(bytes))
                    }
                    0x02 => {
                        let bytes = self.read_bytes::<8>()?;
                        Value::Float(f64::from_le_bytes(bytes))
                    }
                    0x03 => {
                        let bytes = self.read_bytes::<1>()?;
                        let bool_val = bytes[0] != 0;
                        Value::Bool(bool_val)
                    }
                    0x04 => {
                        let len_bytes = self.read_bytes::<4>()?;
                        let len = u32::from_le_bytes(len_bytes) as usize;
                        if self.ip + len > self.instructions.len() {
                            return Err(format!("String operand out of bounds: length {}, remaining {}", len, self.instructions.len() - self.ip));
                        }
                        let s_bytes = &self.instructions[self.ip..self.ip + len];
                        self.ip += len;
                        let s = std::str::from_utf8(s_bytes)
                            .map_err(|e| format!("Invalid UTF-8 string: {}", e))?;
                        let idx = self.heap.alloc_string(s.to_string());
                        Value::StringRef(idx)
                    }
                    _ => return Err(format!("Unknown const type tag 0x{:02x} at ip {}", type_tag, self.ip - 1)),
                };
                vec![val]
            }
            OpCode::LOAD | OpCode::STORE => {
                let idx_bytes = self.read_bytes::<4>()?;
                let idx = u32::from_le_bytes(idx_bytes);
                vec![Value::Integer(idx as i64)]
            }
            OpCode::JMP | OpCode::JZ => {
                let addr_bytes = self.read_bytes::<8>()?;
                let addr = u64::from_le_bytes(addr_bytes);
                vec![Value::Integer(addr as i64)]
            }
            OpCode::CALL => {
                let num_args_bytes = self.read_bytes::<4>()?;
                let num_args = u32::from_le_bytes(num_args_bytes);
                vec![Value::Integer(num_args as i64)]
            }
            OpCode::LOAD_UPVALUE | OpCode::STORE_UPVALUE => {
                let idx_bytes = self.read_bytes::<4>()?;
                let idx = u32::from_le_bytes(idx_bytes);
                vec![Value::Integer(idx as i64)]
            }
        };

        Ok(Instruction { opcode, operands })
    }

    fn read_bytes<const N: usize>(&mut self) -> Result<[u8; N], String> {
        if self.ip + N > self.instructions.len() {
            return Err(format!("Unexpected end of instruction reading {} bytes at ip {}", N, self.ip));
        }
        let mut bytes = [0u8; N];
        bytes.copy_from_slice(&self.instructions[self.ip..self.ip + N]);
        self.ip += N;
        Ok(bytes)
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
            (Value::Integer(x), Value::Float(y)) => *x as f64 == *y,
            (Value::Float(x), Value::Integer(y)) => *x == *y as f64,
            _ => false,
        }
    }

    fn values_less_than(&self, a: &Value, b: &Value) -> Result<bool, String> {
        match (a, b) {
            (Value::Integer(x), Value::Integer(y)) => Ok(x < y),
            (Value::Float(x), Value::Float(y)) => Ok(x < y),
            (Value::Integer(x), Value::Float(y)) => Ok((*x as f64) < *y),
            (Value::Float(x), Value::Integer(y)) => Ok(*x < (*y as f64)),
            (Value::Bool(x), Value::Bool(y)) => Ok(x < y),
            (Value::StringRef(x), Value::StringRef(y)) => {
                let s1 = self.heap.get_string(*x)?;
                let s2 = self.heap.get_string(*y)?;
                Ok(s1 < s2)
            }
            _ => Err(format!("Cannot compare {:?} < {:?}", a, b)),
        }
    }

    pub fn maybe_gc(&mut self) {
        if self.heap.allocations_since_gc >= self.heap.gc_threshold {
            self.collect_garbage();
        }
    }

    pub fn collect_garbage(&mut self) {
        let mut marked = HashSet::new();

        // 1. Mark roots from stack
        for val in &self.stack.data {
            self.mark_value(val, &mut marked);
        }

        // 2. Mark roots from call stack
        for frame in &self.call_stack {
            for val in &frame.local_variables {
                self.mark_value(&val.0, &mut marked);
            }
        }

        // 3. Sweep
        let mut collected = 0;
        let mut remaining = 0;

        for idx in 0..self.heap.objects.len() {
            match &self.heap.objects[idx] {
                HeapObject::Free => {}
                _ => {
                    if !marked.contains(&idx) {
                        self.heap.objects[idx] = HeapObject::Free;
                        self.heap.free_list.push(idx);
                        collected += 1;
                    } else {
                        remaining += 1;
                    }
                }
            }
        }

        self.heap.allocations_since_gc = 0;
        self.heap.gc_threshold = std::cmp::max(10, remaining * 2);

        if self.debug {
            println!("[GC] Collected {} objects, {} remaining. Next GC threshold: {}", collected, remaining, self.heap.gc_threshold);
        }
    }

    fn mark_value(&self, val: &Value, marked: &mut HashSet<usize>) {
        match val {
            Value::ObjectRef(idx) => {
                if marked.insert(*idx) {
                    if let Some(HeapObject::Object(map)) = self.heap.objects.get(*idx) {
                        for child_val in map.values() {
                            self.mark_value(child_val, marked);
                        }
                    }
                }
            }
            Value::StringRef(idx) => {
                marked.insert(*idx);
            }
            Value::ByteArrayRef(idx) => {
                marked.insert(*idx);
            }
            Value::ClosureRef(idx) => {
                if marked.insert(*idx) {
                    if let Some(HeapObject::Closure(closure)) = self.heap.objects.get(*idx) {
                        for i in &closure.upvalues {
                            marked.insert(*i);
                            let uv = self.heap.get_upvalue(*i).unwrap();
                            if let UpValue::Closed(v) = uv {
                                self.mark_value(&v, marked);
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }

    /// Capture the current call stack into a stack trace for debugging
    pub fn capture_stack_trace(&mut self) {
        self.stack_trace.clear();
        
        // Add frames from call stack (excluding the implicit main frame)
        for (i, frame) in self.call_stack.iter().enumerate() {
            if i > 0 || frame.function_name != "<main>" {  // Skip implicit main if at start
                self.stack_trace.push(StackFrame::new(
                    frame.function_name.clone(),
                    frame.return_address,
                ));
            }
        }
    }

    /// Format an error message with stack trace information
    pub fn format_error_with_trace(&self, error: &str) -> String {
        let mut result = format!("{}\n", error);
        
        if !self.stack_trace.is_empty() {
            result.push_str("Stack trace:\n");
            for frame in self.stack_trace.iter().rev() {
                result.push_str(&frame.format());
                result.push('\n');
            }
        }
        
        result.trim().to_string()
    }

    /// Get formatted stack trace as a string
    pub fn get_stack_trace_string(&self) -> String {
        if self.stack_trace.is_empty() {
            return "Stack trace (empty)\n".to_string();
        }
        
        let mut result = String::from("Stack trace:\n");
        for frame in self.stack_trace.iter().rev() {
            result.push_str(&frame.format());
            result.push('\n');
        }
        
        result
    }

    /// Register a function at a given instruction pointer for debugging
    pub fn register_function(&mut self, ip: usize, name: String) {
        self.function_map.insert(ip, name);
    }

    /// Lookup function name by instruction pointer
    pub fn lookup_function(&self, ip: usize) -> String {
        self.function_map
            .get(&ip)
            .cloned()
            .unwrap_or_else(|| format!("<fn at 0x{:x}>", ip))
    }
}
mod tests {
    use super::*;

    #[test]
    fn test_basic_arithmetic() {
        // CONST 5, CONST 10, ADD, HALT
        let bytecode = vec![
            0x01, 0x01, 0x05, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, // CONST Integer 5
            0x01, 0x01, 0x0A, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, // CONST Integer 10
            0x05, // ADD
            0x0F, 0x00, // HALT 0
        ];
        let mut vm = VM::new(bytecode);
        assert_eq!(vm.run().unwrap(), 0);
        assert_eq!(vm.stack.pop().unwrap(), Value::Integer(15));
    }

    #[test]
    fn test_type_coercion() {
        // CONST 5, CONST 2.5, ADD, HALT
        let mut bytecode = vec![
            0x01, 0x01, 0x05, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, // CONST Integer 5
            0x01, 0x02, // CONST Float 2.5
        ];
        let float_bytes = 2.5f64.to_le_bytes();
        bytecode.extend_from_slice(&float_bytes);
        bytecode.extend_from_slice(&[0x05, 0x0F, 0x00]); // ADD, HALT 0

        let mut vm = VM::new(bytecode);
        assert_eq!(vm.run().unwrap(), 0);
        assert_eq!(vm.stack.pop().unwrap(), Value::Float(7.5));
    }

    #[test]
    fn test_objects_and_attributes() {
        // NEW_OBJ, DUP, CONST "name", CONST "ys", SET_ATTR, CONST "name", GET_ATTR, HALT
        // Let's assemble this manually:
        // NEW_OBJ -> 0x11
        // DUP -> 0x10
        // CONST String "name" -> 0x01, 0x04, 0x04, 0x00, 0x00, 0x00, 'n', 'a', 'm', 'e'
        // CONST String "ys" -> 0x01, 0x04, 0x02, 0x00, 0x00, 0x00, 'y', 's'
        // SET_ATTR -> 0x13
        // DUP -> 0x10 (duplicate object again)
        // CONST String "name" -> 0x01, 0x04, 0x04, 0x00, 0x00, 0x00, 'n', 'a', 'm', 'e'
        // GET_ATTR -> 0x12
        // HALT -> 0x0F
        let bytecode = vec![
            0x11, // NEW_OBJ
            0x10, // DUP
            0x01, 0x04, 0x04, 0x00, 0x00, 0x00, b'n', b'a', b'm', b'e', // CONST "name"
            0x01, 0x04, 0x02, 0x00, 0x00, 0x00, b'y', b's',             // CONST "ys"
            0x13, // SET_ATTR
            0x10, // DUP
            0x01, 0x04, 0x04, 0x00, 0x00, 0x00, b'n', b'a', b'm', b'e', // CONST "name"
            0x12, // GET_ATTR
            0x0F, 0x00, // HALT 0
        ];
        let mut vm = VM::new(bytecode);
        assert_eq!(vm.run().unwrap(), 0);
        
        let val = vm.stack.pop().unwrap(); // Get value of "name" attribute
        assert!(matches!(val, Value::StringRef(_)));
        let str_idx = match val {
            Value::StringRef(idx) => idx,
            _ => unreachable!(),
        };
        assert_eq!(vm.heap.get_string(str_idx).unwrap(), "ys");
    }

    #[test]
    fn test_garbage_collector_cycles() {
        let mut vm = VM::new(vec![]);
        
        // Allocate two objects: A and B
        let a_idx = vm.heap.alloc_object();
        let b_idx = vm.heap.alloc_object();
        
        // Make A point to B, and B point to A
        vm.heap.get_object_mut(a_idx).unwrap().insert("ref".to_string(), Value::ObjectRef(b_idx));
        vm.heap.get_object_mut(b_idx).unwrap().insert("ref".to_string(), Value::ObjectRef(a_idx));
        
        // Push Object A to stack, making both reachable
        vm.stack.push(Value::ObjectRef(a_idx));
        
        // Run GC. Since A is on the stack (a root), both A and B are reachable and should NOT be collected
        vm.collect_garbage();
        assert!(matches!(vm.heap.objects[a_idx], HeapObject::Object(_)));
        assert!(matches!(vm.heap.objects[b_idx], HeapObject::Object(_)));
        
        // Now pop A from stack. They are now an isolated cycle with no roots pointing to them.
        vm.stack.pop().unwrap();
        
        // Run GC. They should be collected!
        vm.collect_garbage();
        assert!(matches!(vm.heap.objects[a_idx], HeapObject::Free));
        assert!(matches!(vm.heap.objects[b_idx], HeapObject::Free));
        
        // The free list should now contain both indices
        assert!(vm.heap.free_list.contains(&a_idx));
        assert!(vm.heap.free_list.contains(&b_idx));
    }

    #[test]
    fn test_vm_function_calls() {
        use crate::assembler::assemble;

        // Test 1: Basic function call and return, no arguments
        let asm = "
            jmp main
            func:
                const 42
                ret
            main:
                call func 0
                halt 0
        ";
        let bytecode = assemble(asm).unwrap();
        let mut vm = VM::new(bytecode);
        assert_eq!(vm.run().unwrap(), 0);
        assert_eq!(vm.stack.pop().unwrap(), Value::Integer(42));

        // Test 2: Function call with arguments
        let asm = "
            jmp main
            add_two:
                load 0
                load 1
                add
                ret
            main:
                const 10
                const 20
                call add_two 2
                halt 5
        ";
        let bytecode = assemble(asm).unwrap();
        let mut vm = VM::new(bytecode);
        assert_eq!(vm.run().unwrap(), 5);
        assert_eq!(vm.stack.pop().unwrap(), Value::Integer(30));

        // Test 3: Recursive function (factorial)
        let asm = "
            jmp main
            fact:
                load 0
                const 1
                lt
                jz recurse
                const 1
                ret
            recurse:
                load 0
                load 0
                const 1
                sub
                call fact 1
                mul
                ret
            main:
                const 5
                call fact 1
                halt 42
        ";
        let bytecode = assemble(asm).unwrap();
        let mut vm = VM::new(bytecode);
        assert_eq!(vm.run().unwrap(), 42);
        assert_eq!(vm.stack.pop().unwrap(), Value::Integer(120));

        // Test 4: Local variable isolation
        let asm = "
            jmp main
            inner:
                const 99
                store 0
                ret
            outer:
                const 10
                store 0
                call inner 0
                load 0
                ret
            main:
                call outer 0
                halt 0
        ";
        let bytecode = assemble(asm).unwrap();
        let mut vm = VM::new(bytecode);
        assert_eq!(vm.run().unwrap(), 0);
        assert_eq!(vm.stack.pop().unwrap(), Value::Integer(10));

        // Test 5: Nested calls (A -> B -> C)
        let asm = "
            jmp main
            func_c:
                const 3
                ret
            func_b:
                call func_c 0
                const 2
                add
                ret
            func_a:
                call func_b 0
                const 1
                add
                ret
            main:
                call func_a 0
                halt 7
        ";
        let bytecode = assemble(asm).unwrap();
        let mut vm = VM::new(bytecode);
        assert_eq!(vm.run().unwrap(), 7);
        assert_eq!(vm.stack.pop().unwrap(), Value::Integer(6));

        // Test 6: Stack underflow on call
        let asm = "
            jmp main
            func:
                ret
            main:
                call func 1
                halt 0
        ";
        let bytecode = assemble(asm).unwrap();
        let mut vm = VM::new(bytecode);
        assert!(vm.run().is_err());
    }

    #[test]
    fn test_bitwise_ops() {
        use crate::assembler::assemble;

        let asm = "
            const 5      # 0101
            const 3      # 0011
            and          # 0001 (1)
            
            const 5      # 0101
            const 3      # 0011
            or           # 0111 (7)
            
            const 5      # 0101
            const 3      # 0011
            xor          # 0110 (6)
            
            const 5
            not          # !5 = -6
            
            const 2
            const 3
            shl          # 2 << 3 = 16
            
            const 16
            const 2
            shr          # 16 >> 2 = 4
            
            halt 0
        ";
        let bytecode = assemble(asm).unwrap();
        let mut vm = VM::new(bytecode);
        assert_eq!(vm.run().unwrap(), 0);
        
        assert_eq!(vm.stack.pop().unwrap(), Value::Integer(4));   // shr result
        assert_eq!(vm.stack.pop().unwrap(), Value::Integer(16));  // shl result
        assert_eq!(vm.stack.pop().unwrap(), Value::Integer(-6));  // not result
        assert_eq!(vm.stack.pop().unwrap(), Value::Integer(6));   // xor result
        assert_eq!(vm.stack.pop().unwrap(), Value::Integer(7));   // or result
        assert_eq!(vm.stack.pop().unwrap(), Value::Integer(1));   // and result
    }
}