use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Null,
    Integer(i64),
    Float(f64),
    Bool(bool),
    StringRef(usize), // Index into Heap
    ObjectRef(usize), // Index into Heap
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
        }
    }
}

#[derive(Debug, Clone)]
pub enum HeapObject {
    Free,
    String(String),
    Object(HashMap<String, Value>),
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

    pub fn alloc_string(&mut self, s: String) -> usize {
        self.alloc(HeapObject::String(s))
    }

    pub fn alloc_object(&mut self) -> usize {
        self.alloc(HeapObject::Object(HashMap::new()))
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

    pub fn get_string(&self, idx: usize) -> Result<&str, String> {
        match self.objects.get(idx) {
            Some(HeapObject::String(s)) => Ok(s.as_str()),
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
    pub return_address: usize,
    pub local_variables: Vec<Value>,
}

#[allow(non_camel_case_types)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpCode {
    NOP,
    CONST,
    LOAD,
    STORE,
    POP,
    ADD,
    SUB,
    MUL,
    DIV,
    EQ,
    LT,
    CALL,
    RET,
    JZ,
    JMP,
    HALT,
    DUP,
    NEW_OBJ,
    GET_ATTR,
    SET_ATTR,
    AND,
    OR,
    XOR,
    NOT,
    SHL,
    SHR,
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
}

impl VM {
    pub fn new(instructions: Vec<u8>) -> Self {
        VM {
            instructions,
            ip: 0,
            stack: Stack::new(),
            call_stack: vec![CallFrame {
                return_address: 0,
                local_variables: Vec::new(),
            }],
            heap: VMHeap::new(),
            halted: false,
            exit_code: 0,
            debug: false,
        }
    }

    pub fn run(&mut self) -> Result<i64, String> {
        while !self.halted && self.ip < self.instructions.len() {
            self.step()?;
        }
        Ok(self.exit_code)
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
                self.stack.push(current_frame.local_variables[idx].clone());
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
                    current_frame.local_variables.resize(idx + 1, Value::Null);
                }
                current_frame.local_variables[idx] = val;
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
                };
                if is_zero {
                    self.ip = addr;
                }
            }
            OpCode::CALL => {
                let addr = match inst.operands[0] {
                    Value::Integer(i) => i as usize,
                    _ => return Err("Invalid operand for CALL address".to_string()),
                };
                let num_args = match inst.operands[1] {
                    Value::Integer(i) => i as usize,
                    _ => return Err("Invalid operand for CALL args".to_string()),
                };

                let mut args = Vec::with_capacity(num_args);
                for _ in 0..num_args {
                    args.push(self.stack.pop()?);
                }
                args.reverse();

                let new_frame = CallFrame {
                    return_address: self.ip,
                    local_variables: args,
                };
                self.call_stack.push(new_frame);
                self.ip = addr;
            }
            OpCode::RET => {
                if self.call_stack.len() <= 1 {
                    self.halted = true;
                } else {
                    let frame = self.call_stack.pop().unwrap();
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

        let opcode = match opcode_byte {
            0x00 => OpCode::NOP,
            0x01 => OpCode::CONST,
            0x02 => OpCode::LOAD,
            0x03 => OpCode::STORE,
            0x04 => OpCode::POP,
            0x05 => OpCode::ADD,
            0x06 => OpCode::SUB,
            0x07 => OpCode::MUL,
            0x08 => OpCode::DIV,
            0x09 => OpCode::EQ,
            0x0A => OpCode::LT,
            0x0B => OpCode::CALL,
            0x0C => OpCode::RET,
            0x0D => OpCode::JZ,
            0x0E => OpCode::JMP,
            0x0F => OpCode::HALT,
            0x10 => OpCode::DUP,
            0x11 => OpCode::NEW_OBJ,
            0x12 => OpCode::GET_ATTR,
            0x13 => OpCode::SET_ATTR,
            0x14 => OpCode::AND,
            0x15 => OpCode::OR,
            0x16 => OpCode::XOR,
            0x17 => OpCode::NOT,
            0x18 => OpCode::SHL,
            0x19 => OpCode::SHR,
            _ => return Err(format!("Unknown opcode byte 0x{:02x} at ip {}", opcode_byte, self.ip - 1)),
        };

        let operands = match opcode {
            OpCode::NOP | OpCode::POP | OpCode::ADD | OpCode::SUB |
            OpCode::MUL | OpCode::DIV | OpCode::EQ | OpCode::LT |
            OpCode::RET | OpCode::DUP | OpCode::NEW_OBJ |
            OpCode::GET_ATTR | OpCode::SET_ATTR |
            OpCode::AND | OpCode::OR | OpCode::XOR | OpCode::NOT |
            OpCode::SHL | OpCode::SHR => {
                vec![]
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
                let addr_bytes = self.read_bytes::<8>()?;
                let addr = u64::from_le_bytes(addr_bytes);
                let num_args_bytes = self.read_bytes::<4>()?;
                let num_args = u32::from_le_bytes(num_args_bytes);
                vec![Value::Integer(addr as i64), Value::Integer(num_args as i64)]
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
                self.mark_value(val, &mut marked);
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
            _ => {}
        }
    }
}

#[cfg(test)]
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