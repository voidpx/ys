use std::{
    cell::{RefCell, UnsafeCell}, collections::{HashMap, HashSet, VecDeque}, ops::{Deref, DerefMut}, sync::{Arc, Condvar, Mutex, MutexGuard, RwLock, atomic::{AtomicU32, AtomicU64, Ordering::{Acquire, Release}}}, thread::{self, JoinHandle},
};

use crate::{
    builtin, mloader::{ModuleLoader, YS_MLOADER}, module::{CallResult, Constant, Function, Module}, native::{self, NATIVE_MODULE_LOADER}, opcodes::OpCode, utility::Monitored, vm::{
        Value::ClosureRef, YrState::{RUNNABLE, STOPPED, WAITING}, YsErrorKind::{CustomError, DivisionByZero, IndexOutOfBounds, RuntimeError, StackUnderflow, TypeError, VMError},
    },
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum YsErrorKind {
    CompileError,
    RuntimeError,
    VMError,
    TypeError,
    ReferenceError,
    DivisionByZero,
    StackUnderflow,
    IndexOutOfBounds,
    IllegalArgument,
    NullPointer,
    CustomError(String),
}

impl From<&str> for YsErrorKind {
    fn from(value: &str) -> Self {
        match value {
            "CompileError" => Self::CompileError,
            "RuntimeError" => Self::RuntimeError,
            "VMError" => Self::VMError,
            "TypeError" => Self::TypeError,
            "ReferenceError" => Self::ReferenceError,
            "DivisionByZero" => Self::DivisionByZero,
            "StackUnderflow" => Self::StackUnderflow,
            "IndexOutOfBounds" => Self::IndexOutOfBounds,
            "IllegalArgument" => Self::IllegalArgument,
            "NullPointer" => Self::NullPointer,
            _ => Self::CustomError(value.to_string())
        }
    }
}

impl Deref for YsErrorKind {
    type Target = str;

    fn deref(&self) -> &Self::Target {
        match self {
            Self::CompileError => "CompileError",
            Self::RuntimeError => "RuntimeError",
            Self::VMError => "VMError",
            Self::TypeError => "TypeError",
            Self::ReferenceError => "ReferenceError",
            Self::DivisionByZero => "DivisionByZero",
            Self::StackUnderflow => "StackUnderflow",
            Self::IndexOutOfBounds => "IndexOutOfBounds",
            Self::IllegalArgument => "IllegalArgument",
            Self::NullPointer => "NullPointer",
            Self::CustomError(s) => s.as_str()
        
        }
    }
}

impl ToString for YsErrorKind {
    fn to_string(&self) -> String {
        (**self).to_owned()
    }
}

/// Ys runtime error
#[derive(Debug, Clone)]
pub struct YsError {
    pub kind: String,
    pub message: Option<String>,
    pub cause: Value, // cause YsError
    pub stack_trace: StackTrace
}

#[derive(Debug, Clone)]
pub struct StackTrace {
    frames: Vec<StackFrame>
}

impl StackTrace {
    pub fn new(frames: Vec<StackFrame>) -> Self {
        Self { frames }
    }

    pub fn format(&self) -> String {
        let mut result = String::new();
        for frame in self.frames.iter().by_ref().rev() {
            result.push_str(&frame.format());
            result.push('\n');
        }
        result
    }
}

impl YsError {

    fn capture_stack_trace(vm: &YsVM) -> StackTrace {
       let mut st = Vec::new();
        if let Some(ref cur_yr) = cur_yr() {
            vm.capture_stack_trace(&mut st, &cur_yr.state().call_stack);
        }
        StackTrace::new(st) 
    }

    pub fn with_kind(vm: &YsVM, kind: YsErrorKind) -> Self {
        Self{kind: kind.to_string(), message:None, cause: Value::Null, stack_trace: Self::capture_stack_trace(vm)}
    }

    pub fn with_message(vm: &YsVM, message: String) -> Self {
        Self{kind: YsErrorKind::RuntimeError.to_string(), message: Some(message),
             cause: Value::Null, stack_trace: Self::capture_stack_trace(vm)}
    }

    pub fn with_kind_message(vm: &YsVM, kind: YsErrorKind, message: String) -> Self {
        Self{kind: kind.to_string(), message: Some(message), cause: Value::Null, stack_trace: Self::capture_stack_trace(vm)}
    }

    pub fn get_kind(&self, vm: &YsVM) -> Value {
        Value::StringRef(vm.heap.alloc_string(self.kind.clone()))
    }

    pub fn get_message(&self, vm: &YsVM) -> Value {
        self.message.clone().map_or(Value::Null, |msg| Value::StringRef(vm.heap.alloc_string(msg)))
    }

    pub fn get_cause(&self, _vm: &YsVM) -> Value {
        self.cause
    }

    pub fn get_stack_trace(&self, vm: &YsVM) -> Value {
        Value::StringRef(vm.heap.alloc_string(self.stack_trace.format()))
    }
}

#[derive(Debug, Clone, Copy)]
pub struct LoadedModule {
    module: &'static Module,
    exports: &'static UnsafeCell<HashMap<String, Value>>,
}

impl LoadedModule {
    pub fn new(module: &'static Module) -> Self {
        Self {module, exports: Box::leak(Box::new(UnsafeCell::new(HashMap::new())))}
    }

    pub fn add_export(&self, name: String, v: Value) -> &Self {
        let m = unsafe {
            &mut *self.exports.get()
        };
        m.insert(name, v);
        self
    }
    pub fn get_exports(&self) -> &HashMap<String, Value> {
        let m = unsafe {
            &mut *self.exports.get()
        };
        m
    }
}

#[derive(Debug, Clone)]
pub struct ModuleList {
    pub modules: Vec<LoadedModule>,
    pub module_refs: HashMap<String, usize>,
    pub path_refs: HashMap<String, usize>,
}

impl ModuleList {
    pub fn new() -> Self {
        Self {
            modules: Vec::new(),
            module_refs: HashMap::new(),
            path_refs: HashMap::new(),
        }
    }
}

/// Stack frame information for debugging
#[derive(Debug, Clone)]
pub struct StackFrame {
    pub mod_name: String,
    pub function_name: String,
    pub instruction_pointer: usize,
    pub source_line: Option<u32>,
}

impl StackFrame {
    pub fn new(
        mod_name: String,
        function_name: String,
        instruction_pointer: usize,
        source_line: Option<u32>,
    ) -> Self {
        StackFrame {
            mod_name,
            function_name,
            instruction_pointer,
            source_line,
        }
    }

    pub fn format(&self) -> String {
        if let Some(line) = self.source_line {
            format!("  at {}:{}() [line {}]", self.mod_name, self.function_name, line)
        } else {
            format!(
                "  at {}:{}() [ip: 0x{:x}]", self.mod_name,
                self.function_name, self.instruction_pointer
            )
        }
    }
}

#[derive(Debug, Copy, Clone, PartialEq)]
pub enum Value {
    Null,
    Integer(i64),
    Float(f64),
    Bool(bool),
    StringRef(usize),    // Index into Heap
    ObjectRef(usize),    // Index into Heap
    ArrayRef(usize),     // Index into Heap
    ByteArrayRef(usize), // Index into Heap
    ClosureRef(usize),   // Index into Heap (Closure object)
    ModuleRef(usize),    // Index into vm loaded modules
    RangeRef(usize), // Index into Heap (Range object)
    IteratorRef(usize), // Index into Heap (Iterator object)
    ErrorRef(usize),
    YrRef(u64) // yr id
}

impl Value {

    pub fn getInt(&self) -> Result<i64, YsError> {
        match self {
            Value::Integer(i) => Ok(*i),
            Value::Bool(b) => Ok(*b as i64),
            _ => {return Err(YsError::with_kind_message(&cur_vm(), TypeError, "Value is not an integer".to_string()));}
        }
    }

    pub fn getFloat(&self) -> Result<f64, YsError> {
        match self {
            Value::Float(f) => Ok(*f),
            Value::Integer(i) => Ok(*i as f64),
            Value::Bool(b) => Ok(*b as i64 as f64),
            _ => {return Err(YsError::with_kind_message(&cur_vm(), TypeError, "Value is not an float".to_string()));}
        }
    }

    pub fn getBool(&self) -> Result<bool, YsError> {
        match self {
            Value::Bool(b) => Ok(*b),
            _ => {return Err(YsError::with_kind_message(&cur_vm(), TypeError, "Value is not an bool".to_string()));}
        }
    }

    pub fn format(&self, heap: &Heap) -> String {
        let mut visited = HashSet::new();
        self.format_recursive(heap, &mut visited)
    }

    fn format_recursive(&self, heap: &Heap, visited: &mut HashSet<usize>) -> String {
        match self {
            Value::Null => "null".to_string(),
            Value::Integer(i) => i.to_string(),
            Value::Float(f) => f.to_string(),
            Value::Bool(b) => b.to_string(),
            Value::StringRef(idx) => match heap.get_string(*idx) {
                Ok(s) => format!("\"{}\"", s),
                Err(_) => format!("StringRef(<invalid index {}>)", idx),
            },
            Value::ArrayRef(idx) => match heap.get_array(*idx) {
                Ok(array) => {
                    let mut parts = Vec::new();
                    for v in array {
                        parts.push(v.format_recursive(heap, visited));
                    }
                    format!("[ {} ]", parts.join(", "))
                }
                Err(_) => format!("ArrayRef(<invalid index {}>)", idx),
            },
            Value::ByteArrayRef(idx) => match heap.get_byte_array(*idx) {
                Ok(bytes) => format!("ByteArrayRef(<{} bytes>)", bytes.len()),
                Err(_) => format!("ByteArrayRef(<invalid index {}>)", idx),
            },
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
            Value::ErrorRef(idx) => {
                format!("<error at {}>", idx)
            }
            Value::RangeRef(idx) => {
                match heap.get_range(*idx) {
                    Ok(range) => {
                        if range.is_empty() {
                            return "Range(EMPTY)".to_string();
                        }
                        let step_str = if range.step == 1 { "".to_string() } else { format!(", step: {}", range.step) };
                        let inclusive_str = if range.inclusive { ", inclusive" } else { "" };
                        format!("Range(first: {}, last: {}{}{})", range.first, range.last, step_str, inclusive_str)
                    }
                    Err(_) => format!("RangeRef(<invalid index {}>)", idx),
                }
            }
            Value::IteratorRef(idx) => {
                match heap.get_iterator(*idx) {
                    Ok(iter) => {
                        format!("Iterator(source: {:?}, pos: {}, keys: {:?})", iter.source, iter.pos, iter.keys)
                    }
                    Err(_) => format!("IteratorRef(<invalid index {}>)", idx),
                }
            }
            Value::YrRef(id) => {
               format!("Y routine(id: {})", id)
            }

        }
    }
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
pub enum UpValue {
    Open {
        frame_index: usize,
        slot_index: usize,
    },
    Closed(Value),
}

impl UpValue {
    pub fn new(frame_index: usize, slot_index: usize) -> Self {
        UpValue::Open {
            frame_index,
            slot_index,
        }
    }

    pub fn close(&mut self, value: Value) {
        *self = UpValue::Closed(value);
    }
}

#[derive(Debug, Clone)]
pub struct Closure {
    pub module_idx: usize, // Index into VM.modules
    pub func_idx: usize,   // Index into Module.functions
    pub upvalues: Vec<usize>,
    pub this: Option<Value>,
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
    Range(RangeValue),
    Iterator(IteratorValue),
    Error(YsError),
}

#[derive(Debug)]
pub struct Heap {
    lock: RwLock<()>,
    pub objects: UnsafeCell<Vec<HeapObject>>,
    pub free_list: UnsafeCell<Vec<usize>>,
    pub allocations_since_gc: AtomicU64,
}
unsafe impl Send for Heap {}
unsafe impl Sync for Heap {}

impl Heap {

    pub fn get_vm(&self) -> Arc<YsVM> {
        cur_vm()
    }

    pub fn new() -> Self {
        Heap {
            lock: RwLock::new(()),
            objects: UnsafeCell::new(Vec::new()),
            free_list: UnsafeCell::new(Vec::new()),
            allocations_since_gc: AtomicU64::new(0),
        }
    }

    pub fn alloc_error(&self, error: YsError) -> usize {
        self.alloc(HeapObject::Error(error))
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

    pub fn alloc_range(&self, range: RangeValue) -> usize {
        self.alloc(HeapObject::Range(range))
    }

    pub fn alloc_iterator(&self, iter: IteratorValue) -> usize {
        self.alloc(HeapObject::Iterator(iter))
    }

    fn alloc(&self, obj: HeapObject) -> usize {
        let _lock = self.lock.write().unwrap();
        let objects = unsafe { &mut *self.objects.get() };
        let free_list = unsafe { &mut *self.free_list.get() };
        self.allocations_since_gc
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        if let Some(idx) = free_list.pop() {
            objects[idx] = obj;
            idx
        } else {
            let idx = objects.len();
            objects.push(obj);
            idx
        }
    }

    fn get_heap_object(&self, idx: usize) -> Result<&mut HeapObject, YsError> {
        unsafe { &mut *self.objects.get() }
            .get_mut(idx)
            .ok_or_else(|| YsError::with_kind_message(&self.get_vm(), IndexOutOfBounds, format!("Heap index {} is out of bounds", idx)))
    }


    pub fn get_error(&self, idx: usize) -> Result<&mut YsError, YsError> {
        match self.get_heap_object(idx)? {
            HeapObject::Error(e) => Ok(e),
            _ => Err(YsError::with_kind_message(&self.get_vm(), IndexOutOfBounds, format!("Heap index {} is not an Error", idx))),
        }
    }

    pub fn get_upvalue(&self, idx: usize) -> Result<&mut UpValue, YsError> {
        match self.get_heap_object(idx)? {
            HeapObject::UpValue(s) => Ok(s),
            _ => Err(YsError::with_kind_message(&self.get_vm(), IndexOutOfBounds, format!("Heap index {} is not an UpValue", idx))),
        }
    }

    pub fn get_string(&self, idx: usize) -> Result<&mut String, YsError> {
        match self.get_heap_object(idx)? {
            HeapObject::String(s) => Ok(s),
            _ => Err(YsError::with_kind_message(&self.get_vm(), IndexOutOfBounds, format!("Heap index {} is not a String", idx))),
        }
    }

    pub fn get_string_mut(&mut self, idx: usize) -> Result<&mut String, YsError> {
        match self.get_heap_object(idx)? {
            HeapObject::String(s) => Ok(s),
            _ => Err(YsError::with_kind_message(&self.get_vm(), IndexOutOfBounds, format!("Heap index {} is not a String", idx))),
        }
    }

    pub fn get_object(&self, idx: usize) -> Result<&mut HashMap<String, Value>, YsError> {
        match self.get_heap_object(idx)? {
            HeapObject::Object(map) => Ok(map),
            _ => Err(YsError::with_kind_message(&self.get_vm(), IndexOutOfBounds, format!("Heap index {} is not an Object", idx))),
        }
    }

    pub fn get_byte_array(&self, idx: usize) -> Result<&mut Vec<u8>, YsError> {
        match self.get_heap_object(idx)? {
            HeapObject::ByteArray(bytes) => Ok(bytes),
            _ => Err(YsError::with_kind_message(&self.get_vm(), IndexOutOfBounds, format!("Heap index {} is not a ByteArray", idx))),
        }
    }

    pub fn get_array(&self, idx: usize) -> Result<&mut Vec<Value>, YsError> {
        match self.get_heap_object(idx)? {
            HeapObject::Array(array) => Ok(array),
            _ => Err(YsError::with_kind_message(&self.get_vm(), IndexOutOfBounds, format!("Heap index {} is not an Array", idx))),
        }
    }

    pub fn get_closure(&self, idx: usize) -> Result<&mut Closure, YsError> {
        match self.get_heap_object(idx)? {
            HeapObject::Closure(closure) => Ok(closure),
            _ => Err(YsError::with_kind_message(&self.get_vm(), IndexOutOfBounds, format!("Heap index {} is not a Closure", idx))),
        }
    }

    pub fn get_range(&self, idx: usize) -> Result<&mut RangeValue, YsError> {
         match self.get_heap_object(idx)? {
            HeapObject::Range(closure) => Ok(closure),
            _ => Err(YsError::with_kind_message(&self.get_vm(), IndexOutOfBounds, format!("Heap index {} is not a Range", idx))),
        }
    }

    pub fn get_iterator(&self, idx: usize) -> Result<&mut IteratorValue, YsError> {
        match self.get_heap_object(idx)? {
            HeapObject::Iterator(it) => Ok(it),
            _ => Err(YsError::with_kind_message(&self.get_vm(), IndexOutOfBounds, format!("Heap index {} is not an Iterator", idx))),
        }
    }

}

#[derive(Debug, Clone)]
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

    pub fn pop(&mut self) -> Result<Value, YsError> {
        self.data.pop().ok_or_else(|| YsError::with_kind(&cur_vm(), StackUnderflow))
    }

    pub fn peek(&self) -> Result<Value, YsError> {
        self.data
            .last()
            .cloned()
            .ok_or_else(|| YsError::with_kind_message(&cur_vm(), VMError, "Stack is empty".to_string()))
    }

    pub fn len(&self) -> usize {
        self.data.len()
    }

    pub fn is_empty(&self) -> bool {
        self.data.is_empty()
    }
}

#[derive(Debug, Clone)]
pub struct CallStack {
    pub frames: Vec<CallFrame>,
    pub current_exception: Option<YsError>,
    pub pending_rethrow: Option<YsError>,
    pub stack_trace: Vec<StackFrame>,
}

impl CallStack {
    pub fn new() -> Self {
        CallStack {
            frames: Vec::new(),
            current_exception: None,
            pending_rethrow: None,
            stack_trace: Vec::new(),
        }
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.frames.len()
    }

    #[inline]
    pub fn get_current_frame(&self) -> Option<&CallFrame> {
        self.frames.last()
    }

    pub fn get_current_frame_index(&self) -> Option<usize> {
        if self.frames.len() > 0 {
            Some(self.frames.len() - 1)
        } else {
            None
        }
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
    module: &'static Module,
    func: &'static Function,
    pub ip: usize,
    pub local_variables: Vec<(Value, i64)>,
    pub closure: Value,
    pub function_name: String,
}

impl CallFrame {
    pub fn new(
        vm: &YsVM,
        module_idx: usize,
        func_idx: usize,
        ip: usize,
        locals: Vec<Value>,
        closure: Value,
    ) -> Result<Self, YsError> {
        let mut loc = Vec::with_capacity(locals.len());
        for v in &locals {
            loc.push((*v, -1 as i64)); // not referenced by any inner closure initially
        }
        let module = vm.get_module(module_idx)?;
        let func = module.module.get_function(func_idx).ok_or_else(|| {
            YsError::with_kind_message(&cur_vm(), VMError, format!("Function not found, index: {}, module: {}", func_idx, module.module.name))
        })?;
        Ok(CallFrame {
            module_idx: module_idx,
            func_index: func_idx,
            module: &module.module,
            func: func,
            ip: ip,
            local_variables: loc,
            closure: closure,
            function_name: func.name.clone(),
        })
    }

    pub fn get_closure<'a>(&self, heap: &'a Heap) -> Option<&'a Closure> {
        if let Value::ClosureRef(idx) = self.closure {
            let r = heap.get_closure(idx).ok();
            r.map(|c| &*c)
        } else {
            None
        }
    }

    pub fn close_upvalues(&self, heap: &Heap) {
        self.local_variables.iter().filter(|(v, i)| *i >= 0)
            .map(|(v, i)| (v, heap.get_upvalue(*i as usize)))
            .filter(|(_, u)| u.is_ok())
            .for_each(|(v, r)|r.unwrap().close(*v));
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum YrState {
    RUNNABLE,
    RUNNING,
    WAITING,
    STOPPED,
}

#[derive(Debug, Clone)]
pub struct YrExecState {
    state: YrState,
    stack: Stack,
    call_stack: CallStack,
    ret_value: Option<Value>,
    error: Option<YsError>, // unhandled error

    exec_thread_id: i64, // -1 means any thread can execute this
    watchers: Vec<Arc<YsRoutine>>,
}

impl YrExecState {
    pub fn new() -> Self {
        Self {
            state: RUNNABLE,
            stack: Stack::new(),
            call_stack: CallStack::new(),
            ret_value: None,
            error: None,
            // stack_trace: Vec::new(),
            exec_thread_id: -1,
            watchers: Vec::new(),
        }
    }
}

#[derive(Debug)]
pub struct YsRoutine {
    pub id: u64,
    pub vm: Arc<YsVM>,
    closure: Value,
    args: Vec<Value>,

    lock: Mutex<()>, // protect exec_state
    exec_state: UnsafeCell<YrExecState>,
}

unsafe impl Sync for YsRoutine {}

impl YsRoutine {
    fn new(vm: Arc<YsVM>, id: u64, closure: Value, args: Vec<Value>) -> Self {
        Self {
            id: id,
            vm: vm.clone(),
            closure: closure,
            args,
            lock: Mutex::new(()),
            exec_state: UnsafeCell::new(YrExecState::new()),
        }
    }

    pub fn lock(&self) -> MutexGuard<'_, ()> {
        self.lock.lock().unwrap()
    }

    pub fn unlock(&self, lock: MutexGuard<()>) {
        drop(lock);
    }

    pub fn state(&self) -> &mut YrExecState {
        unsafe { &mut *self.exec_state.get() }
    }

    pub fn add_watcher(&self, w: Arc<YsRoutine>) {
        let s = self.state();
        s.watchers.push(w);
    }

    pub fn wake_up(self: &Arc<Self>) {
        {
            let _lock = self.lock();
            assert!(self.state().state == WAITING);
        }
        self.vm.runq.enqueue(self.clone());
    }

    /// lock() was held when entering
    pub fn exit(self: &Arc<Self>) {
        let s = self.state();
        s.watchers.iter().for_each(|w| w.wake_up());
        s.watchers.clear();
    }

}

static THREAD_ID_COUNTER: AtomicU64 = AtomicU64::new(0);
#[derive(Debug)]
pub struct YsThread {
    id: u64,
    vm: Arc<YsVM>,
    handle: Option<JoinHandle<()>>,
    cur_yr: Option<Arc<YsRoutine>>,
}

impl YsThread {
    pub fn new(vm: Arc<YsVM>) -> Self {
        Self {
            handle: None,
            cur_yr: None,
            id: THREAD_ID_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            vm,
        }
    }
}

#[derive(Debug)]
pub struct YsVM {
    pub _lock: Mutex<()>,
    pub heap: Heap,

    pub workers: RwLock<HashMap<u64, Arc<YsThread>>>,
    pub modules: RwLock<ModuleList>,
    
    // mutate only before any new threads are started
    pub mloaders: UnsafeCell<Vec<&'static dyn ModuleLoader>>,
    
    pub runq: RunQueue,

    pub ys_routines: Monitored<HashMap<u64, Arc<YsRoutine>>>,
    pub config: YsVMConfig,

    next_id: AtomicU64,
}

unsafe impl Send for YsVM {}
unsafe impl Sync for YsVM {}

pub fn do_with_cur_thread<F, R>(f: F) -> R
where
    F: FnOnce(&mut YsThread) -> R,
{
    let mut result: Option<R> = None;
    CUR_THREAD.with_borrow(|t| {
        let a = t.as_ref().unwrap();
        let mut l = a.lock().unwrap();
        result = Some(f(l.deref_mut()));
    });
    result.unwrap()
}

pub fn cur_thread_id() -> u64 {
    do_with_cur_thread(|t| t.id)
}

pub fn cur_yr() -> Option<Arc<YsRoutine>> {
    do_with_cur_thread(|t| t.cur_yr.clone())
}

pub fn cur_vm() -> Arc<YsVM> {
    do_with_cur_thread(|t| t.vm.clone())
}   

pub fn set_cur_yr(yr: Option<Arc<YsRoutine>>) {
    do_with_cur_thread(|t| t.cur_yr = yr);
}

#[derive(Debug)]
pub struct RunQueue {
    q: Mutex<VecDeque<Arc<YsRoutine>>>,
    cond: Condvar,
    waiters: AtomicU32,
}

impl RunQueue {
    pub fn new() -> RunQueue {
        RunQueue {
            q: Mutex::new(VecDeque::new()),
            cond: Condvar::new(),
            waiters: AtomicU32::new(0),
        }
    }

    pub fn next_yr(&self) -> Arc<YsRoutine> {
        let ctid = cur_thread_id();
        let mut l = self.q.lock().unwrap();
        loop {
            let found: Option<usize> = l.iter().position(|r| Some(r.state().exec_thread_id)
                .filter(|&tid| tid < 0 || tid as u64 == ctid).is_some());
            if let Some(i) = found {
                let yr = l.remove(i).unwrap();
                return yr;
            } else if !l.is_empty() {
                // there are tasks in the queue, but they all belong to other threads, wake up one
                self.cond.notify_one();              
            }
            self.waiters.fetch_add(1, Acquire);
            l = self.cond.wait(l).unwrap();
            self.waiters.fetch_sub(1, Release);
        }
    }

    pub fn enqueue(&self, r: Arc<YsRoutine>) {
        r.state().state = RUNNABLE;
        let mut l = self.q.lock().unwrap();
        l.push_back(r);

        if self.waiters.load(Acquire) == 0 && cur_vm().workers.read().unwrap().len() < thread::available_parallelism().unwrap().get() {
            // no one is waiting
            cur_vm().new_worker();
        }
        self.cond.notify_one();
    }
}

thread_local! {
    static CUR_THREAD: RefCell<Option<Arc<Mutex<YsThread>>>> = RefCell::new(None);

}

#[derive(Debug, Clone, Copy)]
pub struct YsVMConfig {
    pub debug: bool,
    pub sched_quota: u32,
}

impl YsVMConfig {
    pub fn new(debug: bool) -> Self {
        Self {
            debug,
            sched_quota: 50,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StepResult {
    Continue, // continue with next instruction
    Return,   // function return
    Yield,    // yield to other routines
}

impl YsVM {
    pub fn new(config: YsVMConfig) -> Arc<YsVM> {
        let mut vm = Arc::new(YsVM {
            _lock: Mutex::new(()),
            heap: Heap::new(),
            modules: RwLock::new(ModuleList::new()),
            mloaders: UnsafeCell::new(Vec::new()),
            workers: RwLock::new(HashMap::new()),
            runq: RunQueue::new(),
            ys_routines: Monitored::new(HashMap::new()),
            // yr_exit_monitor: Condvar::new(),
            next_id: AtomicU64::new(0),
            config,
        });
        vm
    }

    pub fn get_module_loaders(&self) -> &'static Vec<&'static dyn ModuleLoader> {
        unsafe {
            &*self.mloaders.get()   
        }
    }

    pub fn new_yr(
        self: &Arc<Self>,
        closure: Value,
        args: Vec<Value>,
        add_to_runq: bool,
    ) -> Result<Arc<YsRoutine>, YsError> {
        let id = self
            .next_id
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let r = Arc::new(YsRoutine::new(self.clone(), id, closure, args.clone()));
        let c = self.get_closure(closure)?;

        // close upvalues of the closure
        if let Some(cyr) = cur_yr() {
            let s = cyr.state();
            if let Some(f) = s.call_stack.frames.last_mut() {
                f.close_upvalues(&self.heap);
            }
        }
        let mut a = Vec::new();
        if let Some(this) = c.this {
            a.push(this);
        }
        a.append(&mut args.clone());
        
        // newly create, fine without locking
        r.state().call_stack.frames.push(CallFrame::new(
            self,
            c.module_idx,
            c.func_idx,
            0,
            a,
            r.closure,
        )?);
        self.ys_routines.do_mut(
            |yl| {
                yl.insert(id, r.clone());
            },
            false,
        );

        if add_to_runq {
            self.runq.enqueue(r.clone());
        }
        Ok(r.clone())
    }

    fn exec_module_init(
        self: &Arc<Self>,
        module: &Module,
        module_idx: usize,
    ) -> Result<Option<Value>, YsError> {
        let mut ret_value: Option<Value> = None;
        if module.ex_module.is_none() {
            let f = module
                .load_function("__init__@0")
                .ok_or_else(|| YsError::with_kind_message(&cur_vm(), YsErrorKind::RuntimeError, format!("Module init function not found: {}", &module.name)))?;
            let r = self.call_func(module_idx, f.0, Vec::new())?;
            match r {
                CallResult::Return(ret) => {ret_value = ret;}
                _ => {panic!("unreachable");}
            }
        }
        module.init_done();
        Ok(ret_value)
    }

    fn init_add_module(self: &Arc<Self>, m: &'static Module, path: Option<&str>) -> Result<(LoadedModule, usize, Option<Value>), YsError> {
        let idx: usize;
        {
            let mut lock = self.modules.write().unwrap();
            let list = &mut *lock;
            if let Some(m) = list.module_refs.get(&m.name) {
                return Ok((*self.wait_for_module_init(&list.modules[*m]), *m, None));
            }
            idx = list.modules.len();
            list.modules.push(LoadedModule::new(m)); // add it, not initialized yet
            list.module_refs.insert(m.name.clone(), idx);
            if let Some(p) = path {
                list.path_refs.insert(p.to_string(), idx);
            }
        }

        let ret_value = self.exec_module_init(m, idx)?;

        let lock = self.modules.read().unwrap();
        let list = &*lock;
        return Ok((list.modules[idx], idx, ret_value));
    }

    fn do_for_each_loader<P>(self: &Arc<Self>, p: P, f: impl Fn(&dyn ModuleLoader, P) 
        -> Result<Module, YsError>) -> Result<&'static Module, YsError>
        where P: Copy
     {
        let mut err: Option<YsError> = None;

        for m in self.get_module_loaders() {
            let mo = f(*m, p);
            if let Ok(rm) = mo {
                let b = Box::new(rm);
                return Ok(Box::leak(b));
            } else {
                err = mo.err();
            }
        }
        if let Some(e) = err {
            return Err(e);
        } else {
            return Err(YsError::with_kind_message(self, VMError, "No module loader".to_string()));
        }
    } 

    fn load_module_from_path(self: &Arc<Self>, path: &str) -> Result<&'static Module, YsError> {
        let m = self.do_for_each_loader(path, |l, p| {
            l.resolve_load(p)
        })?;
        Ok(m)
    }
    
    fn load_module_from_bc(self: &Arc<Self>, bc: &[u8]) -> Result<&'static Module, YsError> {
        let m = self.do_for_each_loader(bc, |l, b| {
            let mut r: &[u8] = b;
            l.load_module(&mut r)
        })?;
        Ok(m)
    }

    fn wait_for_module_init<'a>(&self, module: &'a LoadedModule) -> &'a LoadedModule {
        module.module.wait_for_init();
        module
    }

    pub fn load_module(self: &Arc<Self>, path: &str) -> Result<(LoadedModule, usize, Option<Value>), YsError> {
        {
            let mut lock = self.modules.write().unwrap();
            let list = &mut *lock;
            if let Some(i) = list.path_refs.get(path) {
                let mp = &list.modules[*i];
                return Ok((*self.wait_for_module_init(mp), *i, None));
            }
        }

        let m = self.load_module_from_path(path)?;
        self.init_add_module(m, Some(path))
    }

    pub fn load_module_bc(self: &Arc<Self>, bc: &[u8]) -> Result<(LoadedModule, usize, Option<Value>), YsError> {
        let m = self.load_module_from_bc(bc)?;
        self.init_add_module(m, None)
    }

    pub fn register_mloader(&self, mloader: &'static dyn ModuleLoader) {
        let reg = unsafe {&mut *self.mloaders.get()};
        reg.push(mloader);
    }

    fn register_std(&self) {
        self.register_mloader(&YS_MLOADER);
        self.register_mloader(&NATIVE_MODULE_LOADER);
    }

    fn start_gc(self: &Arc<Self>) {
        // TODO: start GC thread
    }

    /// first thing to do when a vm starts running
    fn init(self: &Arc<Self>) {
        // set the thread for the vm
        CUR_THREAD.set(Some(Arc::new(Mutex::new(YsThread::new(self.clone())))));
        self.register_std();
        native::register_native_modules(|m| {
            builtin::register(m);
            // TODO: register other native modules
        });
    }

    fn handle_mod_err(self: &Arc<Self>, e: YsError) {
        eprintln!("Error: {}. trace:\n{}", e.message.as_deref().unwrap_or(""), e.stack_trace.format());
    }

    /// Find & load the module from mod_path and run
    pub fn run(self: Arc<Self>, mod_path: &str) -> u8 {
        self.init();
        // load executes the module
        let r = self.load_module(mod_path);
        let m = if let Err(e) = r {
            self.handle_mod_err(e);
            return 1;
        } else {
            r.unwrap()
        };

        self.wait_for_routines();
        self.return_value(m.2)
    }

    fn return_value(&self, ret: Option<Value>) -> u8 {
        if let Some(v) = ret {
            if let Value::Integer(i) = v {
                return i as u8;
            } else {
                return 0;
            }
        } else {
            return 0;
        }
    }

    /// Run from byte code, printing (and swallowing) any error. Returns 1 on error.
    pub fn run_bc(self: Arc<Self>, bc: &[u8]) -> u8 {
        match self.clone().try_run_bc(bc) {
            Ok(code) => code,
            Err(e) => {
                self.handle_mod_err(e);
                1
            }
        }
    }

    /// Run from byte code and return the module's exit value, or the first error
    /// raised while loading/initializing it.
    ///
    /// Unlike [`run_bc`](Self::run_bc) this does not print or swallow the error,
    /// which makes it suitable for callers that need to react to failures (tests,
    /// tooling). Spawned Y routines are awaited until they stop.
    pub fn try_run_bc(self: Arc<Self>, bc: &[u8]) -> Result<u8, YsError> {
        self.init();
        let (_, _, ret) = self.load_module_bc(bc)?;
        self.wait_for_routines();
        Ok(self.return_value(ret))
    }

    /// Block until every spawned Y routine has stopped. Returns immediately when
    /// no Y routine was ever spawned.
    fn wait_for_routines(&self) {
        self.ys_routines.wait_until(|rs| {
            rs.values().all(|r| r.state().state == STOPPED)
        });
    }

    fn new_thread<F>(self: &Arc<Self>, f: F) -> Arc<Mutex<YsThread>>
        where F: FnOnce() -> () + Send + 'static
     {
        let v = self.clone();
        let t = Arc::new(Mutex::new(YsThread::new(self.clone())));
        {
            let t2 = t.clone();
            let mut locked = t.lock().unwrap();
            let th = &mut *locked;
            let jh = thread::spawn(move || {
                CUR_THREAD.set(Some(t2.clone()));
                {
                    // wait until the parent returns to continue
                    let _wait = t2.lock().unwrap();
                }
                f();
            });
            th.handle = Some(jh);
        }
        t
    }

    pub fn new_worker(self: &Arc<Self>) -> Arc<Mutex<YsThread>> {
        self.new_thread(|| {
            let v = cur_vm();
            loop {
                let y = v.runq.next_yr();
                _ = v.run_yroutine(y, false);
            }
        })
    }

    fn make_closure(
        &self,
        module_idx: usize,
        func_idx: usize,
        upvalues: Vec<usize>,
        this: Option<Value>,
    ) -> Value {
        let closure_idx = self.heap.alloc_closure(Closure {
            module_idx,
            func_idx,
            upvalues,
            this,
        });
        Value::ClosureRef(closure_idx)
    }

    fn get_closure(&self, c: Value) -> Result<&mut Closure, YsError> {
        let idx = match c {
            ClosureRef(i) => i,
            _ => {
                return Err(YsError::with_kind_message(self, RuntimeError, "Invalid closure reference".to_string()));
            }
        };
        return self.heap.get_closure(idx);
    }

    pub fn call_func(
        self: &Arc<Self>,
        module_idx: usize,
        func_idx: usize,
        args: Vec<Value>,
    ) -> Result<CallResult, YsError> {
        let closure = self.make_closure(module_idx, func_idx, Vec::new(), None);

        let mut yr = self.new_yr(closure, args, false)?;
        let id = yr.id;

        {
            let _lock = yr.lock();
            yr.state().exec_thread_id = cur_thread_id() as i64; // bind to current thread id
        }

        loop {
            self.run_yroutine(yr.clone(), id == yr.id)?;
            if yr.id == id {
                let _r = yr.lock();
                let s = yr.state();
                if s.state == STOPPED {
                    if let Some(ref e) = s.error {
                        return Err(e.clone());
                    } else {
                        return Ok(CallResult::Return(s.ret_value));
                    }
                }
            }
            yr = self.runq.next_yr();
        }
    }

    fn exit_yroutine(&self, r: &Arc<YsRoutine>, s: &mut YrExecState, error: Option<YsError>) {
        if let Some(e) = error {
            s.error = Some(e);
        } else {
            if !s.stack.is_empty() {
                s.ret_value = Some(s.stack.pop().unwrap());
            }
        }
        s.state = STOPPED;
        r.exit();
        self.ys_routines.do_mut(
            |yl| {
                // yl.remove(&r.id); // don't remove it yet as others might be waiting on it
            },
            false,
        );
    }

    fn capture_stack_trace(&self, stack_trace: &mut Vec<StackFrame>, call_stack: &CallStack) {
        stack_trace.clear();
        for frame in &call_stack.frames {
            let source_line = self.lookup_source_line(frame.module_idx, frame.func_index, frame.ip);
            stack_trace.push(StackFrame::new(
                frame.module.name.clone(),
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
        let func = self
            .get_module(module_idx)
            .unwrap()
            .module
            .get_function(func_idx)?;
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

        // advances the ys routine until either it returns/yields or it's time to reschedule
    pub fn run_yroutine(
        self: &Arc<Self>,
        yr: Arc<YsRoutine>,
        no_yield: bool,
    ) -> Result<(), YsError> {
        set_cur_yr(Some(yr.clone()));
        let ret = self.run_yroutine0(yr, no_yield);
        set_cur_yr(None);
        ret
    }

    // advances the ys routine until either it returns/yields or it's time to reschedule
    pub fn run_yroutine0(
        self: &Arc<Self>,
        yr: Arc<YsRoutine>,
        no_yield: bool,
    ) -> Result<(), YsError> {
        let _lock = yr.lock();
        let r = yr.state();
        
        r.state = YrState::RUNNING;
        let mut steps: u32 = 0;
        loop {
            {
                let ret = self.step(&mut r.stack, &mut r.call_stack);
                steps += 1;
                
                if let Ok(b) = ret {
                    match b {
                        StepResult::Return => {
                            self.pop_frame(&mut r.call_stack);
                            if r.call_stack.frames.is_empty() {
                                self.exit_yroutine(&yr, r, None);
                                return Ok(()); // routine completed
                            }
                        }
                        StepResult::Yield => {
                            // volentarily yielding, step() handles the wait state/requeue, just return here
                            return Ok(()); // yield to next routine
                        }
                        _ => {}
                    }
                } else if let Err(e) = ret {
                    if !self.handle_exception(&mut r.call_stack, &mut r.stack, e.clone()) {
                        self.exit_yroutine(&yr, r, Some(e.clone()));
                        return Err(e);
                    }
                }
                if !no_yield && steps >= self.config.sched_quota {
                    self.runq.enqueue(yr.clone());
                    return Ok(()); // yield to next routine
                }
            }
        }
    }

    fn handle_exception(
        &self,
        call_stack: &mut CallStack,
        stack: &mut Stack,
        error: YsError,
    ) -> bool {
        call_stack.pending_rethrow = None;
        call_stack.current_exception = Some(error.clone());

        while let Some(frame) = call_stack.frames.last() {
            let func = &self
                .get_module(frame.module_idx)
                .unwrap()
                .module
                .get_function(frame.func_index)
                .unwrap();
            let current_ip = frame.ip as u32;

            // Find the innermost matching entry (highest depth)
            let entry = func
                .exception_table
                .entries
                .iter()
                .filter(|e| current_ip >= e.start_ip && current_ip <= e.end_ip)
                .max_by_key(|e| e.depth);

            if let Some(entry) = entry {
                if let Some(catch_ip) = entry.catch_ip {
                    // Catch handles the exception; finally (if any) runs via
                    // the normal-path jump after the catch body.
                    let e = self.heap.alloc_error(error);
                    let active_frame = call_stack.frames.last_mut().unwrap();
                    active_frame.ip = catch_ip as usize;
                    stack.push(Value::ErrorRef(e));
                    return true;
                }
                if let Some(finally_ip) = entry.finally_ip {
                    // Run finally body with pending rethrow so EXIT_FINALLY
                    // propagates the exception afterward.
                    call_stack.pending_rethrow = Some(error);
                    let active_frame = call_stack.frames.last_mut().unwrap();
                    active_frame.ip = finally_ip as usize;
                    return true;
                }
                // Entry with neither catch nor finally — skip (shouldn't exist)
            }

            // Pop frame if not caught here
            if call_stack.len() > 1 {
                self.pop_frame(call_stack);
            } else {
                break;
            }
        }

        false
    }

    fn get_module(&self, idx: usize) -> Result<LoadedModule, YsError> {
        let mlist = &*self.modules.read().unwrap();
        let m = *mlist
            .modules
            .get(idx)
            .ok_or_else(|| YsError::with_kind_message(&cur_vm(), VMError, format!("Module not found, idx: {}", idx)))?;
        Ok(m)
    }

    fn pop_frame(&self, call_stack: &mut CallStack) {
        // pop first so that it won't prevent garbage collection of objects referenced by the frame
        let frame = call_stack.frames.pop().unwrap();
        // Always close upvalues referenced by the frame's local variables.
        // A frame can have upvalue references in its locals even when its
        // own closure has no captured variables (e.g. when a nested closure
        // captured the variable and the intermediate function doesn't).
        frame.close_upvalues(&self.heap);
    }

    fn fetch_next_u32(frame: &mut CallFrame, func: &Function) -> Result<u32, YsError> {
        if frame.ip + 4 > func.instructions.len() {
            return Err(YsError::with_kind_message(&cur_vm(), VMError, "Unexpected EOF reading u32 operand".to_string()));
        }
        let bytes = &func.instructions[frame.ip..frame.ip + 4];
        frame.ip += 4;
        Ok(u32::from_le_bytes(bytes.try_into().unwrap()))
    }

    fn step(
        self: &Arc<Self>,
        stack: &mut Stack,
        call_stack: &mut CallStack,
    ) -> Result<StepResult, YsError> {
        let frame_idx = call_stack.get_current_frame_index().unwrap();
        let frame = call_stack.frames.last_mut().unwrap();
        let module_idx = frame.module_idx;
        let module = frame.module;
        let func = frame.func;

        let mut callee_mod = module;
        let mut callee_func = func;
        if func.is_native() { // native == builtin
            let m = self.load_module("builtin")?;
            callee_mod = m.0.module;
            callee_func = callee_mod
                .load_function(&func.name)
                .ok_or_else(|| YsError::with_kind_message(&cur_vm(), RuntimeError, format!("No builtin function found: {}", &func.name)))?
                .1;
            if callee_mod.ex_module.is_none() {
                return Err(YsError::with_kind_message(self, VMError, format!("No interpreter for native function: {}", func.name.as_str())));
            }
        }
        if let Some(m) = callee_mod.ex_module {
            // not YS code
            let mut args = Vec::new();
            args.extend(frame.local_variables.iter().map(|(v, _)| *v));
            let r = m.interpreter.call(
                self.clone(),
                callee_mod,
                callee_func,
                &args,
            )?;
            match r {
                CallResult::Return(val) => {
                    if let Some(result) = val {
                        stack.push(result);
                    } else {
                        stack.push(Value::Null);
                    }
                    return Ok(StepResult::Return);
                }
                CallResult::Yield => {
                    return Ok(StepResult::Yield);
                }
            }

        }

        if frame.ip >= func.instructions.len() {
            return Ok(StepResult::Return);
        }
        
        let this_ip = frame.ip; // save this
        let opcode_byte = func.instructions[frame.ip];
        frame.ip += 1;
        let opcode = OpCode::try_from(opcode_byte).unwrap_or_else(|_| OpCode::NOP);

        if self.config.debug {
            println!(
                "[VM DEBUG] Fn={} IP={:<4} Op={:?}",
                func.name,
                frame.ip - 1,
                opcode
            );
        }

        match opcode {
            OpCode::NOP => {}
            OpCode::HALT => {
                // XXX: handle exit
                let code = if frame.ip < func.instructions.len() {
                    let c = func.instructions[frame.ip];
                    frame.ip += 1;
                    c as i64
                } else {
                    0
                };
                // return Step
            }
            OpCode::CONST => {
                let const_idx = Self::fetch_next_u32(frame, func)? as usize;
                let constant = module
                    .get_constant(const_idx)
                    .ok_or_else(|| YsError::with_kind_message(&cur_vm(), VMError, format!("Invalid constant index {}", const_idx)))?;
                match constant {
                    Constant::Null => stack.push(Value::Null),
                    Constant::Integer(i) => stack.push(Value::Integer(*i)),
                    Constant::Float(f) => stack.push(Value::Float(*f)),
                    Constant::Bool(b) => stack.push(Value::Bool(*b)),
                    Constant::String(s) => {
                        let idx = self.heap.alloc_string(s.clone());
                        stack.push(Value::StringRef(idx));
                    }
                    Constant::Function(fn_idx) => {
                        let closure_val =
                            self.make_closure(module_idx, *fn_idx as usize, vec![], None);
                        stack.push(closure_val);
                    }
                }
            }
            OpCode::CONST_0 => {
                stack.push(Value::Integer(0));
            }
            OpCode::CONST_1 => {
                stack.push(Value::Integer(1));
            }
            OpCode::CONST_2 => {
                stack.push(Value::Integer(2));
            }
            OpCode::CONST_3 => {
                stack.push(Value::Integer(3));
            }
            OpCode::CONST_4 => {
                stack.push(Value::Integer(4));
            }
            OpCode::CONST_5 => {
                stack.push(Value::Integer(5));
            }
            OpCode::CONST_6 => {
                stack.push(Value::Integer(6));
            }
            OpCode::CONST_7 => {
                stack.push(Value::Integer(7));
            }
            OpCode::CONST_8 => {
                stack.push(Value::Integer(8));
            }
            OpCode::CONST_9 => {
                stack.push(Value::Integer(9));
            }
            OpCode::CONST_TRUE => {
                stack.push(Value::Bool(true));
            }
            OpCode::CONST_FALSE => {
                stack.push(Value::Bool(false));
            }
            OpCode::LOAD => {
                let idx = Self::fetch_next_u32(frame, func)? as usize;
                if idx >= frame.local_variables.len() {
                    return Err(YsError::with_kind_message(&cur_vm(), VMError, format!("Local variable index {} out of bounds", idx)));
                }
                stack.push(frame.local_variables[idx].0);
            }
            OpCode::STORE => {
                let idx = Self::fetch_next_u32(frame, func)? as usize;
                let val = stack.pop()?;
                if idx >= frame.local_variables.len() {
                    frame.local_variables.resize(idx + 1, (val, -1));
                } else {
                    frame.local_variables[idx].0 = val;
                }
            }
            OpCode::POP => {
                stack.pop()?;
            }
            OpCode::DUP => {
                let val = stack.peek()?;
                stack.push(val);
            }
            OpCode::ADD => {
                let b = stack.pop()?;
                let a = stack.pop()?;
                match (Self::as_int(&a), Self::as_int(&b)) {
                    (Some(x), Some(y)) => stack.push(Value::Integer(x + y)),
                    _ => match (&a, &b) {
                        (Value::Float(x), Value::Float(y)) => stack.push(Value::Float(x + y)),
                        (Value::Integer(x), Value::Float(y)) => {
                            stack.push(Value::Float(*x as f64 + y))
                        }
                        (Value::Float(x), Value::Integer(y)) => {
                            stack.push(Value::Float(x + *y as f64))
                        }
                        (Value::Float(x), Value::Bool(y)) => {
                            stack.push(Value::Float(x + if *y { 1.0 } else { 0.0 }))
                        }
                        (Value::Bool(x), Value::Float(y)) => {
                            stack.push(Value::Float(if *x { 1.0 } else { 0.0 } + y))
                        }
                        (Value::StringRef(x), Value::StringRef(y)) => {
                            let s1 = self.heap.get_string(*x)?.to_string();
                            let s2 = self.heap.get_string(*y)?.to_string();
                            let new_s = s1 + &s2;
                            let new_idx = self.heap.alloc_string(new_s);
                            stack.push(Value::StringRef(new_idx));
                        }
                        _ => return Err(YsError::with_kind_message(&cur_vm(), TypeError, format!("Invalid types for ADD: {:?} and {:?}", a, b))),
                    },
                }
            }
            OpCode::SUB => {
                let b = stack.pop()?;
                let a = stack.pop()?;
                match (Self::as_int(&a), Self::as_int(&b)) {
                    (Some(x), Some(y)) => stack.push(Value::Integer(x - y)),
                    _ => match (&a, &b) {
                        (Value::Float(x), Value::Float(y)) => stack.push(Value::Float(x - y)),
                        (Value::Integer(x), Value::Float(y)) => {
                            stack.push(Value::Float(*x as f64 - y))
                        }
                        (Value::Float(x), Value::Integer(y)) => {
                            stack.push(Value::Float(x - *y as f64))
                        }
                        (Value::Float(x), Value::Bool(y)) => {
                            stack.push(Value::Float(x - if *y { 1.0 } else { 0.0 }))
                        }
                        (Value::Bool(x), Value::Float(y)) => {
                            stack.push(Value::Float(if *x { 1.0 } else { 0.0 } - y))
                        }
                        _ => return Err(YsError::with_kind_message(&cur_vm(), TypeError, format!("Invalid types for SUB: {:?} and {:?}", a, b))),
                    },
                }
            }
            OpCode::MUL => {
                let b = stack.pop()?;
                let a = stack.pop()?;
                match (Self::as_int(&a), Self::as_int(&b)) {
                    (Some(x), Some(y)) => stack.push(Value::Integer(x * y)),
                    _ => match (&a, &b) {
                        (Value::Float(x), Value::Float(y)) => stack.push(Value::Float(x * y)),
                        (Value::Integer(x), Value::Float(y)) => {
                            stack.push(Value::Float(*x as f64 * y))
                        }
                        (Value::Float(x), Value::Integer(y)) => {
                            stack.push(Value::Float(x * *y as f64))
                        }
                        (Value::Float(x), Value::Bool(y)) => {
                            stack.push(Value::Float(x * if *y { 1.0 } else { 0.0 }))
                        }
                        (Value::Bool(x), Value::Float(y)) => {
                            stack.push(Value::Float(if *x { 1.0 } else { 0.0 } * y))
                        }
                        _ => return Err(YsError::with_kind_message(&cur_vm(), TypeError, format!("Invalid types for MUL: {:?} and {:?}", a, b))),
                    },
                }
            }
            OpCode::DIV => {
                let b = stack.pop()?;
                let a = stack.pop()?;
                match (Self::as_int(&a), Self::as_int(&b)) {
                    (Some(x), Some(y)) => {
                        if y == 0 {
                            return Err(YsError::with_kind_message(&cur_vm(), DivisionByZero, "Division by zero".to_string()));
                        }
                        stack.push(Value::Integer(x / y));
                    }
                    _ => match (&a, &b) {
                        (Value::Float(x), Value::Float(y)) => {
                            stack.push(Value::Float(x / y));
                        }
                        (Value::Integer(x), Value::Float(y)) => {
                            stack.push(Value::Float(*x as f64 / y));
                        }
                        (Value::Float(x), Value::Integer(y)) => {
                            stack.push(Value::Float(x / *y as f64));
                        }
                        (Value::Float(x), Value::Bool(y)) => {
                            let d = if *y {
                                1.0
                            } else {
                                0.0
                            };
                            stack.push(Value::Float(x / d));
                        }
                        (Value::Bool(x), Value::Float(y)) => {
                            stack.push(Value::Float(if *x { 1.0 } else { 0.0 } / y));
                        }
                        _ => return Err(YsError::with_kind_message(&cur_vm(), TypeError, format!("Invalid types for DIV: {:?} and {:?}", a, b))),
                    },
                }
            }
            OpCode::MOD => {
                let b = stack.pop()?;
                let a = stack.pop()?;
                match (Self::as_int(&a), Self::as_int(&b)) {
                    (Some(x), Some(y)) => {
                        if y == 0 {
                            return Err(YsError::with_kind_message(&cur_vm(), DivisionByZero, "Modulo by zero".to_string()));
                        }
                        stack.push(Value::Integer(x % y));
                    }
                    _ => match (&a, &b) {
                        (Value::Float(x), Value::Float(y)) => {
                            stack.push(Value::Float(x % y));
                        }
                        (Value::Integer(x), Value::Float(y)) => {
                            stack.push(Value::Float(*x as f64 % y));
                        }
                        (Value::Float(x), Value::Integer(y)) => {
                            stack.push(Value::Float(x % *y as f64));
                        }
                        _ => return Err(YsError::with_kind_message(&cur_vm(), TypeError, format!("Invalid types for MOD: {:?} and {:?}", a, b))),
                    },
                }
            }
            OpCode::EQ => {
                let b = stack.pop()?;
                let a = stack.pop()?;
                let eq = self.values_equal(&a, &b);
                stack.push(Value::Bool(if eq { true } else { false }));
            }
            OpCode::LT => {
                let b = stack.pop()?;
                let a = stack.pop()?;
                let lt = self.values_less_than(&a, &b)?;
                stack.push(Value::Bool(if lt { true } else { false }));
            }
            OpCode::JMP => {
                let addr = Self::fetch_next_u32(frame, func)? as usize;
                frame.ip = addr;
            }
            OpCode::JZ => {
                let addr = Self::fetch_next_u32(frame, func)? as usize;
                let val = stack.pop()?;
                let is_zero = match val {
                    Value::Null => true,
                    Value::Integer(x) => x == 0,
                    Value::Float(x) => x == 0.0,
                    Value::Bool(x) => !x,
                    _ => false,
                };
                if is_zero {
                    frame.ip = addr;
                }
            }
            OpCode::CALL | OpCode::YR => {
                let is_yr = opcode == OpCode::YR;
                let closure_val = stack.pop()?;
                let num_args = Self::fetch_next_u32(frame, func)? as usize;
                let mut args = Vec::with_capacity(num_args);
                for _ in 0..num_args {
                    args.push(stack.pop()?);
                }

                if is_yr { // start another Y routine
                    args.reverse();
                    let r = self.new_yr(closure_val, args, true)?;
                    stack.push(Value::YrRef(r.id));
                } else {
                    let call = match closure_val {
                        Value::ClosureRef(idx) => {
                            let closure_obj = self.heap.get_closure(idx)?;
                            (
                                closure_obj.module_idx,
                                closure_obj.func_idx,
                                closure_obj.this,
                            )
                        }
                        Value::Integer(i) => (module_idx, i as usize, None),
                        _ => {
                            return Err(YsError::with_kind_message(&cur_vm(), RuntimeError, format!("CALL target must be closure or function index, got {:?}", closure_val)));
                        }
                    };

                    let target_module_idx = call.0;
                    let target_func_idx = call.1;

                    if call.2.is_some() {
                        args.push(call.2.unwrap());
                    }
                    args.reverse();

                    call_stack.frames.push(CallFrame::new(
                        &*self,
                        target_module_idx,
                        target_func_idx,
                        0,
                        args,
                        closure_val,
                    )?);

                }
            }
            OpCode::AWAIT => {
                let yr = stack.pop()?;
                match yr {
                    Value::YrRef(i) => {
                        let cur = cur_yr().unwrap();
                        if i == cur_yr().unwrap().id {
                            return Err(YsError::with_kind_message(self, VMError, "A Y routine cannot wait on itself".to_owned()));
                        }
                        let r = self.ys_routines.do_read(|m| {
                            let r = m.get(&i);
                            if let Some(a) = r {
                                Some(a.clone())
                            } else {
                                None
                            }
                        });
                        if r.is_none() {
                            stack.push(Value::Null);
                        } else {
                            let y = r.unwrap();
                            let _lock = y.lock();
                            let state = y.state();
                            if state.state == STOPPED {
                                stack.push(state.ret_value.unwrap_or(Value::Null));
                            } else {
                                let me = cur.clone();
                                let my_state = me.state();
                                my_state.state = WAITING;
                                y.add_watcher(me);

                                stack.push(yr); // push back, this instruction will be restarted when ready
                                frame.ip = this_ip;
                                return Ok(StepResult::Yield); // yield to other yr until this is awoken
                            }

                        }
                    }
                    _ => {
                        return Err(YsError::with_kind_message(self, VMError, "Not an awaitable".to_owned()));
                    }
                }
            }
            OpCode::RET => {
                let ret_val = if stack.is_empty() {
                    Value::Null
                } else {
                    stack.pop()?
                };
                stack.push(ret_val);
                return Ok(StepResult::Return);
            }
            OpCode::NEW_OBJ => {
                let idx = self.heap.alloc_object();
                stack.push(Value::ObjectRef(idx));
            }
            OpCode::GET_ATTR => {
                let key_val = stack.pop()?;
                let key = match key_val {
                    Value::StringRef(idx) => self.heap.get_string(idx)?.to_string(),
                    _ => {
                        return Err(YsError::with_kind_message(&cur_vm(), TypeError, format!("GET_ATTR attribute name must be a string, got {:?}", key_val)));
                    }
                };
                let obj_val = stack.pop()?;
                match obj_val {
                    Value::ObjectRef(obj_idx) => {
                        let obj_map = self.heap.get_object(obj_idx)?;
                        let val = obj_map.get(&key).cloned().unwrap_or(Value::Null);
                        stack.push(val);
                    }
                    Value::ModuleRef(mod_idx) => {
                        let callee_mod = &self.get_module(mod_idx)?;
                        let func = callee_mod.get_exports().get(&key);
                        
                        match func {
                            Some(f) => stack.push(*f),
                            None => {
                                return Err(YsError::with_kind_message(&cur_vm(), TypeError, 
                                format!("Module {:?} does not export {:?}", &callee_mod.module.name, &key)));
                            }
                        }
                    }
                    _ => {
                        return Err(YsError::with_kind_message(&cur_vm(), TypeError, format!("GET_ATTR target must be an object or module, got {:?}", obj_val)));
                    }
                }
            }
            OpCode::SET_ATTR => {
                let val = stack.pop()?;
                let key_val = stack.pop()?;
                let key = match key_val {
                    Value::StringRef(idx) => self.heap.get_string(idx)?.to_string(),
                    _ => {
                        return Err(YsError::with_kind_message(&cur_vm(), TypeError, format!("SET_ATTR attribute name must be a string, got {:?}", key_val)));
                    }
                };
                let obj_val = stack.pop()?;
                let obj_idx = match obj_val {
                    Value::ObjectRef(idx) => idx,
                    _ => {
                        return Err(YsError::with_kind_message(&cur_vm(), TypeError, format!("SET_ATTR target must be an object, got {:?}", obj_val)));
                    }
                };
                let obj_map = self.heap.get_object(obj_idx)?;
                obj_map.insert(key, val);
            }
            OpCode::AND => {
                let b = stack.pop()?;
                let a = stack.pop()?;
                match (Self::as_int(&a), Self::as_int(&b)) {
                    (Some(x), Some(y)) => stack.push(Value::Integer(x & y)),
                    _ => {
                        return Err(YsError::with_kind_message(&cur_vm(), TypeError, format!("Invalid types for bitwise AND: {:?} and {:?}", a, b)));
                    }
                }
            }
            OpCode::OR => {
                let b = stack.pop()?;
                let a = stack.pop()?;
                match (Self::as_int(&a), Self::as_int(&b)) {
                    (Some(x), Some(y)) => stack.push(Value::Integer(x | y)),
                    _ => return Err(YsError::with_kind_message(&cur_vm(), TypeError, format!("Invalid types for bitwise OR: {:?} and {:?}", a, b))),
                }
            }
            OpCode::XOR => {
                let b = stack.pop()?;
                let a = stack.pop()?;
                match (Self::as_int(&a), Self::as_int(&b)) {
                    (Some(x), Some(y)) => stack.push(Value::Integer(x ^ y)),
                    _ => {
                        return Err(YsError::with_kind_message(&cur_vm(), TypeError, format!("Invalid types for bitwise XOR: {:?} and {:?}", a, b)));
                    }
                }
            }
            OpCode::NOT => {
                let a = stack.pop()?;
                match Self::as_int(&a) {
                    Some(x) => stack.push(Value::Integer(!x)),
                    _ => return Err(YsError::with_kind_message(&cur_vm(), TypeError, format!("Invalid type for bitwise NOT: {:?}", a))),
                }
            }
            OpCode::SHL => {
                let b = stack.pop()?;
                let a = stack.pop()?;
                match (Self::as_int(&a), Self::as_int(&b)) {
                    (Some(x), Some(y)) => stack.push(Value::Integer(x << y)),
                    _ => {
                        return Err(YsError::with_kind_message(&cur_vm(), TypeError, format!("Invalid types for bitwise SHL: {:?} and {:?}", a, b)));
                    }
                }
            }
            OpCode::SHR => {
                let b = stack.pop()?;
                let a = stack.pop()?;
                match (Self::as_int(&a), Self::as_int(&b)) {
                    (Some(x), Some(y)) => stack.push(Value::Integer(x >> y)),
                    _ => {
                        return Err(YsError::with_kind_message(&cur_vm(), TypeError, format!("Invalid types for bitwise SHR: {:?} and {:?}", a, b)));
                    }
                }
            }
            OpCode::LSHR => {
                let b = stack.pop()?;
                let a = stack.pop()?;
                match (Self::as_int(&a), Self::as_int(&b)) {
                    (Some(x), Some(y)) => {
                        // Logical (unsigned) shift: shift bits as u64, so the
                        // sign bit is not propagated. Guard against counts >= 64.
                        let res = if y < 0 || y >= 64 { 0 } else { (x as u64) >> y };
                        stack.push(Value::Integer(res as i64));
                    }
                    _ => return Err(YsError::with_kind_message(&cur_vm(), TypeError, format!("Invalid types for bitwise LSHR: {:?} and {:?}", a, b))),
                }
            }
            OpCode::RANGE => {
                let end = Self::as_int(&stack.pop()?)
                    .ok_or_else(|| YsError::with_kind_message(&cur_vm(), TypeError, format!("Range bounds must be integers, got end: {:?}", stack.peek().ok())))?;
                let start = Self::as_int(&stack.pop()?)
                    .ok_or_else(|| YsError::with_kind_message(&cur_vm(), TypeError, format!("Range bounds must be integers, got non-integer start")))?;
                let idx = self.heap.alloc_range(RangeValue::new_exclusive(start, end));
                stack.push(Value::RangeRef(idx));
            }
            OpCode::RANGE_INC => {
                let end = Self::as_int(&stack.pop()?)
                    .ok_or_else(|| YsError::with_kind_message(&cur_vm(), TypeError, format!("Range bounds must be integers, got non-integer end")))?;
                let start = Self::as_int(&stack.pop()?)
                    .ok_or_else(|| YsError::with_kind_message(&cur_vm(), TypeError, format!("Range bounds must be integers, got non-integer start")))?;
                let idx = self.heap.alloc_range(RangeValue::new_inclusive(start, end));
                stack.push(Value::RangeRef(idx));
            }
            OpCode::REVERSE => {
                let val = stack.pop()?;
                match val {
                    Value::RangeRef(idx) => {
                        let range = self.heap.get_range(idx)?.reversed();
                        let new_idx = self.heap.alloc_range(range);
                        stack.push(Value::RangeRef(new_idx));
                    }
                    Value::ArrayRef(idx) => {
                        let arr = self.heap.get_array(idx)?.clone();
                        let mut rev = arr;
                        rev.reverse();
                        let new_idx = self.heap.alloc_array(rev);
                        stack.push(Value::ArrayRef(new_idx));
                    }
                    _ => return Err(YsError::with_kind_message(&cur_vm(), TypeError, format!("'.rev()' requires a range or an array, got {:?}", val))),
                }
            }
            OpCode::ITER_NEW => {
                let val = stack.pop()?;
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
                    _ => return Err(YsError::with_kind_message(&cur_vm(), TypeError, format!("Cannot iterate over {:?}: not an array, string, range, or object", val))),
                }
                // Ranges advance from their `first` value; everything else from 0.
                let pos = match val {
                    Value::RangeRef(idx) => self.heap.get_range(idx)?.first,
                    _ => 0,
                };
                let iter = IteratorValue { source: val, pos, keys };
                let idx = self.heap.alloc_iterator(iter);
                stack.push(Value::IteratorRef(idx));
            }
            OpCode::ITER_NEXT => {
                let it = stack.pop()?;
                let it_idx = match it {
                    Value::IteratorRef(idx) => idx,
                    _ => return Err(YsError::with_kind_message(&cur_vm(), TypeError, format!("ITER_NEXT requires an iterator, got {:?}", it))),
                };
                // Snapshot the iterator state so we never hold both an
                // immutable and a mutable borrow of `heap`.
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
                    stack.push(Value::Bool(false));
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
                    let it2 = self.heap.get_iterator(it_idx)?;
                    it2.pos = snapshot.pos + step;
                    stack.push(value);
                    stack.push(Value::Bool(true));
                }
            }
            OpCode::THROW => {
                let msg_val = stack.pop()?;
                let msg = match msg_val {
                    Value::StringRef(idx) => self.heap.get_string(idx)?.to_string(),
                    _ => format!("{:?}", msg_val),
                };
                return Err(YsError::with_kind_message(&cur_vm(), CustomError("CUSTOM ERROR".to_string()), msg));
            }
            OpCode::CLOSURE => {
                let func_const_idx = Self::fetch_next_u32(frame, func)? as usize;
                let callee_func_idx = match module.constants.get(func_const_idx) {
                    Some(Constant::Function(idx)) => *idx as usize,
                    _ => {
                        return Err(YsError::with_kind_message(&cur_vm(), RuntimeError, format!("CLOSURE target constant {} is not a function", func_const_idx)));
                    }
                };

                // Closures over native functions are not supported
                let callee_func = module
                    .functions
                    .get(callee_func_idx).ok_or(YsError::with_kind_message(&self, RuntimeError,
                        format!("Couldn't find function in module '{}', index: '{}'", module.name.as_str(), callee_func_idx)))?;
                if callee_func.is_native() {
                    return Err(YsError::with_kind_message(&self, RuntimeError,
                        format!("Cannot create closure over native function '{}'", func.name.as_str())));
                }

                let num_upvalues = Self::fetch_next_u32(frame, func)? as usize;
                let mut upvalues = Vec::with_capacity(num_upvalues);

                for _ in 0..num_upvalues {
                    let descriptor = Self::fetch_next_u32(frame, func)?;
                    let is_local = (descriptor & (1 << 31)) == 0;
                    let index = (descriptor & !(1 << 31)) as usize;

                    if is_local {
                        // Capture a local of the current frame. The slot's `.1` field
                        // records the UpValue heap index; if it already holds one we
                        // reuse it so two closures capturing the same slot share a
                        // single UpValue object (and it gets closed exactly once).
                        let uv_idx = {
                            if index >= frame.local_variables.len() {
                                frame.local_variables.resize(index + 1, (Value::Null, -1));
                            }
                            if frame.local_variables[index].1 >= 0 {
                                frame.local_variables[index].1 as usize
                            } else {
                                let uv_idx =
                                    self.heap.alloc_upvalue(UpValue::new(frame_idx, index));
                                frame.local_variables[index].1 = uv_idx as i64;
                                uv_idx
                            }
                        };
                        upvalues.push(uv_idx);
                    } else {
                        // Capture an upvalue already held by the current frame's closure.
                        match frame.closure {
                            Value::ClosureRef(closure_idx) => {
                                let parent_closure = self.heap.get_closure(closure_idx)?;
                                let parent_uv_idx = parent_closure.upvalues[index];
                                upvalues.push(parent_uv_idx);
                            }
                            _ => {
                                return Err(YsError::with_kind_message(&cur_vm(), RuntimeError, format!("CLOSURE: cannot capture upvalue {} in non-closure frame", index)));
                            }
                        }
                    }
                }

                let closure_val = self.make_closure(module_idx, callee_func_idx, upvalues, None);

                if callee_func.is_exported() {
                    let m = self.get_module(module_idx)?;
                    m.add_export(callee_func.name.clone(), closure_val);
                }

                stack.push(closure_val);
            }
            OpCode::LOAD_UPVALUE => {
                let uv_slot = Self::fetch_next_u32(frame, func)? as usize;
                let closure_idx = match frame.closure {
                    Value::ClosureRef(idx) => idx,
                    _ => return Err(YsError::with_kind_message(&cur_vm(), RuntimeError, "LOAD_UPVALUE caller must be closure".to_string())),
                };

                let closure = self.heap.get_closure(closure_idx)?;
                let uv_idx = closure.upvalues[uv_slot];

                let val = match self.heap.get_upvalue(uv_idx)? {
                    UpValue::Closed(val) => *val,
                    UpValue::Open {
                        frame_index,
                        slot_index,
                    } => call_stack.frames[*frame_index].local_variables[*slot_index].0,
                };
                stack.push(val);
            }
            OpCode::STORE_UPVALUE => {
                let uv_slot = Self::fetch_next_u32(frame, func)? as usize;
                let val = stack.pop()?;
                let closure_idx = match frame.closure {
                    Value::ClosureRef(idx) => idx,
                    _ => return Err(YsError::with_kind_message(&cur_vm(), RuntimeError, "STORE_UPVALUE caller must be closure".to_string())),
                };

                let closure = self.heap.get_closure(closure_idx)?;
                let uv_idx = closure.upvalues[uv_slot];

                match self.heap.get_upvalue(uv_idx)? {
                    UpValue::Closed(v) => *v = val,
                    UpValue::Open {
                        frame_index,
                        slot_index,
                    } => {
                        let frame_idx = *frame_index;
                        let slot_idx = *slot_index;
                        call_stack.frames[frame_idx].local_variables[slot_idx].0 = val;
                    }
                }
            }
            OpCode::EXIT_FINALLY => {
                let resume = Self::fetch_next_u32(frame, func)? as usize;
                if let Some(msg) = call_stack.pending_rethrow.take() {
                    return Err(msg);
                }
                frame.ip = resume;
            }
            OpCode::NEW_ARRAY => {
                let num_elems = Self::fetch_next_u32(frame, func)? as usize;
                let mut elems = Vec::with_capacity(num_elems);
                for _ in 0..num_elems {
                    elems.push(stack.pop()?);
                }
                elems.reverse();
                let idx = self.heap.alloc_array(elems);
                stack.push(Value::ArrayRef(idx));
            }
            OpCode::LOAD_MODULE => {
                let module_path_idx = Self::fetch_next_u32(frame, func)? as usize;
                let module_path = match module.constants
                    .get(module_path_idx)
                {
                    Some(Constant::String(s)) => s.clone(),
                    _ => return Err(YsError::with_kind_message(&cur_vm(), RuntimeError, "LOAD_MODULE arg must be a string constant".to_string())),
                };
                let m = self.load_module(&module_path)?;
                stack.push(Value::ModuleRef(m.1));
            }
            OpCode::ARRAY_LEN => {
                let arr = stack.pop()?;
                match arr {
                    Value::ArrayRef(idx) => {
                        let len = self.heap.get_array(idx)?.len() as i64;
                        stack.push(Value::Integer(len));
                    }
                    _ => return Err(YsError::with_kind_message(&cur_vm(), RuntimeError, format!("ARRAY_LEN target must be an array, got {:?}", arr))),
                }
            }
            OpCode::ARRAY_GET => {
                let index_val = stack.pop()?;
                let index = match index_val {
                    Value::Integer(i) => i as usize,
                    Value::Bool(b) => {
                        if b {
                            1
                        } else {
                            0
                        }
                    }
                    _ => {
                        return Err(YsError::with_kind_message(&cur_vm(), RuntimeError, format!("ARRAY_GET index must be integer, got {:?}", index_val)));
                    }
                };
                let arr = stack.pop()?;
                match arr {
                    Value::ArrayRef(idx) => {
                        let array = self.heap.get_array(idx)?;
                        if index >= array.len() {
                            return Err(YsError::with_kind_message(&cur_vm(), RuntimeError, format!("ARRAY_GET index {} out of bounds (len {})", index, array.len())));
                        }
                        stack.push(array[index]);
                    }
                    _ => return Err(YsError::with_kind_message(&cur_vm(), RuntimeError, format!("ARRAY_GET target must be an array, got {:?}", arr))),
                }
            }
            OpCode::ARRAY_PUSH => {
                let value = stack.pop()?;
                let arr = stack.pop()?;
                match arr {
                    Value::ArrayRef(idx) => {
                        self.heap.get_array(idx)?.push(value);
                        stack.push(Value::ArrayRef(idx));
                    }
                    _ => return Err(YsError::with_kind_message(&cur_vm(), RuntimeError, format!("ARRAY_PUSH target must be an array, got {:?}", arr))),
                }
            }
            OpCode::ARRAY_SET => {
                let value = stack.pop()?;
                let index_val = stack.pop()?;
                let index = match index_val {
                    Value::Integer(i) => i as usize,
                    Value::Bool(b) => {
                        if b {
                            1
                        } else {
                            0
                        }
                    }
                    _ => {
                        return Err(YsError::with_kind_message(&cur_vm(), RuntimeError, format!("ARRAY_SET index must be integer, got {:?}", index_val)));
                    }
                };
                let arr = stack.pop()?;
                match arr {
                    Value::ArrayRef(idx) => {
                        let array = self.heap.get_array(idx)?;
                        if index >= array.len() {
                            return Err(YsError::with_kind_message(&cur_vm(), RuntimeError, format!("ARRAY_SET index {} out of bounds (len {})", index, array.len())));
                        }
                        array[index] = value;
                    }
                    _ => return Err(YsError::with_kind_message(&cur_vm(), RuntimeError, format!("ARRAY_SET target must be an array, got {:?}", arr))),
                }
            }
            OpCode::TOSTR => {
                let val = stack.pop()?;
                let s = match val {
                    Value::StringRef(idx) => self.heap.get_string(idx)?.clone(),
                    Value::Integer(i) => i.to_string(),
                    Value::Float(f) => f.to_string(),
                    Value::Bool(b) => b.to_string(),
                    Value::Null => "null".to_string(),
                    other => return Err(YsError::with_kind_message(&cur_vm(), RuntimeError, format!("TOSTR target must be a string, got {:?}", other))),
                };
                let idx = self.heap.alloc_string(s);
                stack.push(Value::StringRef(idx));
            }
            OpCode::IS_OBJ => {
                let val = stack.pop()?;
                let is_obj = matches!(val, Value::ObjectRef(_));
                stack.push(Value::Bool(is_obj));
            }
            OpCode::OBJECT_KEYS => {
                let obj = stack.pop()?;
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
                        stack.push(Value::ArrayRef(arr_idx));
                    }
                    _ => {
                        return Err(YsError::with_kind_message(&cur_vm(), RuntimeError, format!("OBJECT_KEYS target must be an object, got {:?}", obj)));
                    }
                }
            }
        }

        Ok(StepResult::Continue)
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

    fn values_less_than(&self, a: &Value, b: &Value) -> Result<bool, YsError> {
        match (a, b) {
            (Value::Integer(x), Value::Integer(y)) => Ok(x < y),
            (Value::Float(x), Value::Float(y)) => Ok(x < y),
            (Value::Integer(x), Value::Float(y)) => Ok((*x as f64) < *y),
            (Value::Float(x), Value::Integer(y)) => Ok(*x < (*y as f64)),
            (Value::Bool(x), Value::Bool(y)) => Ok(!x && *y), // false < true
            (Value::Bool(x), Value::Integer(y)) => Ok(if *x { 1 } else { 0 } < *y),
            (Value::Integer(x), Value::Bool(y)) => Ok(*x < if *y { 1 } else { 0 }),
            _ => Err(YsError::with_kind_message(self, TypeError, format!("Invalid comparison between {:?} and {:?}", a, b))),
        }
    }
}
