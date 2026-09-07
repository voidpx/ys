use std::{cell::UnsafeCell, collections::{HashMap, HashSet, VecDeque}, sync::{Arc, Mutex, RwLock, atomic::{AtomicBool, AtomicI64, AtomicU64}}, thread::{self, JoinHandle}};
use crate::{module::*, vm};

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

pub enum ErrorKind {
    RuntimeError,
    TypeError,
    ReferenceError,
    DivisionByZero,
    StackUnderflow,
    NullPointer,
}

pub struct Error {
    pub kind: ErrorKind,
    pub msg: String,
    pub trace: Vec<StackTraceItem>
}

pub struct StackTraceItem {
    pub module_idx: isize, // -1 means native
    pub func_idx: isize,
    pub source_line: Option<u32> 
}

/// Stack frame information for debugging
#[derive(Debug, Clone)]
pub struct StackFrame {
    pub function_name: String,
    pub instruction_pointer: usize,
    pub source_line: Option<u32>,
}

impl StackFrame {
    pub fn new(function_name: String, instruction_pointer: usize, source_line: Option<u32>) -> Self {
        StackFrame {
            function_name,
            instruction_pointer,
            source_line,
        }
    }

    pub fn format(&self) -> String {
        if let Some(line) = self.source_line {
            format!("  at {}() [line {}]", self.function_name, line)
        } else {
            format!("  at {}() [ip: 0x{:x}]", self.function_name, self.instruction_pointer)
        }
    }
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
    ModuleRef(usize), // Index into vm loaded modules
    RangeRef(usize), // Index into Heap (Range object)
    IteratorRef(usize), // Index into Heap (Iterator object)
}

impl Value {

    // pub fn copy_to(&self, from: &VMHeap, to: &mut VMHeap) -> Result<Value, String> {
    //     let v = match self {
    //         Value::Null => Value::Null,
    //         Value::Integer(i) => Value::Integer(*i),
    //         Value::Float(f) => Value::Float(*f),
    //         Value::Bool(b) => Value::Bool(*b),
    //         Value::StringRef(idx) => {
    //             let s = from.get_string(*idx)?.clone();
    //             let new_idx = to.alloc_string(s);
    //             Value::StringRef(new_idx)
    //         },
    //         Value::ObjectRef(idx) => {
    //             let obj = from.get_object(*idx)?.clone();
    //             let new_idx = to.alloc_object(;)
    //             let new_obj = to.get_object_mut(new_idx)?;
    //             *new_obj = obj;
    //             Value::ObjectRef(new_idx)

    //         },
    //         Value::ArrayRef(idx) => {
    //             let array = from.get_array(*idx)?.clone();
    //             let new_idx = to.alloc_array(array);
    //             Value::ArrayRef(new_idx)
    //         },
    //         Value::ByteArrayRef(idx) => Value::ByteArrayRef(*idx),
    //         Value::ClosureRef(idx) => Value::ClosureRef(*idx),
    //         Value::ModuleRef(idx) => Value::ModuleRef(*idx),
    //     }
    // }
  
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
            Value::ModuleRef(idx) => {
                format!("<module at {}>", idx)
            }
            Value::RangeRef(idx) => {
                match heap.get_range(*idx) {
                    Ok(r) => {
                        if r.is_empty() {
                            // Canonical empty renders as an empty exclusive range.
                            "0..0".to_string()
                        } else {
                            // Render the element set canonically (ascending), using
                            // `..=` when the range is inclusive so the trailing
                            // number is never one past the last included value.
                            let descending = r.step < 0;
                            let (lo, hi) = if descending {
                                (r.last, r.first) // set bounds, order-independent
                            } else {
                                (r.first, r.last)
                            };
                            let body = if r.inclusive {
                                format!("{}..={}", lo, hi)
                            } else {
                                format!("{}..{}", lo, hi + 1)
                            };
                            if descending {
                                format!("({}).rev()", body)
                            } else {
                                body
                            }
                        }
                    }
                    Err(_) => format!("RangeRef(<invalid index {}>)", idx),
                }
            }
            Value::IteratorRef(idx) => {
                format!("<iterator at {}>", idx)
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

    pub fn close(&mut self, value: Value) {
        *self = UpValue::Closed(value);
    }
}

#[derive(Debug, Clone)]
pub struct Closure {
    pub module_idx: usize,   // Index into VM.modules
    pub func_idx: usize, // Index into Module.functions
    pub upvalues: Vec<usize>,
}

/// A canonical integer range. It yields `first, first+step, ...` for as long as
/// the current value is inside `first..=last` (inclusive of `last`). `step` is
/// +1 (ascending) or -1 (descending). `inclusive` records whether the range was
/// written with `..=` (true) or `..` (false) so values can be displayed
/// faithfully. `RangeValue::EMPTY` has no elements.
#[derive(Debug, Clone, Copy)]
pub struct RangeValue {
    pub first: i64,
    pub last: i64,
    pub step: i64,
    pub inclusive: bool,
}

impl RangeValue {
    pub const EMPTY: RangeValue = RangeValue { first: 0, last: -1, step: 1, inclusive: false };

    /// `start .. end` (exclusive upper bound).
    pub fn new_exclusive(start: i64, end: i64) -> Self {
        if start < end {
            RangeValue { first: start, last: end - 1, step: 1, inclusive: false }
        } else {
            Self::EMPTY
        }
    }

    /// `start ..= end` (inclusive upper bound).
    pub fn new_inclusive(start: i64, end: i64) -> Self {
        if start <= end {
            RangeValue { first: start, last: end, step: 1, inclusive: true }
        } else {
            Self::EMPTY
        }
    }

    /// Reversed copy (empty ranges stay empty).
    pub fn reversed(&self) -> Self {
        if self.is_empty() {
            return Self::EMPTY;
        }
        RangeValue {
            first: self.last,
            last: self.first,
            step: -self.step,
            inclusive: self.inclusive,
        }
    }

    pub fn is_empty(&self) -> bool {
        if self.step > 0 { self.last < self.first } else { self.last > self.first }
    }

    /// Is `pos` a value we should still yield?
    pub fn in_range(&self, pos: i64) -> bool {
        if self.step > 0 { pos <= self.last } else { pos >= self.last }
    }
}

/// Runtime iterator over an iterable (array / string / range / object).
/// The source is kept as a `Value`; `pos` is the next element index for
/// arrays/strings/objects, or the next integer to yield for ranges.
#[derive(Debug, Clone)]
pub struct IteratorValue {
    pub source: Value,
    pub pos: i64,
    /// Snapshot of keys when iterating an object (`for k, v in obj`).
    pub keys: Vec<String>,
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
    Module(Module),
    Range(RangeValue),
    Iterator(IteratorValue),
}

// ── Coroutine types ──
pub type CoroutineId = u64;

#[derive(Debug, Clone)]
pub struct Coroutine {
    pub id: CoroutineId,
    pub call_stack: Vec<CallFrame>,
    pub operand_stack: Vec<Value>,
    pub completed: bool,
    pub result: Value,
}

#[derive(Debug, Clone, Default)]
pub struct CoroutineManager {
    pub next_id: CoroutineId,
    pub coroutines: HashMap<CoroutineId, Coroutine>,
    pub run_queue: VecDeque<CoroutineId>,
}

impl CoroutineManager {
    pub fn new() -> Self {
        CoroutineManager { next_id: 1, coroutines: HashMap::new(), run_queue: VecDeque::new() }
    }
    pub fn spawn(&mut self, coroutine: Coroutine) -> CoroutineId {
        let id = self.next_id;
        self.next_id += 1;
        self.coroutines.insert(id, coroutine);
        self.run_queue.push_back(id);
        id
    }
    pub fn enqueue(&mut self, id: CoroutineId) {
        if self.coroutines.contains_key(&id) {
            self.run_queue.push_back(id);
        }
    }
    pub fn has_runnable(&self) -> bool {
        self.run_queue.iter().any(|id| {
            self.coroutines.get(id).map_or(false, |co| !co.completed)
        })
    }
}

pub struct Heap {
    lock: RwLock<()>,
    pub objects: UnsafeCell<Vec<HeapObject>>,
    pub free_list: UnsafeCell<Vec<usize>>,
    pub allocations_since_gc: AtomicU64,
    pub gc_threshold: AtomicU64,
}
    
unsafe impl Sync for Heap {}

impl Heap {

    pub fn new () -> Self {
        Heap {
            lock: RwLock::new(()),
            objects: UnsafeCell::new(Vec::new()),
            free_list: UnsafeCell::new(Vec::new()),
            allocations_since_gc: AtomicU64::new(0),
            gc_threshold: AtomicU64::new(10),
        }
    }

    pub fn alloc_upvalue(&self, s: UpValue) -> usize {
        self.alloc(HeapObject::UpValue(s))
    }

    pub fn alloc_string(&self, s: String) -> usize {
        self.alloc(HeapObject::String(s))
    }

    pub fn alloc_object(&self) -> usize {
        self.alloc(HeapObject::Object(HashMap::new()))
    }

    pub fn alloc_array(&self, array: Vec<Value>) -> usize {
        self.alloc(HeapObject::Array(array))
    }

    pub fn alloc_byte_array(&self, bytes: Vec<u8>) -> usize {
        self.alloc(HeapObject::ByteArray(bytes))
    }

    pub fn alloc_closure(&self, closure: Closure) -> usize {
        self.alloc(HeapObject::Closure(closure))
    }

    pub fn alloc_module(&self, module: Module) -> usize {
        self.alloc(HeapObject::Module(module))
    }

    fn alloc(&self, obj: HeapObject) -> usize {
        let _lock = self.lock.write().unwrap();
        let objects = unsafe { &mut *self.objects.get() };
        let free_list = unsafe { &mut *self.free_list.get() };
        self.allocations_since_gc.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        if let Some(idx) = free_list.pop() {
            objects[idx] = obj;
            idx
        } else {
            let idx = objects.len();
            objects.push(obj);
            idx
        }
    }

    fn get_heap_object(&self, idx: usize) -> Result<&mut HeapObject, String> {
        unsafe { &mut *self.objects.get() }.get_mut(idx).ok_or_else(|| format!("Heap index {} is out of bounds", idx))
    }
    

    pub fn get_upvalue(&self, idx: usize) -> Result<&mut UpValue, String> {
        match self.get_heap_object(idx)? {
            HeapObject::UpValue(s) => Ok(s),
            _ => Err(format!("Heap index {} is not an UpValue", idx)),
        }
    }

    pub fn get_string(&self, idx: usize) -> Result<&mut String, String> {
        match self.get_heap_object(idx)? {
            HeapObject::String(s) => Ok(s),
            _ => Err(format!("Heap index {} is not a String", idx)),
        }
    }

    pub fn get_string_mut(&mut self, idx: usize) -> Result<&mut String, String> {
        match self.get_heap_object(idx)? {
            HeapObject::String(s) => Ok(s),
            _ => Err(format!("Heap index {} is not a String", idx)),
        }
    }

    pub fn get_object(&self, idx: usize) -> Result<&mut HashMap<String, Value>, String> {
        match self.get_heap_object(idx)? {
            HeapObject::Object(map) => Ok(map),
            _ => Err(format!("Heap index {} is not an Object", idx)),
        }
    }

    pub fn get_byte_array(&self, idx: usize) -> Result<&mut Vec<u8>, String> {
        match self.get_heap_object(idx)? {
            HeapObject::ByteArray(bytes) => Ok(bytes),
            _ => Err(format!("Heap index {} is not a ByteArray", idx)),
        }
    }

    pub fn get_array(&self, idx: usize) -> Result<&mut Vec<Value>, String> {
        match self.get_heap_object(idx)? {
            HeapObject::Array(array) => Ok(array),
            _ => Err(format!("Heap index {} is not an Array", idx)),
        }
    }

    pub fn get_closure(&self, idx: usize) -> Result<&mut Closure, String> {
        match self.get_heap_object(idx)? {
            HeapObject::Closure(closure) => Ok(closure),
            _ => Err(format!("Heap index {} is not a Closure", idx)),
        }
    }

    // pub fn get_module(&self, idx: usize) -> Result<&Module, String> {
    //     match self.objects.get(idx) {
    //         Some(HeapObject::Module(m)) => Ok(m),
    //         _ => Err(format!("Heap index {} is not a Module", idx)),
    //     }
    // }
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

    pub fn alloc_closure(&mut self, closure: Closure) -> usize {
        self.alloc(HeapObject::Closure(closure))
    }

    pub fn alloc_module(&mut self, module: Module) -> usize {
        self.alloc(HeapObject::Module(module))
    }

    pub fn alloc_range(&mut self, range: RangeValue) -> usize {
        self.alloc(HeapObject::Range(range))
    }

    pub fn alloc_iterator(&mut self, iter: IteratorValue) -> usize {
        self.alloc(HeapObject::Iterator(iter))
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

    pub fn get_module(&self, idx: usize) -> Result<&Module, String> {
        match self.objects.get(idx) {
            Some(HeapObject::Module(m)) => Ok(m),
            _ => Err(format!("Heap index {} is not a Module", idx)),
        }
    }

    pub fn get_range(&self, idx: usize) -> Result<&RangeValue, String> {
        match self.objects.get(idx) {
            Some(HeapObject::Range(r)) => Ok(r),
            _ => Err(format!("Heap index {} is not a Range", idx)),
        }
    }

    pub fn get_range_mut(&mut self, idx: usize) -> Result<&mut RangeValue, String> {
        match self.objects.get_mut(idx) {
            Some(HeapObject::Range(r)) => Ok(r),
            _ => Err(format!("Heap index {} is not a Range", idx)),
        }
    }

    pub fn get_iterator(&self, idx: usize) -> Result<&IteratorValue, String> {
        match self.objects.get(idx) {
            Some(HeapObject::Iterator(it)) => Ok(it),
            _ => Err(format!("Heap index {} is not an Iterator", idx)),
        }
    }

    pub fn get_iterator_mut(&mut self, idx: usize) -> Result<&mut IteratorValue, String> {
        match self.objects.get_mut(idx) {
            Some(HeapObject::Iterator(it)) => Ok(it),
            _ => Err(format!("Heap index {} is not an Iterator", idx)),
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

pub struct CallStack {
    pub frames: Vec<CallFrame>,
}

impl CallStack {

    pub fn new() -> Self {
        CallStack { frames: Vec::new() }
    }

    pub fn get_current_frame(&self) -> Option<&CallFrame> {
        self.frames.last()
    }

    pub fn get_current_frame_mut(&mut self) -> Option<&mut CallFrame> {
        self.frames.last_mut()
    }

    pub fn get_frame_local_var(&self, frame_idx: usize, slot_idx: usize) -> Option<Value> {
        if frame_idx >= self.frames.len() {
            return None;
        }
        let frame = &self.frames[frame_idx];
        if slot_idx >= frame.local_variables.len() {
            return None;
        }
        Some(frame.local_variables[slot_idx].0)
    }

}

#[derive(Debug, Clone)]
pub struct CallFrame {
    pub module_idx: usize,
    pub func_index: usize,
    pub ip: usize,
    pub local_variables: Vec<(Value, i64)>,
    pub closure: Value,
    pub function_name: String,
}

impl CallFrame {
    pub fn get_closure<'a>(&self, heap: &'a VMHeap) -> Option<&'a Closure> {
        if let Value::ClosureRef(idx) = self.closure {
            heap.get_closure(idx).ok()
        } else {
            None
        }
    }
}

#[allow(non_camel_case_types)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum OpCode {
    // ── Misc / Control ──
    NOP = 0x00,
    HALT = 0x01,

    // ── Stack ──
    POP = 0x02,
    DUP = 0x03,

    // ── Constants & Variables ──
    CONST = 0x04,
    LOAD = 0x05,
    STORE = 0x06,
    LOAD_UPVALUE = 0x07,
    STORE_UPVALUE = 0x08,

    // ── Arithmetic ──
    ADD = 0x09,
    SUB = 0x0A,
    MUL = 0x0B,
    DIV = 0x0C,
    MOD = 0x0D,

    // ── Comparison ──
    EQ = 0x0E,
    LT = 0x0F,

    // ── Bitwise / Logical ──
    AND = 0x10,
    OR = 0x11,
    XOR = 0x12,
    NOT = 0x13,
    SHL = 0x14,
    SHR = 0x15,

    // ── Control Flow ──
    JMP = 0x16,
    JZ = 0x17,
    CALL = 0x18,
    RET = 0x19,

    // ── Closures ──
    CLOSURE = 0x1A,

    // ── Objects ──
    NEW_OBJ = 0x1B,
    GET_ATTR = 0x1C,
    SET_ATTR = 0x1D,
    OBJECT_KEYS = 0x1E,

    // ── Arrays ──
    NEW_ARRAY = 0x1F,
    ARRAY_LEN = 0x20,
    ARRAY_GET = 0x21,
    ARRAY_SET = 0x22,
    ARRAY_PUSH = 0x23,

    // ── Type / Conversion ──
    TOSTR = 0x24,
    IS_OBJ = 0x25,

    // ── Exceptions ──
    THROW = 0x26,
    TRY = 0x27,
    CATCH_POP = 0x28,
    EXIT_FINALLY = 0x29,

    // ── Modules ──
    LOAD_MODULE = 0x2A,

    // ── Async / Coroutine ──
    YIELD = 0x2B,
    ASYNC_CALL = 0x2C,
    AWAIT = 0x2D,

    // ── Logical shift ──
    /// `>>>` logical (unsigned) shift right.
    LSHR = 0x2E,

    // ── Ranges & Iterators ──
    /// `a .. b` (exclusive): pop end, pop start, push RangeRef.
    RANGE = 0x2F,
    /// `a ..= b` (inclusive): pop end, pop start, push RangeRef.
    RANGE_INC = 0x30,
    /// Reverse an iterable (range/array): pop value, push reversed value.
    REVERSE = 0x31,
    /// Pop an iterable, push a fresh IteratorRef over it.
    ITER_NEW = 0x32,
    /// Pop an IteratorRef, push next element + Bool(true), or just Bool(false) when exhausted.
    ITER_NEXT = 0x33,
}

impl TryFrom<u8> for OpCode {
    type Error = String;

    fn try_from(value: u8) -> Result<Self, Self::Error> {
        match value {
            // ── Misc / Control ──
            0x00 => Ok(OpCode::NOP),
            0x01 => Ok(OpCode::HALT),
            // ── Stack ──
            0x02 => Ok(OpCode::POP),
            0x03 => Ok(OpCode::DUP),
            // ── Constants & Variables ──
            0x04 => Ok(OpCode::CONST),
            0x05 => Ok(OpCode::LOAD),
            0x06 => Ok(OpCode::STORE),
            0x07 => Ok(OpCode::LOAD_UPVALUE),
            0x08 => Ok(OpCode::STORE_UPVALUE),
            // ── Arithmetic ──
            0x09 => Ok(OpCode::ADD),
            0x0A => Ok(OpCode::SUB),
            0x0B => Ok(OpCode::MUL),
            0x0C => Ok(OpCode::DIV),
            0x0D => Ok(OpCode::MOD),
            // ── Comparison ──
            0x0E => Ok(OpCode::EQ),
            0x0F => Ok(OpCode::LT),
            // ── Bitwise / Logical ──
            0x10 => Ok(OpCode::AND),
            0x11 => Ok(OpCode::OR),
            0x12 => Ok(OpCode::XOR),
            0x13 => Ok(OpCode::NOT),
            0x14 => Ok(OpCode::SHL),
            0x15 => Ok(OpCode::SHR),
            // ── Control Flow ──
            0x16 => Ok(OpCode::JMP),
            0x17 => Ok(OpCode::JZ),
            0x18 => Ok(OpCode::CALL),
            0x19 => Ok(OpCode::RET),
            // ── Closures ──
            0x1A => Ok(OpCode::CLOSURE),
            // ── Objects ──
            0x1B => Ok(OpCode::NEW_OBJ),
            0x1C => Ok(OpCode::GET_ATTR),
            0x1D => Ok(OpCode::SET_ATTR),
            0x1E => Ok(OpCode::OBJECT_KEYS),
            // ── Arrays ──
            0x1F => Ok(OpCode::NEW_ARRAY),
            0x20 => Ok(OpCode::ARRAY_LEN),
            0x21 => Ok(OpCode::ARRAY_GET),
            0x22 => Ok(OpCode::ARRAY_SET),
            0x23 => Ok(OpCode::ARRAY_PUSH),
            // ── Type / Conversion ──
            0x24 => Ok(OpCode::TOSTR),
            0x25 => Ok(OpCode::IS_OBJ),
            // ── Exceptions ──
            0x26 => Ok(OpCode::THROW),
            0x27 => Ok(OpCode::TRY),
            0x28 => Ok(OpCode::CATCH_POP),
            0x29 => Ok(OpCode::EXIT_FINALLY),
            // ── Modules ──
            0x2A => Ok(OpCode::LOAD_MODULE),
            // ── Async / Coroutine ──
            0x2B => Ok(OpCode::YIELD),
            0x2C => Ok(OpCode::ASYNC_CALL),
            0x2D => Ok(OpCode::AWAIT),
            // ── Logical shift ──
            0x2E => Ok(OpCode::LSHR),
            // ── Ranges & Iterators ──
            0x2F => Ok(OpCode::RANGE),
            0x30 => Ok(OpCode::RANGE_INC),
            0x31 => Ok(OpCode::REVERSE),
            0x32 => Ok(OpCode::ITER_NEW),
            0x33 => Ok(OpCode::ITER_NEXT),
            _ => Err(format!("Invalid opcode: 0x{:02X}", value)),
        }
    }
}


pub struct VM {
    /// All loaded modules. Index 0 is always the main (entry) module.
    pub modules: Vec<Module>,
    pub stack: Stack,
    pub call_stack: Vec<CallFrame>,
    pub heap: VMHeap,
    pub halted: bool,
    pub exit_code: i64,
    pub debug: bool,
    pub current_exception: Option<Exception>,
    pub pending_rethrow: Option<String>,
    pub stack_trace: Vec<StackFrame>,
    /// Pre-loaded modules available for LOAD_MODULE (keyed by module name).
    pub loaded_modules: std::collections::HashMap<String, Module>,
    /// Maps module name to the heap index of its ModuleRef, so re-imports reuse
    /// the same module object.
    loaded_module_refs: std::collections::HashMap<String, usize>,
    pub native_functions: HashMap<String, fn(&mut Self, &[Value]) -> Result<Option<Value>, String>>,
    /// Coroutine manager for yield/async.
    pub coroutine_manager: CoroutineManager,
    pub active_coroutine: u64,
}

impl VM {
    pub fn make_closure(&mut self, module_idx: usize, func_idx: usize, upvalues: Vec<usize>) -> Value {
        Self::make_closure0(&mut self.heap, module_idx, func_idx, upvalues)
    }

    pub fn make_closure0(heap: &mut VMHeap, module_idx: usize, func_idx: usize, upvalues: Vec<usize>) -> Value {
        let closure_idx = heap.alloc_closure(Closure {
            module_idx,
            func_idx,
            upvalues,
        });
        Value::ClosureRef(closure_idx)
    }

    /// Helper: get a reference to the module for a given module_idx.
    fn module(&self, idx: usize) -> &Module {
        &self.modules[idx]
    }

    pub fn new(bytecode: Vec<u8>) -> Self {
        let module = if bytecode.starts_with(b"YS") {
            Module::from_bytes(&bytecode).unwrap_or_else(|e| {
                panic!("Failed to parse module: {}", e);
            })
        } else {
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
        let start_closure = Self::make_closure0(&mut heap, 0, entry_idx, vec![]);

        let mut vm = VM {
            modules: vec![module],
            stack: Stack::new(),
            call_stack: vec![CallFrame {
                module_idx: 0,
                func_index: entry_idx,
                ip: 0,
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
            loaded_modules: std::collections::HashMap::new(),
            loaded_module_refs: std::collections::HashMap::new(),
            native_functions: HashMap::new(),
            coroutine_manager: CoroutineManager::new(),
            active_coroutine: 0,
        };
        for (name, func) in crate::builtin::NATIVE_FUNCTIONS.iter() {
            vm.native_functions.insert(name.to_string(), *func);
        }
        vm
    }

    pub fn ip(&self) -> usize {
        self.call_stack.last().map_or(0, |f| f.ip)
    }

    pub fn run(&mut self) -> Result<i64, String> {
        loop {
            if !self.halted && !self.call_stack.is_empty() {
                if self.heap.allocations_since_gc >= self.heap.gc_threshold {
                    self.collect_garbage();
                }
                if let Err(e) = self.step() {
                    self.capture_stack_trace();
                    if !self.handle_exception(&e) {
                        let error_with_trace = self.format_error_with_trace(&e);
                        return Err(error_with_trace);
                    }
                }
            } else if self.halted {
                if self.coroutine_manager.has_runnable() {
                    self.resume_next_coroutine(false);
                    continue;
                }
                return Ok(self.exit_code);
            } else {
                return Ok(self.exit_code);
            }
        }
    }

    fn pop_frame(&mut self) {
        // pop first so that it won't prevent garbage collection of objects referenced by the frame
        let frame = self.call_stack.pop().unwrap();
        // Always close upvalues referenced by the frame's local variables.
        // A frame can have upvalue references in its locals even when its
        // own closure has no captured variables (e.g. when a nested closure
        // captured the variable and the intermediate function doesn't).
        self.close_frame_upvalues(&frame);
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

        while let Some(frame) = self.call_stack.last() {
            let func = &self.modules[frame.module_idx].functions[frame.func_index];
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
                self.pop_frame();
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
        let module_idx = frame.module_idx;
        let func_idx = frame.func_index;
        let func = &self.modules[module_idx].functions[func_idx];

        if frame.ip >= func.instructions.len() {
            if self.call_stack.len() <= 1 {
                self.halted = true;
                return Ok(());
            } else {
                self.pop_frame();
                return Ok(());
            }
        }

        let opcode_byte = func.instructions[frame.ip];
        frame.ip += 1;
        let opcode = OpCode::try_from(opcode_byte)?;

        if self.debug {
            let f = &self.modules[module_idx].functions[func_idx];
            println!("[VM DEBUG] Fn={} IP={:<4} Op={:?}", f.name, frame.ip - 1, opcode);
        }

        match opcode {
            OpCode::NOP => {}
            OpCode::HALT => {
                self.halted = true;
                let frame = self.call_stack.last_mut().unwrap();
                let func = &self.modules[frame.module_idx].functions[frame.func_index];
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
                let constant = self.modules[module_idx].constants.get(const_idx)
                    .ok_or_else(|| format!("Invalid constant index {}", const_idx))?;
                match constant {
                    Constant::Null => self.stack.push(Value::Null),
                    Constant::Integer(i) => self.stack.push(Value::Integer(*i)),
                    Constant::Float(f) => self.stack.push(Value::Float(*f)),
                    Constant::Bool(b) => self.stack.push(Value::Bool(*b)),
                    Constant::String(s) => {
                        let idx = self.heap.alloc_string(s.clone());
                        self.stack.push(Value::StringRef(idx));
                    }
                    Constant::Function(fn_idx) => {
                        let closure_val = self.make_closure(module_idx, *fn_idx as usize, vec![]);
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
                match (Self::as_int(&a), Self::as_int(&b)) {
                    (Some(x), Some(y)) => self.stack.push(Value::Integer(x + y)),
                    _ => match (&a, &b) {
                        (Value::Float(x), Value::Float(y)) => self.stack.push(Value::Float(x + y)),
                        (Value::Integer(x), Value::Float(y)) => self.stack.push(Value::Float(*x as f64 + y)),
                        (Value::Float(x), Value::Integer(y)) => self.stack.push(Value::Float(x + *y as f64)),
                        (Value::Float(x), Value::Bool(y)) => self.stack.push(Value::Float(x + if *y { 1.0 } else { 0.0 })),
                        (Value::Bool(x), Value::Float(y)) => self.stack.push(Value::Float(if *x { 1.0 } else { 0.0 } + y)),
                        (Value::StringRef(x), Value::StringRef(y)) => {
                            let s1 = self.heap.get_string(*x)?.to_string();
                            let s2 = self.heap.get_string(*y)?.to_string();
                            let new_s = s1 + &s2;
                            let new_idx = self.heap.alloc_string(new_s);
                            self.stack.push(Value::StringRef(new_idx));
                        }
                        _ => return Err(format!("Invalid types for ADD: {:?} and {:?}", a, b)),
                    },
                }
            }
            OpCode::SUB => {
                let b = self.stack.pop()?;
                let a = self.stack.pop()?;
                match (Self::as_int(&a), Self::as_int(&b)) {
                    (Some(x), Some(y)) => self.stack.push(Value::Integer(x - y)),
                    _ => match (&a, &b) {
                        (Value::Float(x), Value::Float(y)) => self.stack.push(Value::Float(x - y)),
                        (Value::Integer(x), Value::Float(y)) => self.stack.push(Value::Float(*x as f64 - y)),
                        (Value::Float(x), Value::Integer(y)) => self.stack.push(Value::Float(x - *y as f64)),
                        (Value::Float(x), Value::Bool(y)) => self.stack.push(Value::Float(x - if *y { 1.0 } else { 0.0 })),
                        (Value::Bool(x), Value::Float(y)) => self.stack.push(Value::Float(if *x { 1.0 } else { 0.0 } - y)),
                        _ => return Err(format!("Invalid types for SUB: {:?} and {:?}", a, b)),
                    },
                }
            }
            OpCode::MUL => {
                let b = self.stack.pop()?;
                let a = self.stack.pop()?;
                match (Self::as_int(&a), Self::as_int(&b)) {
                    (Some(x), Some(y)) => self.stack.push(Value::Integer(x * y)),
                    _ => match (&a, &b) {
                        (Value::Float(x), Value::Float(y)) => self.stack.push(Value::Float(x * y)),
                        (Value::Integer(x), Value::Float(y)) => self.stack.push(Value::Float(*x as f64 * y)),
                        (Value::Float(x), Value::Integer(y)) => self.stack.push(Value::Float(x * *y as f64)),
                        (Value::Float(x), Value::Bool(y)) => self.stack.push(Value::Float(x * if *y { 1.0 } else { 0.0 })),
                        (Value::Bool(x), Value::Float(y)) => self.stack.push(Value::Float(if *x { 1.0 } else { 0.0 } * y)),
                        _ => return Err(format!("Invalid types for MUL: {:?} and {:?}", a, b)),
                    },
                }
            }
            OpCode::DIV => {
                let b = self.stack.pop()?;
                let a = self.stack.pop()?;
                match (Self::as_int(&a), Self::as_int(&b)) {
                    (Some(x), Some(y)) => {
                        if y == 0 {
                            return Err("Division by zero".to_string());
                        }
                        self.stack.push(Value::Integer(x / y));
                    }
                    _ => match (&a, &b) {
                        (Value::Float(x), Value::Float(y)) => {
                            if *y == 0.0 { return Err("Division by zero".to_string()); }
                            self.stack.push(Value::Float(x / y));
                        }
                        (Value::Integer(x), Value::Float(y)) => {
                            if *y == 0.0 { return Err("Division by zero".to_string()); }
                            self.stack.push(Value::Float(*x as f64 / y));
                        }
                        (Value::Float(x), Value::Integer(y)) => {
                            if *y == 0 { return Err("Division by zero".to_string()); }
                            self.stack.push(Value::Float(x / *y as f64));
                        }
                        (Value::Float(x), Value::Bool(y)) => {
                            let d = if *y { 1.0 } else { return Err("Division by zero".to_string()); };
                            self.stack.push(Value::Float(x / d));
                        }
                        (Value::Bool(x), Value::Float(y)) => {
                            if *y == 0.0 { return Err("Division by zero".to_string()); }
                            self.stack.push(Value::Float(if *x { 1.0 } else { 0.0 } / y));
                        }
                        _ => return Err(format!("Invalid types for DIV: {:?} and {:?}", a, b)),
                    },
                }
            }
            OpCode::MOD => {
                let b = self.stack.pop()?;
                let a = self.stack.pop()?;
                match (Self::as_int(&a), Self::as_int(&b)) {
                    (Some(x), Some(y)) => {
                        if y == 0 {
                            return Err("Modulo by zero".to_string());
                        }
                        self.stack.push(Value::Integer(x % y));
                    }
                    _ => match (&a, &b) {
                        (Value::Float(x), Value::Float(y)) => {
                            if *y == 0.0 { return Err("Modulo by zero".to_string()); }
                            self.stack.push(Value::Float(x % y));
                        }
                        (Value::Integer(x), Value::Float(y)) => {
                            if *y == 0.0 { return Err("Modulo by zero".to_string()); }
                            self.stack.push(Value::Float(*x as f64 % y));
                        }
                        (Value::Float(x), Value::Integer(y)) => {
                            if *y == 0 { return Err("Modulo by zero".to_string()); }
                            self.stack.push(Value::Float(x % *y as f64));
                        }
                        _ => return Err(format!("Invalid types for MOD: {:?} and {:?}", a, b)),
                    },
                }
            }
            OpCode::EQ => {
                let b = self.stack.pop()?;
                let a = self.stack.pop()?;
                let eq = self.values_equal(&a, &b);
                self.stack.push(Value::Bool(if eq { true } else { false }));
            }
            OpCode::LT => {
                let b = self.stack.pop()?;
                let a = self.stack.pop()?;
                let lt = self.values_less_than(&a, &b)?;
                self.stack.push(Value::Bool(if lt { true } else { false }));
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
                        (closure_obj.module_idx, closure_obj.func_idx)
                    }
                    Value::Integer(i) => (module_idx, i as usize),
                    _ => return Err(format!("CALL target must be closure or function index, got {:?}", closure_val)),
                };

                let num_args = self.fetch_u32()? as usize;
                let target_module_idx = func_idx.0;
                let target_func_idx = func_idx.1;
                let fn_name = self.modules[target_module_idx].functions.get(target_func_idx)
                    .map(|f| f.name.clone())
                    .unwrap_or_else(|| format!("func_{}_{}", target_module_idx, target_func_idx));
                let fn_flags = self.modules[target_module_idx].functions.get(target_func_idx)
                    .map(|f| f.flags)
                    .unwrap_or(0);

                // Native call: check flags first, then name-based fallback.
                // Native stubs are registered under their plain name (no prefix).
                if fn_flags & crate::module::FUNC_NATIVE != 0
                    || self.native_functions.contains_key(&fn_name)
                {
                    if let Some(&native_fn) = self.native_functions.get(&fn_name) {
                        let mut call_args = Vec::with_capacity(num_args);
                        for _ in 0..num_args {
                            call_args.push(self.stack.pop()?);
                        }
                        call_args.reverse();
                        if let Some(result) = native_fn(self, &call_args)? {
                            self.stack.push(result);
                        } else {
                            self.stack.push(Value::Null);
                        }
                        return Ok(());
                    }
                }

                // Async function: spawn as coroutine, push handle.
                if fn_flags & crate::module::FUNC_ASYNC != 0 {
                    let mut args = Vec::with_capacity(num_args);
                    for _ in 0..num_args {
                        args.push((self.stack.pop()?, -1));
                    }
                    args.reverse();
                    let co_id = self.coroutine_manager.next_id;
                    self.coroutine_manager.next_id += 1;
                    let co = Coroutine {
                        id: co_id,
                        call_stack: vec![CallFrame {
                            module_idx: target_module_idx,
                            func_index: target_func_idx,
                            ip: 0,
                            local_variables: args,
                            closure: closure_val,
                            function_name: fn_name,
                        }],
                        operand_stack: Vec::new(),
                        completed: false,
                        result: Value::Null,
                    };
                    self.coroutine_manager.coroutines.insert(co_id, co);
                    self.coroutine_manager.run_queue.push_back(co_id);
                    self.stack.push(Value::Integer(co_id as i64));
                    return Ok(());
                }

                let mut args = Vec::with_capacity(num_args);
                for _ in 0..num_args {
                    args.push((self.stack.pop()?, -1));
                }
                args.reverse();

                self.call_stack.push(CallFrame {
                    module_idx: target_module_idx,
                    func_index: target_func_idx,
                    ip: 0,
                    local_variables: args,
                    closure: closure_val,
                    function_name: fn_name,
                });
            }
            OpCode::RET => {
                let ret_val = if self.stack.is_empty() {
                    Value::Null
                } else {
                    self.stack.pop()?
                };
                if self.call_stack.len() <= 1 {
                    if self.active_coroutine == 0 {
                        // Main coroutine: use the value as exit code.
                        self.exit_code = match ret_val {
                            Value::Integer(n) => n,
                            Value::Bool(b) => if b { 1 } else { 0 },
                            _ => 0,
                        };
                        self.halted = true;
                    } else {
                        // Sub-coroutine: save result and mark as completed.
                        self.coroutine_manager.coroutines.entry(self.active_coroutine)
                            .and_modify(|co| {
                                co.completed = true;
                                co.result = ret_val;
                            });
                        self.halted = true;
                    }
                } else {
                    self.pop_frame();
                    self.stack.push(ret_val);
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
                match obj_val {
                    Value::ObjectRef(obj_idx) => {
                        let obj_map = self.heap.get_object(obj_idx)?;
                        let val = obj_map.get(&key).cloned().unwrap_or(Value::Null);
                        self.stack.push(val);
                    }
                    Value::ModuleRef(mod_idx) => {
                        let module = self.heap.get_module(mod_idx)?;
                        // Look up an exported function whose scoped name ends with `_<key>`.
                        let found = module.functions.iter()
                            .filter(|f| f.is_exported())
                            .find(|f| {
                                f.name == key
                                    || f.name.ends_with(&format!("_{}", key))
                            });
                        match found {
                            Some(func) => {
                                // Add the loaded module to the modules list and create
                                // a closure pointing into it.
                                let target_mod_idx = self.modules.len();
                                self.modules.push(module.clone());
                                let func_addr = self.modules[target_mod_idx]
                                    .functions.iter()
                                    .position(|f| f.name == func.name)
                                    .unwrap_or(0);
                                let closure_val = self.make_closure(target_mod_idx, func_addr, vec![]);
                                self.stack.push(closure_val);
                            }
                            None => self.stack.push(Value::Null),
                        }
                    }
                    _ => return Err(format!("GET_ATTR target must be an object or module, got {:?}", obj_val)),
                }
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
                match (Self::as_int(&a), Self::as_int(&b)) {
                    (Some(x), Some(y)) => self.stack.push(Value::Integer(x & y)),
                    _ => return Err(format!("Invalid types for bitwise AND: {:?} and {:?}", a, b)),
                }
            }
            OpCode::OR => {
                let b = self.stack.pop()?;
                let a = self.stack.pop()?;
                match (Self::as_int(&a), Self::as_int(&b)) {
                    (Some(x), Some(y)) => self.stack.push(Value::Integer(x | y)),
                    _ => return Err(format!("Invalid types for bitwise OR: {:?} and {:?}", a, b)),
                }
            }
            OpCode::XOR => {
                let b = self.stack.pop()?;
                let a = self.stack.pop()?;
                match (Self::as_int(&a), Self::as_int(&b)) {
                    (Some(x), Some(y)) => self.stack.push(Value::Integer(x ^ y)),
                    _ => return Err(format!("Invalid types for bitwise XOR: {:?} and {:?}", a, b)),
                }
            }
            OpCode::NOT => {
                let a = self.stack.pop()?;
                match Self::as_int(&a) {
                    Some(x) => self.stack.push(Value::Integer(!x)),
                    _ => return Err(format!("Invalid type for bitwise NOT: {:?}", a)),
                }
            }
            OpCode::SHL => {
                let b = self.stack.pop()?;
                let a = self.stack.pop()?;
                match (Self::as_int(&a), Self::as_int(&b)) {
                    (Some(x), Some(y)) => self.stack.push(Value::Integer(x << y)),
                    _ => return Err(format!("Invalid types for bitwise SHL: {:?} and {:?}", a, b)),
                }
            }
            OpCode::SHR => {
                let b = self.stack.pop()?;
                let a = self.stack.pop()?;
                match (Self::as_int(&a), Self::as_int(&b)) {
                    (Some(x), Some(y)) => self.stack.push(Value::Integer(x >> y)),
                    _ => return Err(format!("Invalid types for bitwise SHR: {:?} and {:?}", a, b)),
                }
            }
            OpCode::LSHR => {
                let b = self.stack.pop()?;
                let a = self.stack.pop()?;
                match (Self::as_int(&a), Self::as_int(&b)) {
                    (Some(x), Some(y)) => {
                        // Logical (unsigned) shift: shift bits as u64, so the
                        // sign bit is not propagated. Guard against counts >= 64.
                        let res = if y < 0 || y >= 64 { 0 } else { (x as u64) >> y };
                        self.stack.push(Value::Integer(res as i64));
                    }
                    _ => return Err(format!("Invalid types for bitwise LSHR: {:?} and {:?}", a, b)),
                }
            }
            OpCode::RANGE => {
                let end = Self::as_int(&self.stack.pop()?)
                    .ok_or_else(|| format!("Range bounds must be integers, got end: {:?}", self.stack.peek().ok()))?;
                let start = Self::as_int(&self.stack.pop()?)
                    .ok_or_else(|| "Range bounds must be integers, got non-integer start".to_string())?;
                let idx = self.heap.alloc_range(RangeValue::new_exclusive(start, end));
                self.stack.push(Value::RangeRef(idx));
            }
            OpCode::RANGE_INC => {
                let end = Self::as_int(&self.stack.pop()?)
                    .ok_or_else(|| "Range bounds must be integers, got non-integer end".to_string())?;
                let start = Self::as_int(&self.stack.pop()?)
                    .ok_or_else(|| "Range bounds must be integers, got non-integer start".to_string())?;
                let idx = self.heap.alloc_range(RangeValue::new_inclusive(start, end));
                self.stack.push(Value::RangeRef(idx));
            }
            OpCode::REVERSE => {
                let val = self.stack.pop()?;
                match val {
                    Value::RangeRef(idx) => {
                        let range = self.heap.get_range(idx)?.reversed();
                        let new_idx = self.heap.alloc_range(range);
                        self.stack.push(Value::RangeRef(new_idx));
                    }
                    Value::ArrayRef(idx) => {
                        let arr = self.heap.get_array(idx)?.clone();
                        let mut rev = arr;
                        rev.reverse();
                        let new_idx = self.heap.alloc_array(rev);
                        self.stack.push(Value::ArrayRef(new_idx));
                    }
                    _ => return Err(format!("'.rev()' requires a range or an array, got {:?}", val)),
                }
            }
            OpCode::ITER_NEW => {
                let val = self.stack.pop()?;
                // Objects need a key snapshot taken now.
                let keys = match val {
                    Value::ObjectRef(idx) => {
                        let obj = self.heap.get_object(idx)?;
                        let mut ks: Vec<String> = obj.keys().cloned().collect();
                        ks.sort();
                        ks
                    }
                    _ => Vec::new(),
                };
                // Validate iterable type up-front.
                match val {
                    Value::ArrayRef(_) | Value::StringRef(_) | Value::RangeRef(_) | Value::ObjectRef(_) => {}
                    _ => return Err(format!("Cannot iterate over {:?}: not an array, string, range, or object", val)),
                }
                // Ranges advance from their `first` value; everything else from 0.
                let pos = match val {
                    Value::RangeRef(idx) => self.heap.get_range(idx)?.first,
                    _ => 0,
                };
                let iter = IteratorValue { source: val, pos, keys };
                let idx = self.heap.alloc_iterator(iter);
                self.stack.push(Value::IteratorRef(idx));
            }
            OpCode::ITER_NEXT => {
                let it = self.stack.pop()?;
                let it_idx = match it {
                    Value::IteratorRef(idx) => idx,
                    _ => return Err(format!("ITER_NEXT requires an iterator, got {:?}", it)),
                };
                // Snapshot the iterator state so we never hold both an
                // immutable and a mutable borrow of `self.heap`.
                let snapshot = self.heap.get_iterator(it_idx)?.clone();
                let finished = match snapshot.source {
                    Value::ArrayRef(src) => {
                        let len = self.heap.get_array(src).map(|a| a.len())? as i64;
                        snapshot.pos >= len
                    }
                    Value::StringRef(src) => {
                        let s = self.heap.get_string(src)?;
                        (s.chars().count() as i64) <= snapshot.pos
                    }
                    Value::RangeRef(src) => {
                        let r = self.heap.get_range(src)?;
                        !r.in_range(snapshot.pos)
                    }
                    Value::ObjectRef(_) => snapshot.pos as usize >= snapshot.keys.len(),
                    _ => true,
                };
                if finished {
                    self.stack.push(Value::Bool(false));
                } else {
                    // Step is +1 for arrays/strings/objects, +/-1 for ranges.
                    let step = match snapshot.source {
                        Value::RangeRef(src) => self.heap.get_range(src)?.step,
                        _ => 1,
                    };
                    let value = match snapshot.source {
                        Value::ArrayRef(src) => {
                            let arr = self.heap.get_array(src)?;
                            arr[snapshot.pos as usize].clone()
                        }
                        Value::StringRef(src) => {
                            let s = self.heap.get_string(src)?;
                            let ch = s.chars().nth(snapshot.pos as usize).unwrap();
                            Value::Integer(ch as i64)
                        }
                        Value::RangeRef(src) => {
                            let _r = self.heap.get_range(src)?;
                            Value::Integer(snapshot.pos)
                        }
                        Value::ObjectRef(_) => {
                            // Iterating an object yields its keys (as strings).
                            let key = snapshot.keys[snapshot.pos as usize].clone();
                            let key_idx = self.heap.alloc_string(key);
                            Value::StringRef(key_idx)
                        }
                        _ => Value::Null,
                    };
                    // Advance the iterator position.
                    let it2 = self.heap.get_iterator_mut(it_idx)?;
                    it2.pos = snapshot.pos + step;
                    self.stack.push(value);
                    self.stack.push(Value::Bool(true));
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
                let func_idx = match self.modules[module_idx].constants.get(func_const_idx) {
                    Some(Constant::Function(idx)) => *idx as usize,
                    _ => return Err(format!("CLOSURE target constant {} is not a function", func_const_idx)),
                };

                // Closures over native functions are not supported
                let func_name = self.modules[module_idx].functions.get(func_idx)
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

                let closure_val = self.make_closure(module_idx, func_idx, upvalues);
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
            OpCode::NEW_ARRAY => {
                let num_elems = self.fetch_u32()? as usize;
                let mut elems = Vec::with_capacity(num_elems);
                for _ in 0..num_elems {
                    elems.push(self.stack.pop()?);
                }
                elems.reverse();
                let idx = self.heap.alloc_array(elems);
                self.stack.push(Value::ArrayRef(idx));
            }
            OpCode::LOAD_MODULE => {
                let module_name_idx = self.fetch_u32()? as usize;
                let module_name = match self.modules[module_idx].constants.get(module_name_idx) {
                    Some(Constant::String(s)) => s.clone(),
                    _ => return Err("LOAD_MODULE arg must be a string constant".to_string()),
                };

                // If already loaded, reuse the existing ModuleRef.
                if let Some(&heap_idx) = self.loaded_module_refs.get(&module_name) {
                    self.stack.push(Value::ModuleRef(heap_idx));
                } else {
                    let loaded = self.loaded_modules
                        .get(&module_name)
                        .cloned()
                        .ok_or_else(|| format!("Module '{}' not found", module_name))?;
                    let idx = self.heap.alloc_module(loaded);
                    self.loaded_module_refs.insert(module_name, idx);
                    self.stack.push(Value::ModuleRef(idx));
                }
            }
            OpCode::ARRAY_LEN => {
                let arr = self.stack.pop()?;
                match arr {
                    Value::ArrayRef(idx) => {
                        let len = self.heap.get_array(idx)?.len() as i64;
                        self.stack.push(Value::Integer(len));
                    }
                    _ => return Err(format!("ARRAY_LEN target must be an array, got {:?}", arr)),
                }
            }
            OpCode::ARRAY_GET => {
                let index_val = self.stack.pop()?;
                let index = match index_val {
                    Value::Integer(i) => i as usize,
                    Value::Bool(b) => if b { 1 } else { 0 },
                    _ => return Err(format!("ARRAY_GET index must be integer, got {:?}", index_val)),
                };
                let arr = self.stack.pop()?;
                match arr {
                    Value::ArrayRef(idx) => {
                        let array = self.heap.get_array(idx)?;
                        if index >= array.len() {
                            return Err(format!("ARRAY_GET index {} out of bounds (len {})", index, array.len()));
                        }
                        self.stack.push(array[index]);
                    }
                    _ => return Err(format!("ARRAY_GET target must be an array, got {:?}", arr)),
                }
            }
            OpCode::ARRAY_PUSH => {
                let value = self.stack.pop()?;
                let arr = self.stack.pop()?;
                match arr {
                    Value::ArrayRef(idx) => {
                        self.heap.get_array_mut(idx)?.push(value);
                        self.stack.push(Value::ArrayRef(idx));
                    }
                    _ => return Err(format!("ARRAY_PUSH target must be an array, got {:?}", arr)),
                }
            }
            OpCode::ARRAY_SET => {
                let value = self.stack.pop()?;
                let index_val = self.stack.pop()?;
                let index = match index_val {
                    Value::Integer(i) => i as usize,
                    Value::Bool(b) => if b { 1 } else { 0 },
                    _ => return Err(format!("ARRAY_SET index must be integer, got {:?}", index_val)),
                };
                let arr = self.stack.pop()?;
                match arr {
                    Value::ArrayRef(idx) => {
                        let array = self.heap.get_array_mut(idx)?;
                        if index >= array.len() {
                            return Err(format!("ARRAY_SET index {} out of bounds (len {})", index, array.len()));
                        }
                        array[index] = value;
                    }
                    _ => return Err(format!("ARRAY_SET target must be an array, got {:?}", arr)),
                }
            }
            OpCode::TOSTR => {
                let val = self.stack.pop()?;
                let s = match val {
                    Value::StringRef(idx) => self.heap.get_string(idx)?.clone(),
                    Value::Integer(i) => i.to_string(),
                    Value::Float(f) => f.to_string(),
                    Value::Bool(b) => b.to_string(),
                    Value::Null => "null".to_string(),
                    other => format!("{:?}", other),
                };
                let idx = self.heap.alloc_string(s);
                self.stack.push(Value::StringRef(idx));
            }
            OpCode::IS_OBJ => {
                let val = self.stack.pop()?;
                let is_obj = matches!(val, Value::ObjectRef(_));
                self.stack.push(Value::Bool(is_obj));
            }
            OpCode::OBJECT_KEYS => {
                let obj = self.stack.pop()?;
                match obj {
                    Value::ObjectRef(idx) => {
                        let map = self.heap.get_object(idx)?;
                        // Collect keys first, then allocate strings in a second pass.
                        let key_strings: Vec<String> = map.keys().cloned().collect();
                        let mut keys: Vec<Value> = Vec::with_capacity(key_strings.len());
                        for k in &key_strings {
                            let s_idx = self.heap.alloc_string(k.clone());
                            keys.push(Value::StringRef(s_idx));
                        }
                        let arr_idx = self.heap.alloc_array(keys);
                        self.stack.push(Value::ArrayRef(arr_idx));
                    }
                    _ => return Err(format!("OBJECT_KEYS target must be an object, got {:?}", obj)),
                }
            }
            OpCode::YIELD => {
                // Save current state as a coroutine and re-enqueue.
                self.save_yield_and_resume();
            }
            OpCode::ASYNC_CALL => {
                self.exec_async_call()?;
            }
            OpCode::AWAIT => {
                self.exec_await()?;
            }
        }

        Ok(())
    }

    /// Save current state into a coroutine and resume next.
    fn save_yield_and_resume(&mut self) {
        let coroutine_id = self.active_coroutine;
        // Take call_stack first so we can close upvalues on frames
        // that will be moved into coroutine storage (HashMap may move entries).
        let call_stack = std::mem::take(&mut self.call_stack);
        let operand_stack = std::mem::take(&mut self.stack.data);
        // Close all open upvalues — they point into the frames we just took.
        for frame in &call_stack {
            self.close_frame_upvalues(frame);
        }
        // Preserve completed/result from existing entry if any
        let (completed, result) = self.coroutine_manager.coroutines.get(&coroutine_id)
            .map(|co| (co.completed, co.result.clone()))
            .unwrap_or((false, Value::Null));
        let coroutine = Coroutine { id: coroutine_id, call_stack, operand_stack, completed, result };
        self.coroutine_manager.coroutines.insert(coroutine_id, coroutine);
        self.coroutine_manager.run_queue.push_back(coroutine_id);
        self.resume_next_coroutine(false);
    }

    /// ASYNC_CALL: Like CALL but creates a new coroutine.
    /// Stack: [args...] [func] -> [coroutine_id]
    fn exec_async_call(&mut self) -> Result<(), String> {
        let nargs = self.fetch_u32()? as usize;
        let func_val = self.stack.pop()?;
        // Collect args from stack in reverse
        let mut args = Vec::new();
        for _ in 0..nargs {
            args.push((self.stack.pop()?, -1));
        }
        args.reverse();

        let (target_module_idx, target_func_idx) = match func_val {
            Value::ClosureRef(idx) => {
                let closure_obj = self.heap.get_closure(idx)?;
                (closure_obj.module_idx, closure_obj.func_idx)
            }
            _ => return Err("ASYNC_CALL target must be a closure".to_string()),
        };

        // Create new coroutine
        let co_id = self.coroutine_manager.next_id;
        self.coroutine_manager.next_id += 1;
        let co = Coroutine {
            id: co_id,
            call_stack: vec![CallFrame {
                module_idx: target_module_idx,
                func_index: target_func_idx,
                ip: 0,
                local_variables: args,
                closure: func_val,
                function_name: String::new(),
            }],
            operand_stack: Vec::new(),
            completed: false,
            result: Value::Null,
        };
        self.coroutine_manager.coroutines.insert(co_id, co);
        self.coroutine_manager.run_queue.push_back(co_id);
        self.stack.push(Value::Integer(co_id as i64));
        Ok(())
    }

    /// AWAIT: Wait for a coroutine to complete.
    /// Stack: [coroutine_id] -> [result]
    fn exec_await(&mut self) -> Result<(), String> {
        let co_val = self.stack.pop()?;
        let co_id = match co_val {
            Value::Integer(id) if id > 0 => id as CoroutineId,
            _ => return Err("AWAIT requires a coroutine handle (integer > 0)".to_string()),
        };
        if let Some(co) = self.coroutine_manager.coroutines.get(&co_id) {
            if co.completed {
                let result = co.result.clone();
                self.coroutine_manager.coroutines.remove(&co_id);
                self.stack.push(result);
            } else {
                // Still running — push handle back and yield.
                // Rewind IP so AWAIT re-executes when resumed.
                if let Some(frame) = self.call_stack.last_mut() {
                    frame.ip -= 1; // step() already advanced past AWAIT opcode
                }
                self.stack.push(co_val);
                self.save_yield_and_resume();
            }
        } else {
            self.stack.push(Value::Null);
        }
        Ok(())
    }

    /// Resume the next coroutine in the run queue.
    fn resume_next_coroutine(&mut self, halt_if_empty: bool) {
        loop {
            if let Some(next_id) = self.coroutine_manager.run_queue.pop_front() {
                if let Some(coroutine) = self.coroutine_manager.coroutines.get_mut(&next_id) {
                    if coroutine.completed {
                        continue; // skip completed, try next
                    }
                    self.active_coroutine = next_id;
                    self.call_stack = std::mem::take(&mut coroutine.call_stack);
                    self.stack.data = std::mem::take(&mut coroutine.operand_stack);
                    self.halted = false;
                    return;
                }
            } else {
                if halt_if_empty {
                    self.halted = true;
                }
                return;
            }
        }
    }

    fn fetch_u32(&mut self) -> Result<u32, String> {
        let frame = self.call_stack.last_mut().ok_or("No active call frame")?;
        let func = &self.modules[frame.module_idx].functions[frame.func_index];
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
            (Value::Bool(x), Value::Integer(y)) => (*x && *y == 1) || (!*x && *y == 0),
            (Value::Integer(x), Value::Bool(y)) => (*y && *x == 1) || (!*y && *x == 0),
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
            (Value::RangeRef(x), Value::RangeRef(y)) => x == y,
            (Value::IteratorRef(x), Value::IteratorRef(y)) => x == y,
            _ => false,
        }
    }

    /// Coerce a Value to i64, treating Bool as 0/1.
    fn as_int(v: &Value) -> Option<i64> {
        match v {
            Value::Integer(i) => Some(*i),
            Value::Bool(b) => Some(if *b { 1 } else { 0 }),
            _ => None,
        }
    }

    fn values_less_than(&self, a: &Value, b: &Value) -> Result<bool, String> {
        match (a, b) {
            (Value::Integer(x), Value::Integer(y)) => Ok(x < y),
            (Value::Float(x), Value::Float(y)) => Ok(x < y),
            (Value::Integer(x), Value::Float(y)) => Ok((*x as f64) < *y),
            (Value::Float(x), Value::Integer(y)) => Ok(*x < (*y as f64)),
            (Value::Bool(x), Value::Bool(y)) => Ok(!x && *y), // false < true
            (Value::Bool(x), Value::Integer(y)) => Ok(if *x { 1 } else { 0 } < *y),
            (Value::Integer(x), Value::Bool(y)) => Ok(*x < if *y { 1 } else { 0 }),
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
                        HeapObject::Iterator(it) => {
                            if let Some(ref_idx) = self.get_heap_ref(&it.source) {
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
            Value::StringRef(idx) | Value::ObjectRef(idx) | Value::ArrayRef(idx)
            | Value::ByteArrayRef(idx) | Value::ClosureRef(idx) | Value::ModuleRef(idx)
            | Value::RangeRef(idx) | Value::IteratorRef(idx) => Some(*idx),
            _ => None,
        }
    }

    fn capture_stack_trace(&mut self) {
        self.stack_trace.clear();
        for frame in &self.call_stack {
            let source_line = self.lookup_source_line(frame.module_idx, frame.func_index, frame.ip);
            self.stack_trace.push(StackFrame::new(
                frame.function_name.clone(),
                frame.ip,
                source_line,
            ));
        }
    }

    /// Look up the source line for a given IP in a function's line table.
    /// Returns the line whose offset is the greatest <= ip, or None if the
    /// table is empty or ip is before the first entry.
    fn lookup_source_line(&self, module_idx: usize, func_idx: usize, ip: usize) -> Option<u32> {
        let func = self.modules[module_idx].functions.get(func_idx)?;
        let ip = ip as u32;
        // line_table is sorted by offset; find the last entry with offset <= ip.
        let mut best: Option<u32> = None;
        for entry in &func.line_table {
            if entry.offset <= ip {
                best = Some(entry.line);
            } else {
                break;
            }
        }
        best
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
fn native_print(vm: &VM, args: &[Value]) -> Result<Option<Value>, String> {
    let parts: Vec<String> = args.iter().map(|a| {    
        match a {
            Value::StringRef(idx) => {
                match vm.heap.get_string(*idx) {
                    Ok(s) => s.to_string(),
                    Err(_) => "<invalid string>".to_string(),
                }
            }
            _ => a.format(&vm.heap),
        }
    
    }).collect();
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
    fn test_range_display_faithful() {
        // Regression: an inclusive `0..=3` must display as `0..=3`, not `0..4`
        // (which is one past the last value and reads as the wrong range).
        let mut heap = VMHeap::new();
        let ex = heap.alloc_range(RangeValue::new_exclusive(0, 3));
        let inc = heap.alloc_range(RangeValue::new_inclusive(0, 3));
        let rev_ex = heap.alloc_range(RangeValue::new_exclusive(0, 3).reversed());
        let rev_inc = heap.alloc_range(RangeValue::new_inclusive(0, 3).reversed());
        let empty = heap.alloc_range(RangeValue::EMPTY);

        assert_eq!(Value::RangeRef(ex).format(&heap), "0..3");
        assert_eq!(Value::RangeRef(inc).format(&heap), "0..=3");
        assert_eq!(Value::RangeRef(rev_ex).format(&heap), "(0..3).rev()");
        assert_eq!(Value::RangeRef(rev_inc).format(&heap), "(0..=3).rev()");
        assert_eq!(Value::RangeRef(empty).format(&heap), "0..0");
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
    fn test_logical_shift_right_opcode() {
        // lshr is the unsigned (no sign-extension) shift: -16 >>> 1 == 2^63-8
        let asm = "
            const -16
            const 1
            lshr
            const 9223372036854775800
            eq
            halt 0
        ";
        let bc = assemble(asm).unwrap();
        let mut vm = VM::new(bc);
        assert_eq!(vm.run().unwrap(), 0);
        assert_eq!(vm.stack.pop().unwrap(), Value::Bool(true));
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
        assert_eq!(vm.stack.pop().unwrap(), Value::Bool(false));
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

    // ---- NEW_ARRAY tests ----

    #[test]
    fn test_new_array_empty() {
        // Build an empty array via NEW_ARRAY 0
        let mut module = Module::new("test".to_string(), 1);
        let mut instrs = Vec::new();
        instrs.push(OpCode::NEW_ARRAY as u8);
        instrs.extend_from_slice(&0u32.to_le_bytes());
        instrs.push(OpCode::HALT as u8);
        instrs.push(0);
        module.add_function(Function::new("main".to_string(), 0, 0, instrs, ExceptionTable::new()));
        let bytes = module.to_bytes();
        let mut vm = VM::new(bytes);
        assert_eq!(vm.run().unwrap(), 0);
        let arr = vm.stack.pop().unwrap();
        assert!(matches!(arr, Value::ArrayRef(_)));
        if let Value::ArrayRef(idx) = arr {
            assert_eq!(vm.heap.get_array(idx).unwrap().len(), 0);
        }
    }

    #[test]
    fn test_new_array_via_module() {
        // Build a module programmatically with NEW_ARRAY
        let mut module = Module::new("test".to_string(), 1);
        let null_idx = module.add_constant(Constant::Null);
        let one_idx = module.add_constant(Constant::Integer(1));
        let two_idx = module.add_constant(Constant::Integer(2));
        // Instructions: CONST 1, CONST 2, NEW_ARRAY 2, HALT 0
        let mut instrs = Vec::new();
        instrs.push(OpCode::CONST as u8);
        instrs.extend_from_slice(&(one_idx as u32).to_le_bytes());
        instrs.push(OpCode::CONST as u8);
        instrs.extend_from_slice(&(two_idx as u32).to_le_bytes());
        instrs.push(OpCode::NEW_ARRAY as u8);
        instrs.extend_from_slice(&2u32.to_le_bytes());
        instrs.push(OpCode::HALT as u8);
        instrs.push(0);
        module.add_function(Function::new("main".to_string(), 0, 0, instrs, ExceptionTable::new()));
        let bytes = module.to_bytes();
        let mut vm = VM::new(bytes);
        assert_eq!(vm.run().unwrap(), 0);
        let arr = vm.stack.pop().unwrap();
        assert!(matches!(arr, Value::ArrayRef(_)));
        if let Value::ArrayRef(idx) = arr {
            let elems = vm.heap.get_array(idx).unwrap();
            assert_eq!(elems.len(), 2);
            assert_eq!(elems[0], Value::Integer(1));
            assert_eq!(elems[1], Value::Integer(2));
        }
    }

    // ---- ModuleRef / LOAD_MODULE tests ----

    #[test]
    fn test_load_module_pushes_module_ref() {
        // Build a simple library module
        let mut lib = Module::new("lib".to_string(), 1);
        let greet_idx = lib.add_constant(Constant::Integer(42));
        let mut instrs = Vec::new();
        instrs.push(OpCode::CONST as u8);
        instrs.extend_from_slice(&(greet_idx as u32).to_le_bytes());
        instrs.push(OpCode::RET as u8);
        lib.add_function(Function::new(
            "main_greet".to_string(), 0, 0, instrs, ExceptionTable::new(),
        ).with_flags(crate::module::FUNC_EXPORTED));

        // Build main module that loads the library
        let mut main = Module::new("main".to_string(), 1);
        // Add a function to main (needed for the CALL in LOAD_MODULE... actually
        // we just test that LOAD_MODULE pushes ModuleRef)
        let lib_name_idx = main.add_constant(Constant::String("lib".to_string()));
        let mut main_instrs = Vec::new();
        main_instrs.push(OpCode::LOAD_MODULE as u8);
        main_instrs.extend_from_slice(&(lib_name_idx as u32).to_le_bytes());
        main_instrs.push(OpCode::HALT as u8);
        main_instrs.push(0);
        main.add_function(Function::new("main".to_string(), 0, 0, main_instrs, ExceptionTable::new()));

        let bytes = main.to_bytes();
        let mut vm = VM::new(bytes);
        // Pre-load the library module
        vm.loaded_modules.insert("lib".to_string(), lib);
        assert_eq!(vm.run().unwrap(), 0);
        let val = vm.stack.pop().unwrap();
        assert!(matches!(val, Value::ModuleRef(_)));
    }

    #[test]
    fn test_get_attr_on_module_ref_finds_exported_function() {
        // Build a library module with an exported function
        let mut lib = Module::new("lib".to_string(), 1);
        let ret_instrs = vec![OpCode::RET as u8];
        lib.add_function(Function::new(
            "main_greet".to_string(), 0, 0, ret_instrs, ExceptionTable::new(),
        ).with_flags(crate::module::FUNC_EXPORTED));

        // Build main module
        let mut main = Module::new("main".to_string(), 1);
        let lib_name_idx = main.add_constant(Constant::String("lib".to_string()));
        let greet_key_idx = main.add_constant(Constant::String("greet".to_string()));
        let mut main_instrs = Vec::new();
        // LOAD_MODULE "lib"
        main_instrs.push(OpCode::LOAD_MODULE as u8);
        main_instrs.extend_from_slice(&(lib_name_idx as u32).to_le_bytes());
        // DUP
        main_instrs.push(OpCode::DUP as u8);
        // CONST "greet"
        main_instrs.push(OpCode::CONST as u8);
        main_instrs.extend_from_slice(&(greet_key_idx as u32).to_le_bytes());
        // GET_ATTR
        main_instrs.push(OpCode::GET_ATTR as u8);
        // STORE 0
        main_instrs.push(OpCode::STORE as u8);
        main_instrs.extend_from_slice(&0u32.to_le_bytes());
        // HALT
        main_instrs.push(OpCode::HALT as u8);
        main_instrs.push(0);
        main.add_function(Function::new("main".to_string(), 0, 0, main_instrs, ExceptionTable::new()));

        let bytes = main.to_bytes();
        let mut vm = VM::new(bytes);
        vm.loaded_modules.insert("lib".to_string(), lib);
        assert_eq!(vm.run().unwrap(), 0);
        // Local 0 should have the closure for greet
        let closure_val = vm.call_stack[0].local_variables[0].0;
        assert!(matches!(closure_val, Value::ClosureRef(_)));
    }

    #[test]
    fn test_get_attr_on_module_ref_missing_key_returns_null() {
        let mut lib = Module::new("lib".to_string(), 1);
        let ret_instrs = vec![OpCode::RET as u8];
        lib.add_function(Function::new(
            "main_greet".to_string(), 0, 0, ret_instrs, ExceptionTable::new(),
        ).with_flags(crate::module::FUNC_EXPORTED));

        let mut main = Module::new("main".to_string(), 1);
        let lib_name_idx = main.add_constant(Constant::String("lib".to_string()));
        let missing_key_idx = main.add_constant(Constant::String("nonexistent".to_string()));
        let mut main_instrs = Vec::new();
        main_instrs.push(OpCode::LOAD_MODULE as u8);
        main_instrs.extend_from_slice(&(lib_name_idx as u32).to_le_bytes());
        main_instrs.push(OpCode::DUP as u8);
        main_instrs.push(OpCode::CONST as u8);
        main_instrs.extend_from_slice(&(missing_key_idx as u32).to_le_bytes());
        main_instrs.push(OpCode::GET_ATTR as u8);
        // The result should be null
        main_instrs.push(OpCode::CONST as u8);
        let null_idx = main.add_constant(Constant::Null) as u32;
        main_instrs.extend_from_slice(&null_idx.to_le_bytes());
        main_instrs.push(OpCode::EQ as u8);
        main_instrs.push(OpCode::HALT as u8);
        main_instrs.push(0);
        main.add_function(Function::new("main".to_string(), 0, 0, main_instrs, ExceptionTable::new()));
        // Rebuild because we added a constant after building instrs
        // Actually let's redo this test more carefully:
    }

    #[test]
    fn test_module_ref_missing_export_returns_null() {
        let mut lib = Module::new("lib".to_string(), 1);
        let ret_instrs = vec![OpCode::RET as u8];
        lib.add_function(Function::new(
            "main_greet".to_string(), 0, 0, ret_instrs, ExceptionTable::new(),
        ).with_flags(crate::module::FUNC_EXPORTED));

        let mut main = Module::new("main".to_string(), 1);
        let lib_name_idx = main.add_constant(Constant::String("lib".to_string())) as u32;
        let missing_key_idx = main.add_constant(Constant::String("nonexistent".to_string())) as u32;
        let null_idx = main.add_constant(Constant::Null) as u32;

        let mut instrs = Vec::new();
        // LOAD_MODULE "lib"
        instrs.push(OpCode::LOAD_MODULE as u8);
        instrs.extend_from_slice(&lib_name_idx.to_le_bytes());
        // DUP
        instrs.push(OpCode::DUP as u8);
        // CONST "nonexistent"
        instrs.push(OpCode::CONST as u8);
        instrs.extend_from_slice(&missing_key_idx.to_le_bytes());
        // GET_ATTR → should push null
        instrs.push(OpCode::GET_ATTR as u8);
        // EQ with null
        instrs.push(OpCode::CONST as u8);
        instrs.extend_from_slice(&null_idx.to_le_bytes());
        instrs.push(OpCode::EQ as u8);
        instrs.push(OpCode::HALT as u8);
        instrs.push(0);
        main.add_function(Function::new("main".to_string(), 0, 0, instrs, ExceptionTable::new()));

        let bytes = main.to_bytes();
        let mut vm = VM::new(bytes);
        vm.loaded_modules.insert("lib".to_string(), lib);
        assert_eq!(vm.run().unwrap(), 0);
        // Stack top should be true (null == null)
        assert_eq!(vm.stack.pop().unwrap(), Value::Bool(true));
    }

    #[test]
    fn test_load_module_not_found_error() {
        let mut main = Module::new("main".to_string(), 1);
        let lib_name_idx = main.add_constant(Constant::String("nonexistent".to_string())) as u32;
        let mut instrs = Vec::new();
        instrs.push(OpCode::LOAD_MODULE as u8);
        instrs.extend_from_slice(&lib_name_idx.to_le_bytes());
        instrs.push(OpCode::HALT as u8);
        instrs.push(0);
        main.add_function(Function::new("main".to_string(), 0, 0, instrs, ExceptionTable::new()));

        let bytes = main.to_bytes();
        let mut vm = VM::new(bytes);
        let err = vm.run().unwrap_err();
        assert!(err.contains("not found"), "error was: {}", err);
    }

    #[test]
    fn test_load_module_arg_not_string_error() {
        let mut main = Module::new("main".to_string(), 1);
        let int_idx = main.add_constant(Constant::Integer(42)) as u32;
        let mut instrs = Vec::new();
        instrs.push(OpCode::LOAD_MODULE as u8);
        instrs.extend_from_slice(&int_idx.to_le_bytes());
        instrs.push(OpCode::HALT as u8);
        instrs.push(0);
        main.add_function(Function::new("main".to_string(), 0, 0, instrs, ExceptionTable::new()));

        let bytes = main.to_bytes();
        let mut vm = VM::new(bytes);
        let err = vm.run().unwrap_err();
        assert!(err.contains("must be a string constant"), "error was: {}", err);
    }

    #[test]
    fn test_call_imported_function() {
        // Library: export fn greet() { return 42; }
        let mut lib = Module::new("lib".to_string(), 1);
        let answer_idx = lib.add_constant(Constant::Integer(42)) as u32;
        let mut greet_instrs = Vec::new();
        greet_instrs.push(OpCode::CONST as u8);
        greet_instrs.extend_from_slice(&answer_idx.to_le_bytes());
        greet_instrs.push(OpCode::RET as u8);
        lib.add_function(Function::new(
            "main_greet".to_string(), 0, 0, greet_instrs, ExceptionTable::new(),
        ).with_flags(crate::module::FUNC_EXPORTED));

        // Main: import greet, call it, check result
        let mut main = Module::new("main".to_string(), 1);
        let lib_name_idx = main.add_constant(Constant::String("lib".to_string())) as u32;
        let greet_key_idx = main.add_constant(Constant::String("greet".to_string())) as u32;
        let expected_idx = main.add_constant(Constant::Integer(42)) as u32;

        let mut instrs = Vec::new();
        // LOAD_MODULE "lib"
        instrs.push(OpCode::LOAD_MODULE as u8);
        instrs.extend_from_slice(&lib_name_idx.to_le_bytes());
        // DUP
        instrs.push(OpCode::DUP as u8);
        // CONST "greet"
        instrs.push(OpCode::CONST as u8);
        instrs.extend_from_slice(&greet_key_idx.to_le_bytes());
        // GET_ATTR → closure for greet
        instrs.push(OpCode::GET_ATTR as u8);
        // STORE 0
        instrs.push(OpCode::STORE as u8);
        instrs.extend_from_slice(&0u32.to_le_bytes());
        // POP ModuleRef
        instrs.push(OpCode::POP as u8);
        // LOAD 0 (the closure)
        instrs.push(OpCode::LOAD as u8);
        instrs.extend_from_slice(&0u32.to_le_bytes());
        // CALL 0
        instrs.push(OpCode::CALL as u8);
        instrs.extend_from_slice(&0u32.to_le_bytes());
        // Compare with 42
        instrs.push(OpCode::CONST as u8);
        instrs.extend_from_slice(&expected_idx.to_le_bytes());
        instrs.push(OpCode::EQ as u8);
        instrs.push(OpCode::HALT as u8);
        instrs.push(0);
        main.add_function(Function::new("main".to_string(), 0, 0, instrs, ExceptionTable::new()));

        let bytes = main.to_bytes();
        let mut vm = VM::new(bytes);
        vm.loaded_modules.insert("lib".to_string(), lib);
        assert_eq!(vm.run().unwrap(), 0);
        assert_eq!(vm.stack.pop().unwrap(), Value::Bool(true)); // EQ result: true
    }

    #[test]
    fn test_native_function_via_flags() {
        // Test that a function with FUNC_NATIVE flag dispatches correctly
        let mut module = Module::new("main".to_string(), 1);
        let str_idx = module.add_constant(Constant::String("hello".to_string())) as u32;

        let mut instrs = Vec::new();
        // CONST "hello"
        instrs.push(OpCode::CONST as u8);
        instrs.extend_from_slice(&str_idx.to_le_bytes());
        // The native stub is registered under its plain name ("print") with the
        // FUNC_NATIVE flag; dispatch is by function index + flag.
        let native_fn_idx = module.add_constant(Constant::Function(1)) as u32; // function index 1

        instrs.push(OpCode::CONST as u8);
        instrs.extend_from_slice(&native_fn_idx.to_le_bytes());
        instrs.push(OpCode::CALL as u8);
        instrs.extend_from_slice(&1u32.to_le_bytes());
        instrs.push(OpCode::HALT as u8);
        instrs.push(0);

        module.add_function(Function::new("main".to_string(), 0, 0, instrs, ExceptionTable::new()));
        // Add a native stub function with FUNC_NATIVE flag, plain name.
        module.add_function(Function::new(
            "print".to_string(), 0, 0, vec![OpCode::RET as u8], ExceptionTable::new(),
        ).with_flags(crate::module::FUNC_NATIVE));

        let bytes = module.to_bytes();
        let mut vm = VM::new(bytes);
        assert_eq!(vm.run().unwrap(), 0);
    }

    #[test]
    fn test_get_attr_on_non_module_object_errors() {
        let asm = "
            .fn main
                const 42
                const \"key\"
                getattr
                halt 0
            .endfn
        ";
        let bc = assemble(asm).unwrap();
        let mut vm = VM::new(bc);
        let err = vm.run().unwrap_err();
        assert!(err.contains("GET_ATTR target must be an object or module"), "error was: {}", err);
    }

    // ---- Import/Export integration tests ----

    /// Helper: create a simple library module with exported functions.
    /// `exports`: list of `(name, return_value)` pairs.
    fn make_lib_module(exports: &[(&str, i64)]) -> Module {
        let mut lib = Module::new("lib".to_string(), 1);
        for (name, val) in exports {
            let val_idx = lib.add_constant(Constant::Integer(*val)) as u32;
            let mut instrs = Vec::new();
            instrs.push(OpCode::CONST as u8);
            instrs.extend_from_slice(&val_idx.to_le_bytes());
            instrs.push(OpCode::RET as u8);
            let scoped = format!("main_{}", name);
            lib.add_function(Function::new(
                scoped, 0, 0, instrs, ExceptionTable::new(),
            ).with_flags(crate::module::FUNC_EXPORTED));
        }
        lib
    }

    /// Helper: build a main module that imports names from "lib" and stores them.
    fn build_import_main(imports: &[&str], lib: &Module, extra_instrs: Option<Vec<u8>>) -> VM {
        let mut main = Module::new("main".to_string(), 1);
        let lib_name_idx = main.add_constant(Constant::String("lib".to_string())) as u32;
        // Pre-compute constant indices for import names
        let mut name_indices: Vec<u32> = Vec::new();
        for name in imports {
            let idx = main.add_constant(Constant::String(name.to_string())) as u32;
            name_indices.push(idx);
        }

        let mut instrs = Vec::new();
        // LOAD_MODULE "lib"
        instrs.push(OpCode::LOAD_MODULE as u8);
        instrs.extend_from_slice(&lib_name_idx.to_le_bytes());

        // For each import: DUP, CONST name, GET_ATTR, STORE slot
        for (i, &name_idx) in name_indices.iter().enumerate() {
            instrs.push(OpCode::DUP as u8);
            instrs.push(OpCode::CONST as u8);
            instrs.extend_from_slice(&name_idx.to_le_bytes());
            instrs.push(OpCode::GET_ATTR as u8);
            instrs.push(OpCode::STORE as u8);
            instrs.extend_from_slice(&(i as u32).to_le_bytes());
        }
        // POP the ModuleRef
        instrs.push(OpCode::POP as u8);

        // Append extra instructions if provided
        if let Some(extra) = extra_instrs {
            instrs.extend(extra);
        }

        // HALT if not already halting
        if instrs.last() != Some(&(OpCode::HALT as u8)) {
            instrs.push(OpCode::HALT as u8);
            instrs.push(0);
        }

        main.add_function(Function::new("main".to_string(), 0, 0, instrs, ExceptionTable::new()));
        let bytes = main.to_bytes();
        let mut vm = VM::new(bytes);
        vm.loaded_modules.insert("lib".to_string(), lib.clone());
        vm
    }

    #[test]
    fn test_import_single_function_call_it() {
        let lib = make_lib_module(&[("greet", 42)]);
        let extra: Vec<u8> = vec![
            // LOAD 0 (the closure), CALL 0
            OpCode::LOAD as u8, 0, 0, 0, 0,
            OpCode::CALL as u8, 0, 0, 0, 0,
        ];
        let mut vm = build_import_main(&["greet"], &lib, Some(extra));
        assert_eq!(vm.run().unwrap(), 0);
        assert_eq!(vm.stack.pop().unwrap(), Value::Integer(42));
    }

    #[test]
    fn test_import_multiple_functions() {
        let lib = make_lib_module(&[("foo", 10), ("bar", 20), ("baz", 30)]);
        // Call foo, bar, baz and sum the results
        let extra: Vec<u8> = {
            let mut v = Vec::new();
            // push foo()
            v.push(OpCode::LOAD as u8); v.extend_from_slice(&0u32.to_le_bytes());
            v.push(OpCode::CALL as u8); v.extend_from_slice(&0u32.to_le_bytes());
            // push bar()
            v.push(OpCode::LOAD as u8); v.extend_from_slice(&1u32.to_le_bytes());
            v.push(OpCode::CALL as u8); v.extend_from_slice(&0u32.to_le_bytes());
            // push baz()
            v.push(OpCode::LOAD as u8); v.extend_from_slice(&2u32.to_le_bytes());
            v.push(OpCode::CALL as u8); v.extend_from_slice(&0u32.to_le_bytes());
            // add foo + bar
            v.push(OpCode::ADD as u8);
            // add + baz
            v.push(OpCode::ADD as u8);
            v
        };
        let mut vm = build_import_main(&["foo", "bar", "baz"], &lib, Some(extra));
        assert_eq!(vm.run().unwrap(), 0);
        assert_eq!(vm.stack.pop().unwrap(), Value::Integer(60)); // 10+20+30
    }

    #[test]
    fn test_import_only_gets_exported_functions() {
        // Library: exported "pub_fn" returns 99, non-exported "priv_fn" returns 0
        let mut lib = Module::new("lib".to_string(), 1);
        // Private function
        let zero_idx = lib.add_constant(Constant::Integer(0)) as u32;
        let mut priv_instrs = Vec::new();
        priv_instrs.push(OpCode::CONST as u8);
        priv_instrs.extend_from_slice(&zero_idx.to_le_bytes());
        priv_instrs.push(OpCode::RET as u8);
        lib.add_function(Function::new(
            "main_priv_fn".to_string(), 0, 0, priv_instrs, ExceptionTable::new(),
        )); // no FUNC_EXPORTED flag
        // Public function
        let answer_idx = lib.add_constant(Constant::Integer(99)) as u32;
        let mut pub_instrs = Vec::new();
        pub_instrs.push(OpCode::CONST as u8);
        pub_instrs.extend_from_slice(&answer_idx.to_le_bytes());
        pub_instrs.push(OpCode::RET as u8);
        lib.add_function(Function::new(
            "main_pub_fn".to_string(), 0, 0, pub_instrs, ExceptionTable::new(),
        ).with_flags(crate::module::FUNC_EXPORTED));

        // Try to GET_ATTR "priv_fn" → should return null
        let mut main = Module::new("main".to_string(), 1);
        let lib_name_idx = main.add_constant(Constant::String("lib".to_string())) as u32;
        let priv_key_idx = main.add_constant(Constant::String("priv_fn".to_string())) as u32;
        let null_idx = main.add_constant(Constant::Null) as u32;

        let mut instrs = Vec::new();
        instrs.push(OpCode::LOAD_MODULE as u8);
        instrs.extend_from_slice(&lib_name_idx.to_le_bytes());
        instrs.push(OpCode::DUP as u8);
        instrs.push(OpCode::CONST as u8);
        instrs.extend_from_slice(&priv_key_idx.to_le_bytes());
        instrs.push(OpCode::GET_ATTR as u8);
        // compare with null
        instrs.push(OpCode::CONST as u8);
        instrs.extend_from_slice(&null_idx.to_le_bytes());
        instrs.push(OpCode::EQ as u8);
        instrs.push(OpCode::HALT as u8);
        instrs.push(0);
        main.add_function(Function::new("main".to_string(), 0, 0, instrs, ExceptionTable::new()));

        let bytes = main.to_bytes();
        let mut vm = VM::new(bytes);
        vm.loaded_modules.insert("lib".to_string(), lib);
        assert_eq!(vm.run().unwrap(), 0);
        assert_eq!(vm.stack.pop().unwrap(), Value::Bool(true)); // null == null → true
    }

    #[test]
    fn test_import_function_with_argument() {
        // Library: export fn double(x) { return x + x; }
        let mut lib = Module::new("lib".to_string(), 1);
        let mut instrs = Vec::new();
        // LOAD 0, LOAD 0, ADD, RET
        instrs.push(OpCode::LOAD as u8);
        instrs.extend_from_slice(&0u32.to_le_bytes());
        instrs.push(OpCode::LOAD as u8);
        instrs.extend_from_slice(&0u32.to_le_bytes());
        instrs.push(OpCode::ADD as u8);
        instrs.push(OpCode::RET as u8);
        lib.add_function(Function::new(
            "main_double".to_string(), 1, 0, instrs, ExceptionTable::new(),
        ).with_flags(crate::module::FUNC_EXPORTED));

        // Main: import double, call double(21)
        let extra: Vec<u8> = {
            let mut v = Vec::new();
            // push 21
            v.push(OpCode::CONST as u8);
            let idx = 0u32; // will be adjusted below
            v.extend_from_slice(&idx.to_le_bytes());
            // LOAD 0 (the closure)
            v.push(OpCode::LOAD as u8);
            v.extend_from_slice(&0u32.to_le_bytes());
            // CALL 1
            v.push(OpCode::CALL as u8);
            v.extend_from_slice(&1u32.to_le_bytes());
            v
        };

        let mut main = Module::new("main".to_string(), 1);
        let lib_name_idx = main.add_constant(Constant::String("lib".to_string())) as u32;
        let double_key_idx = main.add_constant(Constant::String("double".to_string())) as u32;
        let val21_idx = main.add_constant(Constant::Integer(21)) as u32;

        let mut instrs = Vec::new();
        instrs.push(OpCode::LOAD_MODULE as u8);
        instrs.extend_from_slice(&lib_name_idx.to_le_bytes());
        instrs.push(OpCode::DUP as u8);
        instrs.push(OpCode::CONST as u8);
        instrs.extend_from_slice(&double_key_idx.to_le_bytes());
        instrs.push(OpCode::GET_ATTR as u8);
        instrs.push(OpCode::STORE as u8);
        instrs.extend_from_slice(&0u32.to_le_bytes());
        instrs.push(OpCode::POP as u8);
        // push 21
        instrs.push(OpCode::CONST as u8);
        instrs.extend_from_slice(&val21_idx.to_le_bytes());
        // LOAD 0, CALL 1
        instrs.push(OpCode::LOAD as u8);
        instrs.extend_from_slice(&0u32.to_le_bytes());
        instrs.push(OpCode::CALL as u8);
        instrs.extend_from_slice(&1u32.to_le_bytes());
        instrs.push(OpCode::HALT as u8);
        instrs.push(0);
        main.add_function(Function::new("main".to_string(), 0, 0, instrs, ExceptionTable::new()));

        let bytes = main.to_bytes();
        let mut vm = VM::new(bytes);
        vm.loaded_modules.insert("lib".to_string(), lib);
        assert_eq!(vm.run().unwrap(), 0);
        assert_eq!(vm.stack.pop().unwrap(), Value::Integer(42));
    }

    #[test]
    fn test_import_chain_two_modules() {
        // Module A exports fn a() { return 10; }
        // Module B exports fn b() { return 20; }
        // Module C imports a and b, calls both, adds results.
        let mut mod_a = Module::new("a".to_string(), 1);
        let ten_idx = mod_a.add_constant(Constant::Integer(10)) as u32;
        let mut a_instrs = Vec::new();
        a_instrs.push(OpCode::CONST as u8);
        a_instrs.extend_from_slice(&ten_idx.to_le_bytes());
        a_instrs.push(OpCode::RET as u8);
        mod_a.add_function(Function::new(
            "main_a".to_string(), 0, 0, a_instrs, ExceptionTable::new(),
        ).with_flags(crate::module::FUNC_EXPORTED));

        let mut mod_b = Module::new("b".to_string(), 1);
        let twenty_idx = mod_b.add_constant(Constant::Integer(20)) as u32;
        let mut b_instrs = Vec::new();
        b_instrs.push(OpCode::CONST as u8);
        b_instrs.extend_from_slice(&twenty_idx.to_le_bytes());
        b_instrs.push(OpCode::RET as u8);
        mod_b.add_function(Function::new(
            "main_b".to_string(), 0, 0, b_instrs, ExceptionTable::new(),
        ).with_flags(crate::module::FUNC_EXPORTED));

        // Module C
        let mut mod_c = Module::new("c".to_string(), 1);
        let a_name_idx = mod_c.add_constant(Constant::String("a".to_string())) as u32;
        let b_name_idx = mod_c.add_constant(Constant::String("b".to_string())) as u32;
        let a_key_idx = mod_c.add_constant(Constant::String("a".to_string())) as u32;
        let b_key_idx = mod_c.add_constant(Constant::String("b".to_string())) as u32;

        let mut instrs = Vec::new();
        // LOAD_MODULE "a"
        instrs.push(OpCode::LOAD_MODULE as u8);
        instrs.extend_from_slice(&a_name_idx.to_le_bytes());
        instrs.push(OpCode::DUP as u8);
        instrs.push(OpCode::CONST as u8);
        instrs.extend_from_slice(&a_key_idx.to_le_bytes());
        instrs.push(OpCode::GET_ATTR as u8);
        instrs.push(OpCode::STORE as u8);
        instrs.extend_from_slice(&0u32.to_le_bytes());
        instrs.push(OpCode::POP as u8);
        // LOAD_MODULE "b"
        instrs.push(OpCode::LOAD_MODULE as u8);
        instrs.extend_from_slice(&b_name_idx.to_le_bytes());
        instrs.push(OpCode::DUP as u8);
        instrs.push(OpCode::CONST as u8);
        instrs.extend_from_slice(&b_key_idx.to_le_bytes());
        instrs.push(OpCode::GET_ATTR as u8);
        instrs.push(OpCode::STORE as u8);
        instrs.extend_from_slice(&1u32.to_le_bytes());
        instrs.push(OpCode::POP as u8);
        // Call a()
        instrs.push(OpCode::LOAD as u8);
        instrs.extend_from_slice(&0u32.to_le_bytes());
        instrs.push(OpCode::CALL as u8);
        instrs.extend_from_slice(&0u32.to_le_bytes());
        // Call b()
        instrs.push(OpCode::LOAD as u8);
        instrs.extend_from_slice(&1u32.to_le_bytes());
        instrs.push(OpCode::CALL as u8);
        instrs.extend_from_slice(&0u32.to_le_bytes());
        // Add
        instrs.push(OpCode::ADD as u8);
        instrs.push(OpCode::HALT as u8);
        instrs.push(0);
        mod_c.add_function(Function::new("main".to_string(), 0, 0, instrs, ExceptionTable::new()));

        let bytes = mod_c.to_bytes();
        let mut vm = VM::new(bytes);
        vm.loaded_modules.insert("a".to_string(), mod_a);
        vm.loaded_modules.insert("b".to_string(), mod_b);
        assert_eq!(vm.run().unwrap(), 0);
        assert_eq!(vm.stack.pop().unwrap(), Value::Integer(30));
    }

    #[test]
    fn test_import_then_reimport_same_module() {
        // Loading the same module twice should work (second load is independent)
        let lib = make_lib_module(&[("val", 77)]);
        let mut main = Module::new("main".to_string(), 1);
        let lib_name_idx = main.add_constant(Constant::String("lib".to_string())) as u32;
        let val_key_idx = main.add_constant(Constant::String("val".to_string())) as u32;

        let mut instrs = Vec::new();
        // First LOAD_MODULE
        instrs.push(OpCode::LOAD_MODULE as u8);
        instrs.extend_from_slice(&lib_name_idx.to_le_bytes());
        // GET_ATTR "val" → store 0
        instrs.push(OpCode::DUP as u8);
        instrs.push(OpCode::CONST as u8);
        instrs.extend_from_slice(&val_key_idx.to_le_bytes());
        instrs.push(OpCode::GET_ATTR as u8);
        instrs.push(OpCode::STORE as u8);
        instrs.extend_from_slice(&0u32.to_le_bytes());
        instrs.push(OpCode::POP as u8);
        // Second LOAD_MODULE (same lib)
        instrs.push(OpCode::LOAD_MODULE as u8);
        instrs.extend_from_slice(&lib_name_idx.to_le_bytes());
        // GET_ATTR "val" → store 1
        instrs.push(OpCode::DUP as u8);
        instrs.push(OpCode::CONST as u8);
        instrs.extend_from_slice(&val_key_idx.to_le_bytes());
        instrs.push(OpCode::GET_ATTR as u8);
        instrs.push(OpCode::STORE as u8);
        instrs.extend_from_slice(&1u32.to_le_bytes());
        instrs.push(OpCode::POP as u8);
        // Call both and compare
        instrs.push(OpCode::LOAD as u8);
        instrs.extend_from_slice(&0u32.to_le_bytes());
        instrs.push(OpCode::CALL as u8);
        instrs.extend_from_slice(&0u32.to_le_bytes());
        instrs.push(OpCode::LOAD as u8);
        instrs.extend_from_slice(&1u32.to_le_bytes());
        instrs.push(OpCode::CALL as u8);
        instrs.extend_from_slice(&0u32.to_le_bytes());
        instrs.push(OpCode::EQ as u8);
        instrs.push(OpCode::HALT as u8);
        instrs.push(0);
        main.add_function(Function::new("main".to_string(), 0, 0, instrs, ExceptionTable::new()));

        let bytes = main.to_bytes();
        let mut vm = VM::new(bytes);
        vm.loaded_modules.insert("lib".to_string(), lib);
        assert_eq!(vm.run().unwrap(), 0);
        assert_eq!(vm.stack.pop().unwrap(), Value::Bool(true)); // both returned 77
    }

    #[test]
    fn test_import_function_that_calls_another_in_same_module() {
        // Library: inner returns 5, outer returns inner() + 10
        // Export only outer. outer calls inner internally.
        let mut lib = Module::new("lib".to_string(), 1);
        let five_idx = lib.add_constant(Constant::Integer(5)) as u32;
        let ten_idx = lib.add_constant(Constant::Integer(10)) as u32;

        // inner (function index 0) — added first
        let mut inner_instrs = Vec::new();
        inner_instrs.push(OpCode::CONST as u8);
        inner_instrs.extend_from_slice(&five_idx.to_le_bytes());
        inner_instrs.push(OpCode::RET as u8);
        lib.add_function(Function::new(
            "main_inner".to_string(), 0, 0, inner_instrs, ExceptionTable::new(),
        )); // not exported, index 0

        // outer (function index 1): call inner (func 0), add 10, ret
        let inner_fn_idx = lib.add_constant(Constant::Function(0)) as u32;
        let mut outer_instrs = Vec::new();
        outer_instrs.push(OpCode::CONST as u8);
        outer_instrs.extend_from_slice(&inner_fn_idx.to_le_bytes());
        outer_instrs.push(OpCode::CALL as u8);
        outer_instrs.extend_from_slice(&0u32.to_le_bytes());
        outer_instrs.push(OpCode::CONST as u8);
        outer_instrs.extend_from_slice(&ten_idx.to_le_bytes());
        outer_instrs.push(OpCode::ADD as u8);
        outer_instrs.push(OpCode::RET as u8);
        lib.add_function(Function::new(
            "main_outer".to_string(), 0, 0, outer_instrs, ExceptionTable::new(),
        ).with_flags(crate::module::FUNC_EXPORTED));

        // Main: import outer, call it
        let extra: Vec<u8> = vec![
            OpCode::LOAD as u8, 0, 0, 0, 0,
            OpCode::CALL as u8, 0, 0, 0, 0,
        ];
        let mut vm = build_import_main(&["outer"], &lib, Some(extra));
        assert_eq!(vm.run().unwrap(), 0);
        assert_eq!(vm.stack.pop().unwrap(), Value::Integer(15)); // 5 + 10
    }

    #[test]
    fn test_import_with_empty_module() {
        // Library with no exported functions
        let lib = Module::new("lib".to_string(), 1);
        // Main: import something that doesn't exist → should get null
        let mut main = Module::new("main".to_string(), 1);
        let lib_name_idx = main.add_constant(Constant::String("lib".to_string())) as u32;
        let key_idx = main.add_constant(Constant::String("nothing".to_string())) as u32;
        let null_idx = main.add_constant(Constant::Null) as u32;

        let mut instrs = Vec::new();
        instrs.push(OpCode::LOAD_MODULE as u8);
        instrs.extend_from_slice(&lib_name_idx.to_le_bytes());
        instrs.push(OpCode::DUP as u8);
        instrs.push(OpCode::CONST as u8);
        instrs.extend_from_slice(&key_idx.to_le_bytes());
        instrs.push(OpCode::GET_ATTR as u8);
        instrs.push(OpCode::CONST as u8);
        instrs.extend_from_slice(&null_idx.to_le_bytes());
        instrs.push(OpCode::EQ as u8);
        instrs.push(OpCode::HALT as u8);
        instrs.push(0);
        main.add_function(Function::new("main".to_string(), 0, 0, instrs, ExceptionTable::new()));

        let bytes = main.to_bytes();
        let mut vm = VM::new(bytes);
        vm.loaded_modules.insert("lib".to_string(), lib);
        assert_eq!(vm.run().unwrap(), 0);
        assert_eq!(vm.stack.pop().unwrap(), Value::Bool(true));
    }
}