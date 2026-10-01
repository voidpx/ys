use std::{any::{TypeId, type_name}, collections::{HashMap, HashSet}, fs::File, marker::PhantomData, sync::{Arc, LazyLock}};

use ys_macros::ys_type;

use crate::{error::{YsError, YsErrorKind::{IllegalArgument, RuntimeError, StackUnderflow, TypeError, VMError}}, 
heap::Heap, module::{Function, Module}, 
vm::{YsVM, cur_vm}};

pub enum CallResult{ 
    Return(Option<Value>),
    Restart, // restart the call when it's ready next time
    Yield, // continue with next instructions when it's ready next time
}

pub type FuncCallResult = Result<CallResult, YsError>;

// pub enum CallResult {
//     Return(Option<Value>),
//     Restart, // restart the call when it's ready next time
//     Yield, // continue with next instructions when it's ready next time
// }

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
    ErrorRef(usize), // Index into heap
    YrRef(u64), // yr id
}

impl Value {
    // pub fn get<T>(&self) -> Result<&T, YsError> {
    //     let h = cur_vm().heap;
    //     match self {
    //         Value::StringRef(i) => {
    //             let s = h.get_string(*i)?;
    //             return Ok(s as &mut T);

    //         }  
    //         Value::ObjectRef(i) |
    //         Value::ArrayRef(i) |
    //         Value::ByteArrayRef(i) |
    //         Value::ClosureRef(i) |
    //         Value::RangeRef(i) |
    //         Value::IteratorRef(i) |
    //         Value::ErrorRef(i) => {
    //             todo!()
    //         }

    //         _ => todo!()

    //     }
    // }

    // pub fn get<T: 'static>(&self) -> Result<T, YsError> {
    //     let id = TypeId::of::<T>(); 
    //     match id {
    //         TypeId::of::<i64>() => {
    //             if let Integer(i) = self {return *i;}
    //         }
    //     }
    //     // if id == TypeId::of::<i32>() {
    //     //  println!("T is i32");
    //     // }
    //     // Err(YsErr::)
    //     todo!;
    // }

    pub fn get_int(&self) -> Result<i64, YsError> {
        match self {
            Value::Integer(i) => Ok(*i),
            _ => {return Err(YsError::with_kind_message(TypeError, "Value is not an Integer".to_string()));}
        }
    }

    pub fn get_float(&self) -> Result<f64, YsError> {
        match self {
            Value::Float(f) => Ok(*f),
            _ => {return Err(YsError::with_kind_message(TypeError, "Value is not a Float".to_string()));}
        }
    }

    pub fn get_bool(&self) -> Result<bool, YsError> {
        match self {
            Value::Bool(b) => Ok(*b),
            _ => {return Err(YsError::with_kind_message(TypeError, "Value is not a Bool".to_string()));}
        }
    }

    pub fn get_string(&self) -> Result<&mut String, YsError> {
        match self {
            Value::StringRef(b) => {
                let r = cur_vm().heap.get_string(*b)? as *mut String;
                let sr = unsafe {
                    &mut *r
                };
                Ok(sr)
            },
            _ => {return Err(YsError::with_kind_message(TypeError, "Value is not a String".to_string()));}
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

pub enum CallableObject {
    Closure(Closure),
    MethodCall(ObjectMethod)
}

pub struct Callable {
    this: Option<Value>,
    call: CallableObject
}

#[derive(Debug, Clone)]
pub struct Closure {
    pub module_idx: usize, // Index into VM.modules
    pub func_idx: usize,   // Index into Module.functions
    pub upvalues: Vec<usize>,
    pub this: Option<Value>,
}

pub type Constructor = fn(&[Value]) -> Result<Value, YsError>;
pub type Destructor = fn(Value);

pub type ObjectMethod = fn(Value, &[Value]) -> Result<CallResult, YsError>;

// pub trait YsObjectType {
//     fn name(&self) -> String;
//     fn new_object(&self, args: &[Value]) -> Result<YsObject, YsError>;
//     fn methods(&self) -> HashMap<&str, ObjectMethod>;
//     fn properties(&self) -> HashMap<&str, &str>;
//     fn get_property(&self, obj: Value, key: &str) -> Option<Value>;

// }

// pub struct YsObjectTypeType {
//     base: YsObjectType,
// }

// impl YsObjectTypeType {
//     pub fn new() -> YsObjectTypeType {
//         let mut b = YsObjectType::new("type".to_string());
        


//         YsObjectTypeType { base: b }
//     }
// }

pub struct YsObjectType<T: Sized + 'static> {
    obj: YsObject<()>,
    name: &'static str,
    constructor: Option<Constructor>,
    destructor: Option<Destructor>,
    methods: HashMap<&'static str, ObjectMethod>,
    properties: HashMap<&'static str, &'static YsObjectType<()>>,
    value: Option<Value>, // type value
    _mark: PhantomData<T>,
    
}

unsafe impl<T> Sync for YsObjectType<T> {}
unsafe impl<T> Send for YsObjectType<T> {}

fn as_int(this: Value, _args: &[Value]) -> FuncCallResult {
    match this {
        Value::Null => Ok(CallResult::Return(Some(Value::Integer(0)))),
        Value::Integer(_) => Ok(CallResult::Return(Some(this))),
        Value::Float(f) => Ok(CallResult::Return(Some(Value::Integer(f as i64)))),
        Value::Bool(b) => Ok(CallResult::Return(Some(Value::Integer(b as i64)))),
        _ => Err(YsError::with_kind_message(RuntimeError, format!("{:?} cannot be converted to an Integer", this)))
    }
}


pub struct I64 {
}

impl I64 {
    pub fn as_float(this:Value, _args: &[Value]) -> FuncCallResult {
        todo!()
    }
}



static YS_TYPE_TYPE: LazyLock<&'static YsObjectType<()>> = LazyLock::new(|| {
    let t = init_ys_object_root_type();
    Box::leak(t)
});

static INT_TYPE: LazyLock<&'static YsObjectType<i64>> = LazyLock::new(|| {
    let mut t = YsObjectType::<i64>::new("Integer");
    t.methods.insert("as_int", as_int);
    
    Box::leak(t)
});

static BOOL_TYPE: LazyLock<&'static YsObjectType<bool>> = LazyLock::new(|| {
    let t = YsObjectType::<bool>::new("Bool");
    Box::leak(t)
});

static FLOAT_TYPE: LazyLock<&'static YsObjectType<f64>> = LazyLock::new(|| {
    let t = YsObjectType::<f64>::new("Float");
    Box::leak(t)
});

static STRING_TYPE: LazyLock<&'static YsObjectType<String>> = LazyLock::new(|| {
    let t = YsObjectType::<String>::new("String");
    Box::leak(t)
});

fn ys_object_type_ctor(args: &[Value]) -> Result<Value, YsError> {
    todo!()
}

fn init_ys_object_root_type() -> Box<YsObjectType<()>> {
    let t = YsObjectType {obj: YsObject { __type: std::ptr::null(), 
            object: std::ptr::null() },
            name: "Type",
            constructor: None,
            destructor: None,
            methods: HashMap::new(),
            properties: HashMap::new(),
            value: None,
            _mark: PhantomData,
        };
    let mut p = Box::new(t);
    let mp = p.as_mut();
    mp.obj.__type = mp as *const YsObjectType<()>;
    mp.obj.object = mp as *const YsObjectType<()> as *const ();
    p
    
}

impl<T: Sized + 'static> YsObjectType<T> {

    pub fn get_type(obj: Value) -> &'static YsObjectType<T> {
        todo!()
    }

    pub fn alloc_object(t: T, tp: &'static YsObjectType<T>) -> YsObject<T> 
        where T: Sized
    {
        let p = Box::new(t);
        let obj = YsObject{__type: tp as *const YsObjectType<T>, object: Box::leak(p) as *const T};
        obj
    }

    pub fn new(name: &'static str) -> Box<YsObjectType<T>> {
        let t = Self{obj: YsObject { __type: std::ptr::null(), 
            object: std::ptr::null() },
            name,
            constructor: None,
            destructor: None,
            methods: HashMap::new(),
            properties: HashMap::new(),
            value: None,
            _mark: PhantomData
        };
        let mut p = Box::new(t);
        let mp = p.as_mut();
        mp.obj.__type = *YS_TYPE_TYPE as *const YsObjectType<()>; // every type is a type object whose type is type
        mp.obj.object = mp as *const YsObjectType<T> as *const ();
        p
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn methods(&self) -> &HashMap<&str, ObjectMethod> {
        &self.methods
    }

    
    pub fn drop(&self, obj: Value) {
        if let Some(d) = self.destructor {
            d(obj);
        }

    } 
    
}

#[derive(Debug)]
pub struct YsObject<T: Sized + 'static> {
    __type: *const YsObjectType<T>,
    object: *const T,
}

impl<T: Sized> YsObject<T> {

    pub fn get_type(&self) -> &YsObjectType<T> {
        unsafe { &*self.__type }
    }

    pub fn get_object(&self) -> &mut T {
        unsafe { &mut *(self.object as *mut T) }
    }

    pub fn get_as<R>(&self) -> &mut R {
        unsafe { &mut *(self.object as *mut R) }
    }

    pub fn as_raw(&self) -> &YsObject<()> {
        unsafe { &*(self as *const YsObject<T> as *const YsObject<()>) }
    }

    pub fn as_raw_mut(&mut self) -> &mut YsObject<()> {
        unsafe { &mut *(self as *mut YsObject<T> as *mut YsObject<()>) }
    }

    pub fn from_raw(o: &YsObject<()>) -> &YsObject<T> {
        unsafe { &*(o as *const YsObject<()> as *const YsObject<T>) }
    }

    pub fn from_raw_mut(o: &mut YsObject<()>) -> &YsObject<T> {
        unsafe { &mut *(o as *mut YsObject<()> as *mut YsObject<T>) }
    }
}

#[derive(Debug)]
pub enum HeapObj {
    Free,
    String(YsObject<String>),
    Object(YsObject<HashMap<String, Value>>),
    Array(YsObject<Vec<Value>>),
    ByteArray(YsObject<Vec<u8>>),
    Closure(YsObject<Closure>),
    UpValue(YsObject<UpValue>),
    Range(YsObject<RangeValue>),
    Iterator(YsObject<IteratorValue>),
    Error(YsObject<YsError>),
    Opaque(YsObject<()>),
}

// impl HeapObj {

//     fn error(&self, msg: String) -> YsError {
//         YsError::with_kind_message(IllegalArgument, msg)
//     }

//     pub fn get_string(&self) -> Result<&mut String, YsError> {
//         match self {
//             HeapObj::String(o) => Ok(o.get_object()),
//             _ => Err(self.error(format!("{:?} is not a String", self)))
//         }
//     }

//     pub fn get_object(&self) -> Result<&mut HashMap<String, Value>, YsError> {
//         match self {
//             HeapObj::Object(o) => Ok(o.get_object()),
//             _ => Err(self.error(format!("{:?} is not an Object", self)))
//         }
//     }

//     pub fn get_array(&self) -> Result<&mut Vec<Value>, YsError> {
//         match self {
//             HeapObj::Array(o) => Ok(o.get_object()),
//             _ => Err(self.error(format!("{:?} is not an Array", self)))
//         }
//     }

//     pub fn get_byte_array(&self) -> Result<&mut Vec<u8>, YsError> {
//         match self {
//             HeapObj::ByteArray(o) => Ok(o.get_object()),
//             _ => Err(self.error(format!("{:?} is not a ByteArray", self)))
//         }
//     }

//     pub fn get_closure(&self) -> Result<&mut Closure, YsError> {
//         match self {
//             HeapObj::Closure(o) => Ok(o.get_object()),
//             _ => Err(self.error(format!("{:?} is not a ByteArray", self)))
//         }
//     }

//     pub fn get_upvalue(&self) -> Result<&mut UpValue, YsError> {
//         match self {
//             HeapObj::UpValue(o) => Ok(o.get_object()),
//             _ => Err(self.error(format!("{:?} is not a ByteArray", self)))
//         }
//     }

//     pub fn get_range(&self) -> Result<&mut RangeValue, YsError> {
//         match self {
//             HeapObj::Range(o) => Ok(o.get_object()),
//             _ => Err(self.error(format!("{:?} is not a ByteArray", self)))
//         }
//     }

//     pub fn get_iterator(&self) -> Result<&mut IteratorValue, YsError> {
//         match self {
//             HeapObj::Iterator(o) => Ok(o.get_object()),
//             _ => Err(self.error(format!("{:?} is not an Iterator", self)))
//         }
//     }

//     pub fn get_error(&self) -> Result<&mut YsError, YsError> {
//         match self {
//             HeapObj::Error(o) => Ok(o.get_object()),
//             _ => Err(self.error(format!("{:?} is not an Error", self)))
//         }
//     }

//     pub fn get_as<T>(&self) -> Result<&mut T, YsError> {
//         match self {
//             HeapObj::Opaque(o) => Ok(o.get_as::<T>()),
//             _ => Err(self.error(format!("{:?} couldn't be converted as {}", self, type_name::<T>())))
//         }
//     }



// }

#[derive(Debug)]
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
    File(File),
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
        self.data.pop().ok_or_else(|| YsError::with_kind(StackUnderflow))
    }

    pub fn peek(&self) -> Result<Value, YsError> {
        self.data
            .last()
            .cloned()
            .ok_or_else(|| YsError::with_kind_message(VMError, "Stack is empty".to_string()))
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
}

impl CallStack {
    pub fn new() -> Self {
        CallStack {
            frames: Vec::new(),
            current_exception: None,
            pending_rethrow: None,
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
    pub module: &'static Module,
    pub func: &'static Function,
    pub ip: usize,
    pub local_variables: Vec<(Value, i64)>,
    pub closure: Value,
    pub function_name: String,
}

impl CallFrame {
    pub fn new(
        vm: &Arc<YsVM>,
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
 
        let mut module = vm.get_module(module_idx)?;
        let mut func = module.module.get_function(func_idx).ok_or_else(|| {
            YsError::with_kind_message(VMError, format!("Function not found, index: {}, module: {}", func_idx, &module.module.name))
        })?;

        let mut m_idx = module_idx;
        let mut f_idx = func_idx;
        if func.is_native() && module.module.ex_module.is_none() {
            // only builtin functions called without the module prefix go here
            let m = vm.load_module("builtin")?;
            let bm = m.0.module;
            let bf = bm
                .load_function(&func.name)
                .ok_or_else(|| YsError::with_kind_message(RuntimeError, 
                    format!("No builtin function found: {}", &func.name)))?;
            if bm.ex_module.is_none() {
                return Err(YsError::with_kind_message(VMError, format!("No interpreter for native function: {}", &func.name)));
            }
            m_idx = m.1;
            f_idx = bf.0;
            module = m.0;
            func = bf.1;
        }

        Ok(CallFrame {
            module_idx: m_idx,
            func_index: f_idx,
            module: &module.module,
            func: func,
            ip: ip,
            local_variables: loc,
            closure: closure,
            function_name: func.name.clone(),
        })
    }

    pub fn close_upvalues(&self, heap: &Heap) {
        self.local_variables.iter().filter(|(v, i)| *i >= 0)
            .map(|(v, i)| (v, heap.get_upvalue(*i as usize)))
            .filter(|(_, u)| u.is_ok())
            .for_each(|(v, r)|r.unwrap().close(*v));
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

pub fn new_value<T: 'static>(v: T) -> Value {

    let t = TypeId::of::<T>();
    todo!();
    // match type_name::<T>() {
    //     type_name::<i32>() => {

    //     }
    //     _ todo!()
    // }
}

macro_rules! value_error {
    ($($arg:tt)*) => {
        YsError::with_kind_message(IllegalArgument, format!($($arg)*))
    };
}

#[ys_type(i64, "Integer")]
impl Integer {

    #[method]
    pub fn as_float(this: Value, args: &[Value]) -> FuncCallResult {
        match this {
            Value::Integer(i) => Ok(CallResult::Return(Some(Value::Float(i as f64)))),
            _ => Err(value_error!("{:?} is not an Integer", this))
        }
        
    }

    #[method]
    pub fn as_bool(this: Value, args: &[Value]) -> FuncCallResult {
        match this {
            Value::Integer(i) => {
                let b = if i == 0 { false } else { true };
                Ok(CallResult::Return(Some(Value::Bool(b))))
            },
            _ => Err(value_error!("{:?} is not an Integer", this))
        }
        
    }
    
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

use crate::{error::YsError, rt::{Closure, Value, YsObject, YsObjectType}};

    fn test_ctor(v: &[Value]) -> Result<Value, YsError> {
        todo!()
    }
    #[test]
    fn test_object_types() {
        let mut tp = YsObjectType::<i64>::new("Integer");
        tp.methods.extend(HashMap::new().iter());
        let t = YsObjectType::<i64>::alloc_object(1i64, Box::leak(tp));
        

        let i = t.get_type();
        
        struct A {a: i32}
        let a = A{a:33};
        let oa = YsObjectType::alloc_object(a, Box::leak(YsObjectType::<A>::new("A")));

        let aa = YsObject::<A>::from_raw((&oa).as_raw()).get_object();

        // YsObjectType::<i64>::alloc_object(1i64, Box::leak(tp));
        
        // i.methods.get(k)

    }

}
