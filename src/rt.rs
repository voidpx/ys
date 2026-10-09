use std::{
    any::{TypeId, type_name}, collections::{HashMap, HashSet}, fs::File, marker::PhantomData, rc::Rc, sync::{Arc, LazyLock, atomic::{AtomicBool, AtomicU64, Ordering::{Acquire, Relaxed, Release}}},
};

use ys_macros::ys_type;

use crate::{
    error::{
        YsError,
        YsErrorKind::{IllegalArgument, RuntimeError, StackUnderflow, TypeError, VMError},
    }, heap::Heap, module::{Function, Module}, rt::Value::{Bool, ByteArrayRef, ErrorRef, Integer, IteratorRef, ObjectCallRef, ObjectRef, OpaqueRef, RangeRef}, vm::{LoadedModule, YsVM, cur_vm},
};

pub enum CallResult {
    Return(Option<Value>),
    Restart, // restart the call when it's ready next time
    Yield,   // continue with next instructions when it's ready next time
}

pub type FuncCallResult = YsResult<CallResult>;

pub type YsResult<T> = Result<T, YsError>;

#[macro_export]
macro_rules! argument_error {
    ($($arg:tt)*) => {
        YsError::with_kind_message(IllegalArgument, format!($($arg)*))
    };
}

#[macro_export]
macro_rules! type_error {
    ($($arg:tt)*) => {
        YsError::with_kind_message(TypeError, format!($($arg)*))
    };
}

#[macro_export]
macro_rules! vm_error {
    ($($arg:tt)*) => {
        YsError::with_kind_message(VMError, format!($($arg)*))
    };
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
    ObjectCallRef(usize),// index into heap
    RangeRef(usize),     // Index into Heap (Range object)
    IteratorRef(usize),  // Index into Heap (Iterator object)
    ErrorRef(usize),     // Index into heap
    OpaqueRef(usize),    // Index into Heap (Opaque object)
    
    ModuleRef(usize),    // Index into vm loaded modules
    YrRef(u64),          // yr id
}

fn to_raw_type<T>(t: &YsObjectType<T>) -> &YsObjectType<()> {
    let p = t as *const YsObjectType<T> as *const YsObjectType<()>;
    unsafe {&*p}
}

/// methods on Value
impl Value {

    pub fn get_heap_obj(&self) -> YsResult<&mut YsObject<()>> {
        todo!()
    }

    pub fn is_heap_obj(&self) -> bool {
        match self {
            Value::Null |
            Value::Integer(_) |
            Value::Float(_) |
            Value::Bool(_) |
            Value::ModuleRef(_) |
            Value::YrRef(_) => false,

            Value::StringRef(_) | ObjectRef(_) |
            Value::ArrayRef(_) | ByteArrayRef(_) |
            Value::ClosureRef(_) | ObjectCallRef(_) |
            RangeRef(_) | IteratorRef(_) |
            ErrorRef(_) | OpaqueRef(_) => true
        }
    }

    pub fn get_type(&self, h: &Heap) -> YsResult<&'static YsObjectType<()>> {
        let t = match self {
            Value::Null => &*NULLTYPE,
            Value::Integer(_) => to_raw_type(&*INTEGERTYPE),
            Value::Float(_) => to_raw_type(&*FLOATTYPE),
            Value::Bool(_) => to_raw_type(&*BOOLTYPE),
            Value::ModuleRef(_) => to_raw_type(&*MODULETYPE),
            Value::YrRef(_) => to_raw_type(&*YRTYPE),

            Value::StringRef(i) | ObjectRef(i) |
            Value::ArrayRef(i) | ByteArrayRef(i) |
            Value::ClosureRef(i) | ObjectCallRef(i) |
            RangeRef(i) | IteratorRef(i) |
            ErrorRef(i) | OpaqueRef(i) => {
                let o = h.get_heap_object_raw(*i)?;
                o.get_type()
            }
            
        };
        Ok(t)
    }

    pub fn get_property(&self, key: &str, h: &Heap) -> YsResult<Option<Value>> {
        let t = self.get_type(h)?;
        // t.load_attr

        todo!()
    }

    pub fn get_int(&self) -> YsResult<i64> {
        match self {
            Value::Integer(i) => Ok(*i),
            _ => {
                return Err(type_error!("Value is not an Integer: {:?}", self));
            }
        }
    }

    pub fn get_float(&self) -> YsResult<f64> {
        match self {
            Value::Float(f) => Ok(*f),
            _ => {
                return Err(type_error!("Value is not a Float: {:?}", self));
            }
        }
    }

    pub fn get_bool(&self) -> YsResult<bool> {
        match self {
            Value::Bool(b) => Ok(*b),
            _ => {
                return Err(type_error!("Value is not a Bool: {:?}", self));
            }
        }
    }

    pub fn get_string(&self, h: &Heap) -> YsResult<&mut String> {
        match self {
            Value::StringRef(b) => {
                let r = h.get_string(*b)? as *mut String;
                let sr = unsafe { &mut *r };
                Ok(sr)
            }
            _ => {
                return Err(type_error!("Value is not a String: {:?}", self));
            }
        }
    }

    pub fn get_array(&self, h: &Heap) -> YsResult<&mut Vec<Value>> {
        match self {
            Value::ArrayRef(b) => {
                let r = h.get_array(*b)? as *mut Vec<Value>;
                let ar = unsafe { &mut *r };
                Ok(ar)
            }
            _ => {
                return Err(type_error!("Value is not an Array: {:?}", self));
            }
        }
    }

    pub fn get_object(&self, h: &Heap) -> YsResult<&mut HashMap<String, Value>> {
        match self {
            Value::ObjectRef(b) => {
                let r = h.get_object(*b)? as *mut HashMap<String, Value>;
                let or = unsafe { &mut *r };
                Ok(or)
            }
            _ => {
                return Err(type_error!("Value is not an Object: {:?}", self));
            }
        }
    }

    pub fn get_closure(&self, h: &Heap) -> YsResult<&mut Closure> {
        match self {
            Value::ClosureRef(b) => {
                let r = h.get_closure(*b)? as *mut Closure;
                let cr = unsafe { &mut *r };
                Ok(cr)
            }
            _ => {
                return Err(type_error!("Value is not a Closure: {:?}", self));
            }
        }
    }

    pub fn get_byte_array(&self, h: &Heap) -> YsResult<&mut Vec<u8>> {
        match self {
            Value::ByteArrayRef(b) => {
                let r = h.get_byte_array(*b)? as *mut Vec<u8>;
                let br = unsafe { &mut *r };
                Ok(br)
            }
            _ => {
                return Err(type_error!("Value is not a ByteArray: {:?}", self));
            }
        }
    }

    pub fn get_range(&self, h: &Heap) -> YsResult<&mut RangeValue> {
        match self {
            Value::RangeRef(b) => {
                let r = h.get_range(*b)? as *mut RangeValue;
                let rr = unsafe { &mut *r };
                Ok(rr)
            }
            _ => {
                return Err(type_error!("Value is not a Range: {:?}", self));
            }
        }
    }

    pub fn get_iterator(&self, h: &Heap) -> YsResult<&mut IteratorValue> {
        match self {
            Value::IteratorRef(b) => {
                let r = h.get_iterator(*b)? as *mut IteratorValue;
                let ir = unsafe { &mut *r };
                Ok(ir)
            }
            _ => {
                return Err(type_error!("Value is not an Iterator: {:?}", self));
            }
        }
    }

    pub fn get_opaque(&self, h: &Heap) -> YsResult<&mut YsObject<()>> {
        match self {
            Value::OpaqueRef(b) => {
                let r = h.get_heap_object(*b)? as *mut YsObject<()>;
                let or = unsafe { &mut *r };
                Ok(or)
            }
            _ => {
                return Err(type_error!("Value is not an Opaque: {:?}", self));
            }
        }
    }

    pub fn get_error(&self, h: &Heap) -> YsResult<&mut YsError> {
        match self {
            Value::ErrorRef(b) => {
                let r = h.get_error(*b)? as *mut YsError;
                let er = unsafe { &mut *r };
                Ok(er)
            }
            _ => {
                return Err(type_error!("Value is not an Error: {:?}", self));
            }
        }
    }

    pub fn get_module_id(&self) -> YsResult<usize> {
        match self {
            Value::ModuleRef(b) => Ok(*b),
            _ => {
                return Err(type_error!("Value is not a Module: {:?}", self));
            }
        }
    }

    pub fn get_yr_id(&self) -> YsResult<u64> {
        match self {
            Value::YrRef(id) => Ok(*id),
            _ => {
                return Err(type_error!("Value is not a Y routine: {:?}", self));
            }
        }
    }
}

impl Value {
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
            Value::ObjectCallRef(idx) => {
                format!("<object call at {}>", idx)
            }
            Value::ModuleRef(idx) => {
                format!("<module at {}>", idx)
            }
            Value::ErrorRef(idx) => {
                format!("<error at {}>", idx)
            }
            Value::RangeRef(idx) => match heap.get_range(*idx) {
                Ok(range) => {
                    if range.is_empty() {
                        return "Range(EMPTY)".to_string();
                    }
                    let step_str = if range.step == 1 {
                        "".to_string()
                    } else {
                        format!(", step: {}", range.step)
                    };
                    let inclusive_str = if range.inclusive { ", inclusive" } else { "" };
                    format!(
                        "Range(first: {}, last: {}{}{})",
                        range.first, range.last, step_str, inclusive_str
                    )
                }
                Err(_) => format!("RangeRef(<invalid index {}>)", idx),
            },
            Value::IteratorRef(idx) => match heap.get_iterator(*idx) {
                Ok(iter) => {
                    format!(
                        "Iterator(source: {:?}, pos: {}, keys: {:?})",
                        iter.source, iter.pos, iter.keys
                    )
                }
                Err(_) => format!("IteratorRef(<invalid index {}>)", idx),
            },
            Value::YrRef(id) => {
                format!("Y routine(id: {})", id)
            }

            Value::OpaqueRef(idx) => {
                format!("OpaqueRef({})", idx)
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
    pub const EMPTY: RangeValue = RangeValue {
        first: 0,
        last: -1,
        step: 1,
        inclusive: false,
    };

    /// `start .. end` (exclusive upper bound).
    pub fn new_exclusive(start: i64, end: i64) -> Self {
        if start < end {
            RangeValue {
                first: start,
                last: end - 1,
                step: 1,
                inclusive: false,
            }
        } else {
            Self::EMPTY
        }
    }

    /// `start ..= end` (inclusive upper bound).
    pub fn new_inclusive(start: i64, end: i64) -> Self {
        if start <= end {
            RangeValue {
                first: start,
                last: end,
                step: 1,
                inclusive: true,
            }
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
        if self.step > 0 {
            self.last < self.first
        } else {
            self.last > self.first
        }
    }

    /// Is `pos` a value we should still yield?
    pub fn in_range(&self, pos: i64) -> bool {
        if self.step > 0 {
            pos <= self.last
        } else {
            pos >= self.last
        }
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

pub enum Callable {
    Closure(Closure),
    MethodCall(ObjectMethod),
}

pub struct ObjectCall {
    this: Option<Value>,
    call: Callable,
}

#[derive(Debug, Clone)]
pub struct Closure {
    pub module_idx: usize, // Index into VM.modules
    pub func_idx: usize,   // Index into Module.functions
    pub upvalues: Vec<usize>,
    pub this: Option<Value>,
}

pub type Constructor = fn(&[Value]) -> YsResult<Value>;
pub type Destructor = fn(Value);

pub type ObjectMethod = fn(Value, &[Value]) -> YsResult<CallResult>;

pub struct Operators {
    pub add: Option<ObjectMethod>,
    pub sub: Option<ObjectMethod>,
    pub mul: Option<ObjectMethod>,
    pub div: Option<ObjectMethod>,
    pub rem: Option<ObjectMethod>,
    pub eq: Option<ObjectMethod>,
    pub lt: Option<ObjectMethod>,
}

impl Operators {
    fn new() -> Self {
        Self{add: None, sub: None, mul: None, div: None, rem: None, eq: None, lt: None}
    }
}

pub struct YsObjectType<T: Sized + 'static> {
    obj: YsObject<()>,
    name: &'static str,
    constructor: Option<Constructor>,
    destructor: Option<Destructor>,
    methods: HashMap<&'static str, ObjectMethod>,
    properties: HashMap<&'static str, &'static YsObjectType<()>>,
    load_property: Option<fn(Value, &str) -> YsResult<Value>>,
    value: Option<Value>, // type value
    _mark: PhantomData<T>,
    pub operators: Operators,
}

unsafe impl<T> Sync for YsObjectType<T> {}
unsafe impl<T> Send for YsObjectType<T> {}

static YS_TYPE_TYPE: LazyLock<&'static YsObjectType<()>> = LazyLock::new(|| {
    let t = init_ys_object_root_type();
    t
});

fn init_ys_object_root_type() -> &'static YsObjectType<()> {
    let t = YsObjectType::new0("Type");
    let p = Box::new(Object::new(t));
    let mp = Box::leak(p);
    mp.obj.obj.__type = &mp.obj as *const YsObjectType<()>;
    mp.obj.obj.object = mp as *const Object<YsObjectType<()>> as *const Object<()>;
    &mp.obj
}

impl<T: Sized + 'static> YsObjectType<T> {
    fn new0(name: &'static str) -> Self {
        Self {
            obj: YsObject {
                // prev: std::ptr::null(),
                // next: std::ptr::null(),
                __type: std::ptr::null(),
                object: std::ptr::null(),
            },
            name: name,
            constructor: None,
            destructor: None,
            methods: HashMap::new(),
            operators: Operators::new(),
            properties: HashMap::new(),
            load_property: None,
            value: None,
            _mark: PhantomData,
        }
    }

    pub fn alloc_object(&self, v: T) -> YsObject<T>
    where
        T: Sized,
    {
        let p = Box::new(Object::new(v));
        let obj = YsObject {
            __type: self as *const YsObjectType<T>,
            object: Box::leak(p),
        };
        obj
    }

    // pub fn load_property(&self, obj: Value, key: &str) -> YsResult<Value> {
    //     if let Some(load) = self.load_property {
    //         return load(obj, key);
    //     }
    //     if let Some(m) = self.methods.get(key) {
    //         if obj.is_heap_obj() {
    //             let h = &cur_vm().heap;

    //         }
    //         obj.get_property(key, h)
    //         let obj = h.get_heap_object(idx)?
    //         Ok(Value::ObjectCallRef(0)) // TODO: return a closure that calls the met
    //     } else {
    //         Err(YsError::with_kind_message(
    //             RuntimeError,
    //             format!("Attribute {} not found on type {}", attr, self.name),
    //         ))
    //     }
    //     todo!()
    // }

    pub fn new(name: &'static str, methods: HashMap<&'static str, ObjectMethod>) -> &'static mut YsObjectType<T> {
        let mut t = Self::new0(name);
        t.methods.extend(methods);
        t.operators.add = t.methods.get("+").copied();
        t.operators.sub = t.methods.get("-").copied();
        t.operators.mul = t.methods.get("*").copied();
        t.operators.div = t.methods.get("/").copied();
        t.operators.rem = t.methods.get("%").copied();
        t.operators.eq = t.methods.get("=").copied();
        t.operators.lt = t.methods.get("<").copied();
        let p = Box::new(Object::new(t));
        let mp = Box::leak(p);
        mp.obj.obj.__type = *YS_TYPE_TYPE as *const YsObjectType<()>;
        mp.obj.obj.object = mp as *const Object<YsObjectType<T>> as *const Object<()>;
        &mut mp.obj
    }

    pub fn name(&self) -> &str {
        self.name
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
struct Object<T> {
    rc: AtomicU64,
    obj: T,
    loaded_properties: HashMap<String, Value>,
}

impl<T> Object<T> {
    pub fn new(obj: T) -> Self {
        Object {
            rc: AtomicU64::new(0),
            obj,
            loaded_properties: HashMap::new(),
        }
    }
}

#[derive(Debug)]
pub struct YsObject<T: Sized + 'static> {
    // prev: *const YsObject<()>,
    // next: *const YsObject<()>,
    __type: *const YsObjectType<T>,
    object: *const Object<T>, // object data and loaded properties
}

impl<T: Sized> YsObject<T> {

    pub fn get(&self) -> &Self {
        unsafe { &mut *(self.object as *mut Object<T>) }.rc.fetch_add(1, Acquire);
        self
    }

    pub fn put<F>(&mut self, mut heap_free: F)
     where F: FnMut()
    {
        let o = unsafe { &mut *(self.object as *mut Object<T>) };
        loop {
            let c = o.rc.load(Relaxed);
            if c == 0 { // already released
                break;
            }
            let r = c - 1;
            let ret = o.rc.compare_exchange(c, r, Release, Relaxed);
            if let Ok(_) = ret {
                if r == 0 { // rc 1->0: release, should be only called once.
                    let _b = unsafe {
                        Box::from_raw(&mut *(self.object as *mut Object<T>))  
                    };
                    self.object = std::ptr::null();
                    
                    heap_free(); // free the heap slot

                }
                break;
            }
        }
    }

    pub fn get_type(&self) -> &'static YsObjectType<T> {
        unsafe { &*self.__type }
    }

    pub fn get_object(&self) -> &mut T {
        &mut unsafe { &mut *(self.object as *mut Object<T>) }.obj
    }

    pub fn get_as<R>(&self) -> &mut R {
        &mut unsafe { &mut *(self.object as *mut Object<R>) }.obj
    }

    pub fn get_properties(&self) -> &mut HashMap<String, Value> {
        &mut unsafe { &mut *(self.object as *mut Object<T>) }.loaded_properties
    }

    pub fn move_to_raw(self) -> YsObject<()> {
        YsObject {
            __type: self.__type as *const YsObjectType<()>,
            object: self.object as *const Object<()>,
        }
    }

    pub fn from_raw(o: &mut YsObject<()>) -> &mut YsObject<T> {
        unsafe { &mut *(o as *const YsObject<()> as *mut YsObject<T>) }
    }
}

#[derive(Debug)]
pub enum HeapObject {
    Free,
    Object(YsObject<()>),
}

impl HeapObject {
    pub fn get_object_raw(&mut self) -> YsResult<&mut YsObject<()>> {
        match self {
            HeapObject::Object(o) => Ok(o),
            _ => Err(vm_error!("Heap reference error")),
        }
    }

    pub fn get_object<T>(&mut self) -> YsResult<&mut YsObject<T>> {
        Ok(YsObject::from_raw(self.get_object_raw()?))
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
        self.data
            .pop()
            .ok_or_else(|| YsError::with_kind(StackUnderflow))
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
            YsError::with_kind_message(
                VMError,
                format!(
                    "Function not found, index: {}, module: {}",
                    func_idx, &module.module.name
                ),
            )
        })?;

        let mut m_idx = module_idx;
        let mut f_idx = func_idx;
        if func.is_native() && module.module.ex_module.is_none() {
            // only builtin functions called without the module prefix go here
            let m = vm.load_module("builtin")?;
            let bm = m.0.module;
            let bf = bm.load_function(&func.name).ok_or_else(|| {
                YsError::with_kind_message(
                    RuntimeError,
                    format!("No builtin function found: {}", &func.name),
                )
            })?;
            if bm.ex_module.is_none() {
                return Err(YsError::with_kind_message(
                    VMError,
                    format!("No interpreter for native function: {}", &func.name),
                ));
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
        self.local_variables
            .iter()
            .filter(|(v, i)| *i >= 0)
            .map(|(v, i)| (v, heap.get_upvalue(*i as usize)))
            .filter(|(_, u)| u.is_ok())
            .for_each(|(v, r)| r.unwrap().close(*v));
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
            format!(
                "  at {}:{}() [line {}]",
                self.mod_name, self.function_name, line
            )
        } else {
            format!(
                "  at {}:{}() [ip: 0x{:x}]",
                self.mod_name, self.function_name, self.instruction_pointer
            )
        }
    }
}

#[derive(Debug, Clone)]
pub struct StackTrace {
    frames: Vec<StackFrame>,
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

#[ys_type(YsError, "Error")]
impl YsErrorType {
    #[method]
    pub fn get_type(this: Value, _args: &[Value]) -> FuncCallResult {
        todo!()
    }
}



#[ys_type(Null, "Module")]
impl MoudleType {}

#[ys_type(Null, "YsRoutine")]
impl YrType {}

#[ys_type(String, "String")]
impl StringType {
    
     #[method("=")]
    pub fn equal(this: Value, args: &[Value]) -> FuncCallResult {
        check_args(args, 1)?;
        match (this, args[0]) {
            (Value::StringRef(x), Value::StringRef(y)) => {
                let r: bool;
                if x == y {
                    r = true;
                } else {
                    let h = &cur_vm().heap;
                    r = match (h.get_string(x), h.get_string(y)) {
                        (Ok(s1), Ok(s2)) => s1 == s2,
                        _ => false,
                    };
                }
                return Ok(CallResult::Return(Some(Value::Bool(r))));
            }
            _ => Err(argument_error!(
                    "Invalid types for ==: {:?} and {:?}",
                    this, args[0]))
        }
    }

}

// for the macro to work
type Obj = HashMap<String, Value>;
#[ys_type(Obj, "Object")]
impl ObjectType {}

#[ys_type(UpValue, "UpValue")]
impl UpValueType {}

#[ys_type(Closure, "Closure")]
impl ClosureType {}

#[ys_type(ObjectCall, "ObjectCall")]
impl ObjectCallType {}

type Array = Vec<Value>;
#[ys_type(Array, "Array")]
impl ArrayType {}

type ByteArray = Vec<u8>;
#[ys_type(ByteArray, "ByteArray")]
impl ByteArrayType {}

#[ys_type(usize, "Module")]
impl ModuleType {}

#[ys_type(u64, "YsRoutine")]
impl YsRoutineType {}

#[ys_type(IteratorValue, "Iterator")]
impl IteratorType {}

#[ys_type(RangeValue, "Range")]
impl RangeType {}

fn no_check_div_zero(_: &Value) -> YsResult<()> {
    Ok(())
}

fn check_div_zero(b: &Value) -> YsResult<()> {
    match b {
        Value::Integer(0) => Err(argument_error!("Division by zero")),
        _ => Ok(()),
    }
}

macro_rules! numeric_binop {
    ($name:ident, /) => {
        numeric_binop!(@impl $name, /, check_div_zero);
    };

    ($name:ident, %) => {
        numeric_binop!(@impl $name, %, check_div_zero);
    };

    ($name:ident, $op:tt) => {
        numeric_binop!(@impl $name, $op, no_check_div_zero);
    };

    (@impl $name:ident, $op:tt, $check:ident) => {
        fn $name(a: &Value, b: &Value) -> YsResult<Value> {
            match (a, b) {
                (Value::Integer(x), Value::Integer(y)) => {
                    $check(b)?;
                    Ok(Value::Integer(*x $op *y))}
                (Value::Float(x), Value::Float(y)) =>
                    Ok(Value::Float(*x $op *y)),
                (Value::Integer(x), Value::Float(y)) =>
                    Ok(Value::Float(*x as f64 $op *y)),
                (Value::Float(x), Value::Integer(y)) =>
                    Ok(Value::Float(*x $op *y as f64)),
                _ => Err(argument_error!(
                    "Invalid types for {}: {:?} and {:?}",
                    stringify!($op), a, b
                )),
            }
        }
    };
}

macro_rules! numeric_rel_op {
    ($name:ident, $op:tt) => {
        fn $name(a: &Value, b: &Value) -> YsResult<Value> {
            match (a, b) {
                (Value::Integer(x), Value::Integer(y)) => {
                    Ok(Value::Bool(*x $op *y))}
                (Value::Float(x), Value::Float(y)) =>
                    Ok(Value::Bool(*x $op *y)),
                (Value::Integer(x), Value::Float(y)) =>
                    Ok(Value::Bool((*x as f64) $op *y)),
                (Value::Float(x), Value::Integer(y)) =>
                    Ok(Value::Bool(*x $op *y as f64)),
                _ => Err(argument_error!(
                    "Invalid types for {}: {:?} and {:?}",
                    stringify!($op), a, b
                )),
            }
        }
    };
}

numeric_binop!(numeric_add, +);
numeric_binop!(numeric_sub, -);
numeric_binop!(numeric_mul, *);
numeric_binop!(numeric_div, /);
numeric_binop!(numeric_mod, %);
numeric_rel_op!(numeric_equal, ==);
numeric_rel_op!(numeric_less_than, <);

#[ys_type(i64, "Integer")]
impl BoolType {

     #[method("=")]
    pub fn equal(this: Value, args: &[Value]) -> FuncCallResult {
        check_args(args, 1)?;
        match (this, args[0]) {
            (Bool(a), Bool(b)) => Ok(CallResult::Return(Some(Value::Bool(a == b)))),
            _ => Err(argument_error!(
                    "Invalid types for ==: {:?} and {:?}",
                    this, args[0]))
        }
    }
}

#[ys_type(i64, "Integer")]
impl IntegerType {
    #[method("+")]
    pub fn add(this: Value, args: &[Value]) -> FuncCallResult {
        check_args(args, 1)?;
        Ok(CallResult::Return(Some(numeric_add(&this, &args[0])?)))
    }

    #[method("-")]
    pub fn sub(this: Value, args: &[Value]) -> FuncCallResult {
        check_args(args, 1)?;
        Ok(CallResult::Return(Some(numeric_sub(&this, &args[0])?)))
    }

    #[method("*")]
    pub fn mul(this: Value, args: &[Value]) -> FuncCallResult {
        check_args(args, 1)?;
        Ok(CallResult::Return(Some(numeric_mul(&this, &args[0])?)))
    }

    #[method("/")]
    pub fn div(this: Value, args: &[Value]) -> FuncCallResult {
        check_args(args, 1)?;
        Ok(CallResult::Return(Some(numeric_div(&this, &args[0])?)))
    }

    #[method("%")]
    pub fn mod_(this: Value, args: &[Value]) -> FuncCallResult {
        check_args(args, 1)?;
        Ok(CallResult::Return(Some(numeric_mod(&this, &args[0])?)))
    }

    #[method("=")]
    pub fn equal(this: Value, args: &[Value]) -> FuncCallResult {
        check_args(args, 1)?;
        Ok(CallResult::Return(Some(numeric_equal(&this, &args[0])?)))
    }

    #[method("<")]
    pub fn less_than(this: Value, args: &[Value]) -> FuncCallResult {
        check_args(args, 1)?;
        Ok(CallResult::Return(Some(numeric_less_than(&this, &args[0])?)))
    }

    #[method("asFloat")]
    pub fn as_float(this: Value, _args: &[Value]) -> FuncCallResult {
        match this {
            Value::Integer(i) => Ok(CallResult::Return(Some(Value::Float(i as f64)))),
            _ => Err(argument_error!("{:?} is not an Integer", this)),
        }
    }

    #[method("asBool")]
    pub fn as_bool(this: Value, _args: &[Value]) -> FuncCallResult {
        match this {
            Value::Integer(i) => {
                let b = if i == 0 { false } else { true };
                Ok(CallResult::Return(Some(Value::Bool(b))))
            }
            _ => Err(argument_error!("{:?} is not an Integer", this)),
        }
    }
}

#[ys_type(f64, "Float")]
impl FloatType {
    #[method("+")]
    pub fn add(this: Value, args: &[Value]) -> FuncCallResult {
        check_args(args, 1)?;
        Ok(CallResult::Return(Some(numeric_add(&this, &args[0])?)))
    }

    #[method("-")]
    pub fn sub(this: Value, args: &[Value]) -> FuncCallResult {
        check_args(args, 1)?;
        Ok(CallResult::Return(Some(numeric_sub(&this, &args[0])?)))
    }

    #[method("*")]
    pub fn mul(this: Value, args: &[Value]) -> FuncCallResult {
        check_args(args, 1)?;
        Ok(CallResult::Return(Some(numeric_mul(&this, &args[0])?)))
    }

    #[method("/")]
    pub fn div(this: Value, args: &[Value]) -> FuncCallResult {
        check_args(args, 1)?;
        Ok(CallResult::Return(Some(numeric_div(&this, &args[0])?)))
    }

    #[method("%")]
    pub fn mod_(this: Value, args: &[Value]) -> FuncCallResult {
        check_args(args, 1)?;
        Ok(CallResult::Return(Some(numeric_mod(&this, &args[0])?)))
    }

    #[method("=")]
    pub fn equal(this: Value, args: &[Value]) -> FuncCallResult {
        check_args(args, 1)?;
        Ok(CallResult::Return(Some(numeric_equal(&this, &args[0])?)))
    }

    #[method("<")]
    pub fn less_than(this: Value, args: &[Value]) -> FuncCallResult {
        check_args(args, 1)?;
        Ok(CallResult::Return(Some(numeric_less_than(&this, &args[0])?)))
    }

    #[method("asInt")]
    pub fn as_int(this: Value, _: &[Value]) -> FuncCallResult {
        match this {
            Value::Float(f) => Ok(CallResult::Return(Some(Value::Integer(f as i64)))),
            _ => Err(argument_error!("{:?} is not an Integer", this)),
        }
    }

    #[method("asBool")]
    pub fn as_bool(this: Value, _: &[Value]) -> FuncCallResult {
        match this {
            Value::Float(f) => {
                let b = if f == 0. { false } else { true };
                Ok(CallResult::Return(Some(Value::Bool(b))))
            }
            _ => Err(argument_error!("{:?} is not an Integer", this)),
        }
    }
}

#[inline]
pub fn check_args(args: &[Value], expected: usize) -> YsResult<()> {
    if args.len() != expected {
        return Err(argument_error!(
            "Expected {} arguments, got {}",
            expected,
            args.len()
        ));
    }
    Ok(())
}

type Null = ();
#[ys_type(Null, "Null")]
impl NullType {}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use crate::{
        error::YsError, rt::{Closure, INTEGERTYPE, Value, YsObject, YsObjectType},
    };

    fn test_ctor(v: &[Value]) -> Result<Value, YsError> {
        todo!()
    }
    #[test]
    fn test_object_types() {
        let mut tp = &*INTEGERTYPE;
        // tp.methods.extend(HashMap::new().iter());
        let t = tp.alloc_object(1i64);

        let i = t.get_type();

        struct A {
            a: i32,
        }
        let a = A { a: 33 };
        let mut oa = YsObjectType::<A>::new("A", HashMap::new()).alloc_object(a);

        let aa = &oa;

        if !Vec::<i32>::new().is_empty() {}
        // YsObjectType::<i64>::alloc_object(1i64, Box::leak(tp));

        // i.methods.get(k)
    }
}
