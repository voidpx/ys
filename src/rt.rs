use std::{
    any::{TypeId, type_name},
    cell::UnsafeCell,
    collections::{HashMap, HashSet},
    fs::File,
    marker::PhantomData,
    rc::Rc,
    sync::{
        Arc, LazyLock, RwLock,
        atomic::{
            AtomicBool, AtomicU64,
            Ordering::{Acquire, Relaxed, Release},
        },
    },
};

use ys_macros::ys_type;

use crate::{
    error::{
        YsError,
        YsErrorKind::{IllegalArgument, RuntimeError, StackUnderflow, TypeError, VMError},
    },
    heap::{Heap, Node},
    module::{Function, Module},
    vm::{YsVM, cur_vm},
};

pub enum CallResult {
    Return(Option<Value>),
    Restart, // restart the call when it's ready next time
    Yield,   // continue with next instructions when it's ready next time
}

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

#[macro_export]
macro_rules! runtime_error {
    ($($arg:tt)*) => {
        YsError::with_kind_message(RuntimeError, format!($($arg)*))
    };
}

#[macro_export]
macro_rules! null_pointer_error {
    ($($arg:tt)*) => {
        YsError::with_kind_message(NullPointer, format!($($arg)*))
    };
}

pub struct YsValue {
    obj: *const YsObject<()>,
}

/// ======= stack allocation======
pub const VT_NULL: u8 = 0;
pub const VT_INTEGER: u8 = 1;
pub const VT_FLOAT: u8 = 2;
pub const VT_BOOL: u8 = 3;
pub const VT_FUNC: u8 = 4;
 
pub const VT_NMCALL: u8 = 5;
pub const VT_YMCALL: u8 = 6;
pub const VT_CMCALL: u8 = 7;
 
pub const VT_MODULE: u8 = 8;
pub const VT_YR: u8 = 9;
 
/// ======== heap allocation=======
pub const VT_HEAP_OBJ: u8 = 10;
pub const VT_STRING: u8 = VT_HEAP_OBJ;
pub const VT_OBJECT: u8 = VT_HEAP_OBJ + 1;
pub const VT_ARRAY: u8 = VT_HEAP_OBJ + 2;
pub const VT_BYTEARRAY: u8 = VT_HEAP_OBJ + 3;
pub const VT_CLOSURE: u8 = VT_HEAP_OBJ + 4;
pub const VT_UPVALUE: u8 = VT_HEAP_OBJ + 5;
pub const VT_RANGE: u8 = VT_HEAP_OBJ + 6;
pub const VT_ITERATOR: u8 = VT_HEAP_OBJ + 7;
pub const VT_ERROR: u8 = VT_HEAP_OBJ + 8;
pub const VT_OPAQUE: u8 = VT_HEAP_OBJ + 9;
pub const VT_MAX: u8 = VT_OPAQUE;
 
// 8 bit type
pub const TYPE_MASK: u64 = 0xff00000000000000;
pub const TYPE_SHIFT: u64 = 56;

// const FLAG_MASK: u64 = 0x00ff000000000000;
// const FLAG_SHIFT: u64 = 48;

// const NMCALL_TYPE_SHIFT: u64 = 24;
// const NMCALL_TYPE_BITS: u64 = 32;
// const NMCALL_TYPE_MASK: u64 = (1 << NMCALL_TYPE_BITS) - 1;

// const NMCALL_METH_BITS: u64 = 24;
// const NMCALL_METH_MASK: u64 = (1 << NMCALL_METH_BITS) - 1;

// const YMCALL_MOD_SHIFT: u64 = 32;
// const YMCALL_MOD_BITS: u64 = 24;
// const YMCALL_MOD_MASK: u64 = (1 << YMCALL_MOD_BITS) - 1;

// const YMCALL_FUNC_BITS: u64 = 32;
// const YMCALL_FUNC_MASK: u64 = (1 << YMCALL_FUNC_BITS) - 1;

#[derive(Debug, PartialEq, Eq, Copy, Clone, Hash)]
pub struct Value {
    pub info: u64,
    pub obj: u64,
}

impl Value {

    #[inline]
    pub fn null() -> Self {
        Self { info: 0, obj: 0 }
    }

    #[inline]
    pub fn int(v: i64) -> Self {
        Self {
            info: (VT_INTEGER as u64) << TYPE_SHIFT,
            obj: v as u64,
        }
    }

    #[inline]
    pub fn float(v: f64) -> Self {
        Self {
            info: (VT_FLOAT as u64) << TYPE_SHIFT,
            obj: f64::to_bits(v),
        }
    }

    #[inline]
    pub fn bool(v: bool) -> Self {
        Self {
            info: (VT_BOOL as u64) << TYPE_SHIFT,
            obj: if v { 1 } else { 0 },
        }
    }

    #[inline]
    pub fn func(v: Func) -> Self {
        Self {
            info: (VT_FUNC as u64) << TYPE_SHIFT,
            obj: (v.module_idx as u64) << 32 | v.func_idx as u64,
        }
    }

    #[inline]
    pub fn yr(id: u64) -> Self {
        Self {
            info: (VT_YR as u64) << TYPE_SHIFT,
            obj: id
        }
    }

    #[inline]
    pub fn get_yr_id(&self) -> YsResult<u64> {
        self.check_type(VT_YR, "YsRoutine")?;
        Ok(self.obj)
    }

    #[inline]
    pub fn module(id: u32) -> Self {
        Self {
            info: (VT_MODULE as u64) << TYPE_SHIFT,
            obj: id as u64
        }
    }

    #[inline]
    pub fn get_module_id(&self) -> YsResult<u32> {
        self.check_type(VT_MODULE, "Module")?;
        Ok(self.obj as u32)
    }

    pub fn get_callable(&self) -> YsResult<Callable> {
        let t = self.get_type();
        let c = match t {
            VT_FUNC => Callable::Func(self.get_func()?),
            VT_CLOSURE => Callable::Closure(*self),
            VT_YMCALL | VT_CMCALL | VT_NMCALL => {
                let this_type = ((self.info >> (TYPE_SHIFT - 8)) & 0xff) as u8;
                let meth = if t == VT_YMCALL {
                    let m_idx = ((self.info >> 32) & 0xffff) as u32;
                    let f_idx = (self.info & 0xffffffff) as u32;
                    MethodCallable::Func(Func {
                        module_idx: m_idx,
                        func_idx: f_idx,
                    })
                } else if t == VT_CMCALL {
                    let c = self.info & ((1 << 48) - 1);
                    let closure = Self {
                        info: (VT_CLOSURE as u64) << TYPE_SHIFT,
                        obj: c,
                    };
                    MethodCallable::Closure(closure)
                } else if t == VT_NMCALL {
                    let m_idx = (self.info & ((1 << 32) - 1)) as u32;
                    MethodCallable::Method(m_idx)
                } else {
                    unreachable!();
                };
                Callable::ObjectMeth(ObjectMethodCall {
                    this: Self {
                        info: (this_type as u64) << TYPE_SHIFT,
                        obj: self.obj,
                    },
                    method: meth,
                })
            }
            _ => return Err(type_error!("Value {:?} is not a Callable", self)),
        };
        Ok(c)
    }

    pub fn callable(v: Callable) -> YsResult<Self> {
        match v {
            Callable::Func(f) => Ok(Self::func(f)),
            Callable::Closure(c) => Ok(c),
            Callable::ObjectMeth(m) => {
                let this = m.this;
                let mut vt = (this.get_type() as u64) << TYPE_SHIFT - 8;
                match m.method {
                    MethodCallable::Func(f) => {
                        vt |= (VT_YMCALL as u64) << TYPE_SHIFT;
                        vt |= ((f.module_idx as u64) & 0xffff) << 32 | f.func_idx as u64;
                    }
                    MethodCallable::Closure(c) => {
                        let closure = c.get_closure()?;
                        vt |= (VT_CMCALL as u64) << TYPE_SHIFT;
                        vt |= closure as *const Closure as u64;
                    }
                    MethodCallable::Method(m) => {
                        vt |= (VT_NMCALL as u64) << TYPE_SHIFT;
                        vt |= m as u64;
                    }
                };
                Ok(Self {
                    info: vt,
                    obj: this.obj,
                })
            }
        }
    }

    #[inline]
    pub fn string(v: String) -> Self {
        Value::heap_alloc(VT_STRING, || cur_vm().heap.alloc_string(v))
    }

    #[inline]
    pub fn byte_array(v: Vec<u8>) -> Self {
        Value::heap_alloc(VT_BYTEARRAY, || cur_vm().heap.alloc_byte_array(v))
    }

    #[inline]
    pub fn array(v: Vec<Value>) -> Self {
        Value::heap_alloc(VT_ARRAY, || cur_vm().heap.alloc_array(v))
    }

    #[inline]
    pub fn object(v: HashMap<String, Value>) -> Self {
        Value::heap_alloc(VT_OBJECT, || cur_vm().heap.alloc_object(v))
    }

    #[inline]
    pub fn closure(v: Closure) -> Self {
        Value::heap_alloc(VT_CLOSURE, || cur_vm().heap.alloc_closure(v))
    }

    #[inline]
    pub fn upvalue(v: UpValue) -> Self {
        Value::heap_alloc(VT_UPVALUE, || cur_vm().heap.alloc_upvalue(v))
    }

    #[inline]
    pub fn range(v: RangeValue) -> Self {
        Value::heap_alloc(VT_RANGE, || cur_vm().heap.alloc_range(v))
    }

    #[inline]
    pub fn iterator(v: IteratorValue) -> Self {
        Value::heap_alloc(VT_ITERATOR, || cur_vm().heap.alloc_iterator(v))
    }

    pub fn error(v: YsError) -> Self {
        Value::heap_alloc(VT_ERROR, || cur_vm().heap.alloc_error(v))
    }

    #[inline]
    pub fn heap_alloc<T, A>(t: u8, alloc: A) -> Self
    where
        T: 'static,
        A: FnOnce() -> &'static mut YsObject<T>,
    {
        let o = alloc() as *const YsObject<T>;
        Self {
            info: (t as u64) << TYPE_SHIFT,
            obj: o as u64,
        }
    }

    #[inline]
    pub fn is_null(&self) -> bool {
        self.get_type() == VT_NULL
    }

    #[inline]
    pub fn is(&self, tp: u8) -> bool {
        self.get_type() == tp
    }

    #[inline]
    fn get_type(&self) -> u8 {
        ((self.info & TYPE_MASK) >> TYPE_SHIFT) as u8
    }

    #[inline]
    pub fn get_obj_type(&self) -> YsResult<&YsObjectType<()>> {
        let t = match self.get_type() {
            VT_OPAQUE => self.get_heap_obj()?.get_type(),
            tp @ _ => YS_TYPES[tp as usize],
        };
        Ok(t)
    }

    #[inline]
    fn check_type(&self, tp: u8, tn: &str) -> YsResult<()> {
        if self.get_type() != tp {
            return Err(type_error!("{:?} is not of type {}", self, tn));
        }
        Ok(())
    }

    #[inline]
    pub fn is_heap_obj(&self) -> bool {
        self.get_type() >= VT_HEAP_OBJ
    }

    #[inline]
    pub fn get_int(&self) -> YsResult<i64> {
        self.check_type(VT_INTEGER, "Integer")?;
        Ok(self.obj as i64)
    }

    #[inline]
    pub fn get_float(&self) -> YsResult<f64> {
        self.check_type(VT_FLOAT, "Float")?;
        Ok(f64::from_bits(self.obj))
    }

    #[inline]
    pub fn get_bool(&self) -> YsResult<bool> {
        self.check_type(VT_BOOL, "Bool")?;
        Ok(self.obj != 0)
    }

    #[inline]
    pub fn get_func(&self) -> YsResult<Func> {
        self.check_type(VT_FUNC, "Function")?;
        Ok(Func {
            module_idx: (self.obj >> 32) as u32,
            func_idx: self.obj as u32,
        })
    }

    #[inline]
    pub fn get_string(&self) -> YsResult<&'static mut String> {
        self.check_type(VT_STRING, "String")?;
        let m = self.get_heap_obj::<String>()?;
        Ok(m.get_object())
    }

    #[inline]
    pub fn get_object(&self) -> YsResult<&'static mut HashMap<String, Value>> {
        self.check_type(VT_OBJECT, "Object")?;
        let m = self.get_heap_obj::<HashMap<String, Value>>()?;
        Ok(m.get_object())
    }

    #[inline]
    pub fn get_array(&self) -> YsResult<&'static mut Vec<Value>> {
        self.check_type(VT_ARRAY, "Array")?;
        let m = self.get_heap_obj::<Vec<Value>>()?;
        Ok(m.get_object())
    }

    #[inline]
    pub fn get_byte_array(&self) -> YsResult<&'static mut Vec<u8>> {
        self.check_type(VT_BYTEARRAY, "ByteArray")?;
        let m = self.get_heap_obj::<Vec<u8>>()?;
        Ok(m.get_object())
    }

    #[inline]
    pub fn get_closure(&self) -> YsResult<&'static mut Closure> {
        self.check_type(VT_CLOSURE, "Closure")?;
        let m = self.get_heap_obj::<Closure>()?;
        Ok(m.get_object())
    }

    #[inline]
    pub fn get_upvalue(&self) -> YsResult<&'static mut UpValue> {
        self.check_type(VT_UPVALUE, "UpValue")?;
        let m = self.get_heap_obj::<UpValue>()?;
        Ok(m.get_object())
    }

    #[inline]
    pub fn get_range(&self) -> YsResult<&'static mut RangeValue> {
        self.check_type(VT_RANGE, "Range")?;
        let m = self.get_heap_obj::<RangeValue>()?;
        Ok(m.get_object())
    }

    #[inline]
    pub fn get_iterator(&self) -> YsResult<&'static mut IteratorValue> {
        self.check_type(VT_ITERATOR, "Iterator")?;
        let m = self.get_heap_obj::<IteratorValue>()?;
        Ok(m.get_object())
    }

    #[inline]
    pub fn get_heap_obj<T>(&self) -> YsResult<&'static mut YsObject<T>>
    where
        T: Sized,
    {
        if !self.is_heap_obj() {
            return Err(type_error!("{:?} is not a heap object", self));
        }
        let r = unsafe { &mut *(self.obj as *const YsObject<T> as *mut YsObject<T>) };
        Ok(r)
    }

    #[inline]
    pub fn is_int(&self) -> bool {
        self.is(VT_INTEGER)
    }

    #[inline]
    pub fn is_float(&self) -> bool {
        self.is(VT_FLOAT)
    }

    #[inline]
    pub fn is_bool(&self) -> bool {
        self.is(VT_BOOL)
    }
}

// pub enum Value {
//     Null,
//     Integer(i64),
//     Float(f64),
//     Bool(bool),

//     StringRef(usize),    // Index into Heap
//     ObjectRef(usize),    // Index into Heap
//     ArrayRef(usize),     // Index into Heap
//     ByteArrayRef(usize), // Index into Heap
//     ClosureRef(usize),   // Index into Heap (Closure object)
//     ObjectCallRef(usize),// index into heap
//     RangeRef(usize),     // Index into Heap (Range object)
//     IteratorRef(usize),  // Index into Heap (Iterator object)
//     ErrorRef(usize),     // Index into heap
//     OpaqueRef(usize),    // Index into Heap (Opaque object)

//     ModuleRef(usize),    // Index into vm loaded modules
//     YrRef(u64),          // yr id
// }

const fn to_raw_type<T>(t: &YsObjectType<T>) -> &YsObjectType<()> {
    let p = t as *const YsObjectType<T> as *const YsObjectType<()>;
    unsafe { &*p }
}

/// methods on Value
// impl Value {

//     pub fn get_heap_obj(&self) -> YsResult<&mut YsObject<()>> {
//         todo!()
//     }

//     pub fn is_heap_obj(&self) -> bool {
//         match self {
//             Value::Null |
//             Value::Integer(_) |
//             Value::Float(_) |
//             Value::Bool(_) |
//             Value::ModuleRef(_) |
//             Value::YrRef(_) => false,

//             Value::StringRef(_) | ObjectRef(_) |
//             Value::ArrayRef(_) | ByteArrayRef(_) |
//             Value::ClosureRef(_) | ObjectCallRef(_) |
//             RangeRef(_) | IteratorRef(_) |
//             ErrorRef(_) | OpaqueRef(_) => true
//         }
//     }

//     pub fn get_type(&self, h: &Heap) -> YsResult<&'static YsObjectType<()>> {
//         let t = match self {
//             Value::Null => &*NULLTYPE,
//             Value::Integer(_) => to_raw_type(&*INTEGERTYPE),
//             Value::Float(_) => to_raw_type(&*FLOATTYPE),
//             Value::Bool(_) => to_raw_type(&*BOOLTYPE),
//             Value::ModuleRef(_) => to_raw_type(&*MODULETYPE),
//             Value::YrRef(_) => to_raw_type(&*YRTYPE),

//             Value::StringRef(i) | ObjectRef(i) |
//             Value::ArrayRef(i) | ByteArrayRef(i) |
//             Value::ClosureRef(i) | ObjectCallRef(i) |
//             RangeRef(i) | IteratorRef(i) |
//             ErrorRef(i) | OpaqueRef(i) => {
//                 let o = h.get_heap_object_raw(*i)?;
//                 o.get_type()
//             }

//         };
//         Ok(t)
//     }

//     pub fn get_property(&self, key: &str, h: &Heap) -> YsResult<Option<Value>> {
//         let t = self.get_type(h)?;
//         // t.load_attr

//         todo!()
//     }

//     pub fn get_int(&self) -> YsResult<i64> {
//         match self {
//             Value::Integer(i) => Ok(*i),
//             _ => {
//                 return Err(type_error!("Value is not an Integer: {:?}", self));
//             }
//         }
//     }

//     pub fn get_float(&self) -> YsResult<f64> {
//         match self {
//             Value::Float(f) => Ok(*f),
//             _ => {
//                 return Err(type_error!("Value is not a Float: {:?}", self));
//             }
//         }
//     }

//     pub fn get_bool(&self) -> YsResult<bool> {
//         match self {
//             Value::Bool(b) => Ok(*b),
//             _ => {
//                 return Err(type_error!("Value is not a Bool: {:?}", self));
//             }
//         }
//     }

//     pub fn get_string(&self, h: &Heap) -> YsResult<&mut String> {
//         match self {
//             Value::StringRef(b) => {
//                 let r = h.get_string(*b)? as *mut String;
//                 let sr = unsafe { &mut *r };
//                 Ok(sr)
//             }
//             _ => {
//                 return Err(type_error!("Value is not a String: {:?}", self));
//             }
//         }
//     }

//     pub fn get_array(&self, h: &Heap) -> YsResult<&mut Vec<Value>> {
//         match self {
//             Value::ArrayRef(b) => {
//                 let r = h.get_array(*b)? as *mut Vec<Value>;
//                 let ar = unsafe { &mut *r };
//                 Ok(ar)
//             }
//             _ => {
//                 return Err(type_error!("Value is not an Array: {:?}", self));
//             }
//         }
//     }

//     pub fn get_object(&self, h: &Heap) -> YsResult<&mut HashMap<String, Value>> {
//         match self {
//             Value::ObjectRef(b) => {
//                 let r = h.get_object(*b)? as *mut HashMap<String, Value>;
//                 let or = unsafe { &mut *r };
//                 Ok(or)
//             }
//             _ => {
//                 return Err(type_error!("Value is not an Object: {:?}", self));
//             }
//         }
//     }

//     pub fn get_closure(&self, h: &Heap) -> YsResult<&mut Closure> {
//         match self {
//             Value::ClosureRef(b) => {
//                 let r = h.get_closure(*b)? as *mut Closure;
//                 let cr = unsafe { &mut *r };
//                 Ok(cr)
//             }
//             _ => {
//                 return Err(type_error!("Value is not a Closure: {:?}", self));
//             }
//         }
//     }

//     pub fn get_byte_array(&self, h: &Heap) -> YsResult<&mut Vec<u8>> {
//         match self {
//             Value::ByteArrayRef(b) => {
//                 let r = h.get_byte_array(*b)? as *mut Vec<u8>;
//                 let br = unsafe { &mut *r };
//                 Ok(br)
//             }
//             _ => {
//                 return Err(type_error!("Value is not a ByteArray: {:?}", self));
//             }
//         }
//     }

//     pub fn get_range(&self, h: &Heap) -> YsResult<&mut RangeValue> {
//         match self {
//             Value::RangeRef(b) => {
//                 let r = h.get_range(*b)? as *mut RangeValue;
//                 let rr = unsafe { &mut *r };
//                 Ok(rr)
//             }
//             _ => {
//                 return Err(type_error!("Value is not a Range: {:?}", self));
//             }
//         }
//     }

//     pub fn get_iterator(&self, h: &Heap) -> YsResult<&mut IteratorValue> {
//         match self {
//             Value::IteratorRef(b) => {
//                 let r = h.get_iterator(*b)? as *mut IteratorValue;
//                 let ir = unsafe { &mut *r };
//                 Ok(ir)
//             }
//             _ => {
//                 return Err(type_error!("Value is not an Iterator: {:?}", self));
//             }
//         }
//     }

//     pub fn get_opaque(&self, h: &Heap) -> YsResult<&mut YsObject<()>> {
//         match self {
//             Value::OpaqueRef(b) => {
//                 let r = h.get_heap_object(*b)? as *mut YsObject<()>;
//                 let or = unsafe { &mut *r };
//                 Ok(or)
//             }
//             _ => {
//                 return Err(type_error!("Value is not an Opaque: {:?}", self));
//             }
//         }
//     }

//     pub fn get_error(&self, h: &Heap) -> YsResult<&mut YsError> {
//         match self {
//             Value::ErrorRef(b) => {
//                 let r = h.get_error(*b)? as *mut YsError;
//                 let er = unsafe { &mut *r };
//                 Ok(er)
//             }
//             _ => {
//                 return Err(type_error!("Value is not an Error: {:?}", self));
//             }
//         }
//     }

//     pub fn get_module_id(&self) -> YsResult<usize> {
//         match self {
//             Value::ModuleRef(b) => Ok(*b),
//             _ => {
//                 return Err(type_error!("Value is not a Module: {:?}", self));
//             }
//         }
//     }

//     pub fn get_yr_id(&self) -> YsResult<u64> {
//         match self {
//             Value::YrRef(id) => Ok(*id),
//             _ => {
//                 return Err(type_error!("Value is not a Y routine: {:?}", self));
//             }
//         }
//     }
// }

impl Value {
    pub fn format(&self, heap: &Heap) -> String {
        let mut visited = HashSet::new();
        self.format_recursive(heap, &mut visited)
    }

    fn format_recursive(&self, heap: &Heap, visited: &mut HashSet<Value>) -> String {
        let t = self.get_type();
        match t {
            VT_NULL => "null".to_string(),
            VT_INTEGER => self.get_int().unwrap().to_string(),
            VT_FLOAT => self.get_float().unwrap().to_string(),
            VT_BOOL => self.get_bool().unwrap().to_string(),
            VT_STRING => self.get_string().unwrap().to_string(),
            VT_ARRAY =>  {
                let mut parts = Vec::new();
                for v in self.get_array().unwrap() {
                    parts.push(v.format_recursive(heap, visited));
                }
                format!("[ {} ]", parts.join(", "))
            },
            VT_BYTEARRAY =>  {
                format!("ByteArray(<{} bytes>)", self.get_byte_array().unwrap().len())
            },
            VT_OBJECT => {
                if !visited.insert(*self) {
                    return format!("<Ref Cycle Object({:?})>", *self);
                }
                let map = self.get_object().unwrap();
                let mut parts = Vec::new();
                for (k, v) in map {
                    let v_str = v.format_recursive(heap, visited);
                    parts.push(format!("\"{}\": {}", k, v_str));
                }
                parts.sort(); // Deterministic output
                format!("{{ {} }}", parts.join(", "))
            }
            VT_FUNC => {
                format!("<function at {:?}>", *self)
            }
            VT_CLOSURE => {
                format!("<closure at {:?}>", *self)
            }
            _ => {
                format!("<object of type {} at {:?}>", t, *self)
            }
            // Value::ObjectCallRef(idx) => {
            //     format!("<object call at {}>", idx)
            // }
            // Value::ModuleRef(idx) => {
            //     format!("<module at {}>", idx)
            // }
            // Value::ErrorRef(idx) => {
            //     format!("<error at {}>", idx)
            // }
            // Value::RangeRef(idx) => match heap.get_range(*idx) {
            //     Ok(range) => {
            //         if range.is_empty() {
            //             return "Range(EMPTY)".to_string();
            //         }
            //         let step_str = if range.step == 1 {
            //             "".to_string()
            //         } else {
            //             format!(", step: {}", range.step)
            //         };
            //         let inclusive_str = if range.inclusive { ", inclusive" } else { "" };
            //         format!(
            //             "Range(first: {}, last: {}{}{})",
            //             range.first, range.last, step_str, inclusive_str
            //         )
            //     }
            //     Err(_) => format!("RangeRef(<invalid index {}>)", idx),
            // },
            // Value::IteratorRef(idx) => match heap.get_iterator(*idx) {
            //     Ok(iter) => {
            //         format!(
            //             "Iterator(source: {:?}, pos: {}, keys: {:?})",
            //             iter.source, iter.pos, iter.keys
            //         )
            //     }
            //     Err(_) => format!("IteratorRef(<invalid index {}>)", idx),
            // },
            // Value::YrRef(id) => {
            //     format!("Y routine(id: {})", id)
            // }

            // Value::OpaqueRef(idx) => {
            //     format!("OpaqueRef({})", idx)
            // }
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

#[derive(Debug, Clone)]
pub enum Callable {
    Func(Func),
    Closure(Value), // VT_CLOSURE
    ObjectMeth(ObjectMethodCall),
}

type MethodIndex = u32;

#[derive(Debug, Clone)]
pub enum MethodCallable {
    Method(MethodIndex),
    Func(Func),
    Closure(Value), // VT_CLOSURE
}

#[derive(Debug, Clone)]
pub struct ObjectMethodCall {
    this: Value,
    method: MethodCallable,
}

#[derive(Debug, Clone, Copy)]
pub struct Func {
    pub module_idx: u32,
    pub func_idx: u32,
}

/// closure is a function plus upvalues
#[derive(Debug, Clone)]
pub struct Closure {
    pub func: Func,
    pub upvalues: Vec<Value>,
}

pub type Constructor = fn(&[Value]) -> YsResult<Value>;
pub type Destructor = fn(Value);

pub type NativeMethod = fn(Value, &[Value]) -> YsResult<CallResult>;

pub struct Operators {
    pub add: Option<NativeMethod>,
    pub sub: Option<NativeMethod>,
    pub mul: Option<NativeMethod>,
    pub div: Option<NativeMethod>,
    pub rem: Option<NativeMethod>,
    pub eq: Option<NativeMethod>,
    pub lt: Option<NativeMethod>,
}

impl Operators {
    fn new() -> Self {
        Self {
            add: None,
            sub: None,
            mul: None,
            div: None,
            rem: None,
            eq: None,
            lt: None,
        }
    }
}

pub struct YsObjectType<T: Sized + 'static> {
    obj: YsObject<()>,
    vt: u32, // VT_XXX
    name: &'static str,
    constructor: Option<Constructor>,
    destructor: Option<Destructor>,
    pub methods_ref: HashMap<&'static str, u32>,
    pub methods: Vec<NativeMethod>,
    pub get_attr: Option<fn(Value, Value) -> YsResult<Option<Value>>>,
    pub operators: Operators,
    _mark: PhantomData<T>,
}

unsafe impl<T> Sync for YsObjectType<T> {}
unsafe impl<T> Send for YsObjectType<T> {}

static YS_TYPE_TYPE: LazyLock<&'static YsObjectType<()>> = LazyLock::new(|| {
    let t = init_ys_object_root_type();
    t
});

fn init_ys_object_root_type() -> &'static YsObjectType<()> {
    let t = YsObjectType {
        obj: YsObject {
             node: Node::new(),
            __type: std::ptr::null(),
            rc: AtomicU64::new(0),
            obj: UnsafeCell::new(()),
        },
        name: "Type",
        vt: 0,
        constructor: None,
        destructor: None,
        methods: Vec::new(),
        methods_ref: HashMap::new(),
        get_attr: None,
        operators: Operators::new(),
        _mark: PhantomData,
    };
    let mp = Box::leak(Box::new(t));
    mp.vt = VT_OPAQUE as u32;
    mp.obj.__type = mp as *const YsObjectType<()>;
    mp.obj.obj = UnsafeCell::new(());
    mp
}

// static dyn_types: LazyLock<RwLock<HashMap<u32, &'static YsObjectType<()>>>> = LazyLock::new(|| RwLock::new(HashMap::new()));

// pub fn register_type(t: &'static mut YsObjectType<()>) {
//     let mut lock = dyn_types.write().unwrap();
//     t.id = lock.len() as u32;
//     let m = &mut *lock;
//     m.insert(t.id, t);
// }

// pub fn get_type(id: u32) -> Option<&'static YsObjectType<()>> {
//     let lock = dyn_types.read().unwrap();
//     lock.get(&id).map(|r| *r)
// }

impl<T: Sized + 'static> YsObjectType<T> {
    fn new0(name: &'static str) -> Self {
        Self {
            obj: YsObject::new((), *YS_TYPE_TYPE),
            name: name,
            vt: 0,
            constructor: None,
            destructor: None,
            methods: Vec::new(),
            methods_ref: HashMap::new(),
            get_attr: None,
            operators: Operators::new(),
            _mark: PhantomData,
        }
    }

    pub fn alloc_object(&self, v: T) -> &mut YsObject<T>
    where
        T: Sized,
    {
        let p = Box::new(YsObject::new(v, self));
        let r = Box::leak(p);
        r
    }

    pub fn load_attr(&self, obj: Value, key: Value) -> YsResult<Option<Value>> {
        if let Some(l) = self.get_attr {
             l(obj, key)
        } else {
            let k = key.get_string()?;
            let a = self.methods_ref.get(k.as_str()).ok_or(argument_error!("Attribute not found: {}.{}", self.name, k))?;
            let c = Callable::ObjectMeth(ObjectMethodCall { this: obj, method: MethodCallable::Method(*a) });
            Ok(Some(Value::callable(c)?))
        }
    }

    // #[inline]
    // pub fn make_mcall_type(&self, method_idx: usize) -> u64 {
    //     let o = (VT_NMCALL as u64) << TYPE_SHIFT | (self.id as u64) << NMCALL_TYPE_SHIFT | (method_idx as u64) & NMCALL_METH_MASK;
    //     o
    // }

    // #[inline]
    // pub fn make_mcall_ys(&self, f: Func) -> u64 {
    //     let o = (VT_YMCALL as u64) << TYPE_SHIFT | (f.module_idex as u64) << YMCALL_MOD_SHIFT | (f.func_idx as u64) & YMCALL_FUNC_MASK;
    //     o
    // }

    // #[inline]
    // pub fn make_mcall_closure(&self, f: *const YsObject<Closure>) -> u64 {
    //     let o = (VT_CMCALL as u64) << TYPE_SHIFT | f as u64;
    //     o
    // }

    // pub fn decode_callable(&self, )

    // pub fn decode_method_call(mcall: Value) -> YsResult<MethodCall> {
    //     let t = mcall.get_type();
    //     match t {
    //         VT_NMCALL => {
    //             let tp_idx = (mcall.obj >> NMCALL_METH_BITS) & NMCALL_TYPE_SHIFT;
    //             let tp = get_value_type(tp_idx as usize);
    //             let m_idx = mcall.obj & NMCALL_METH_MASK;
    //             let m = tp.methods.get(m_idx as usize).ok_or_else(|| vm_error!("No method at index: {}", m_idx))?;
    //             let c =
    //         }
    //     }
    //     todo!()
    // }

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

    pub fn new(
        name: &'static str,
        methods: HashMap<&'static str, NativeMethod>,
        vt: u32,
    ) -> &'static mut YsObjectType<T> {
        let mut t = Self::new0(name);
        methods.iter().for_each(|(k, v)| {
            let i = t.methods.len();
            t.methods.push(*v);
            t.methods_ref.insert(*k, i as u32);
        });
        t.operators.add = methods.get("+").copied();
        t.operators.sub = methods.get("-").copied();
        t.operators.mul = methods.get("*").copied();
        t.operators.div = methods.get("/").copied();
        t.operators.rem = methods.get("%").copied();
        t.operators.eq = methods.get("=").copied();
        t.operators.lt = methods.get("<").copied();

        let p = Box::new(t);
        let mp = Box::leak(p);
        mp.vt = vt;
        mp.obj.__type = *YS_TYPE_TYPE as *const YsObjectType<()>;
        mp.obj.obj = UnsafeCell::new(());

        // register_type(unsafe { &mut *(mp as *mut YsObjectType<T> as *mut YsObjectType<()>) });
        mp
    }

    pub fn name(&self) -> &str {
        self.name
    }
    pub fn drop(&self, obj: Value) {
        if let Some(d) = self.destructor {
            d(obj);
        }
    }
}

#[derive(Debug)]
pub struct YsObject<T: Sized + 'static> {
    pub node: Node,
    pub __type: *const YsObjectType<T>,
    pub rc: AtomicU64,
    pub obj: UnsafeCell<T>,
}

impl<T: Sized> YsObject<T> {
    fn new(v: T, t: &YsObjectType<T>) -> Self {
        Self {
            node: Node::new(),
            __type: t as *const YsObjectType<T>,
            rc: AtomicU64::new(0),
            obj: UnsafeCell::new(v),
        }
    }

    // pub fn get(&self) -> &Self {
    //     unsafe { &mut *(self.object as *mut Object<T>) }.rc.fetch_add(1, Acquire);
    //     self
    // }

    // pub fn put<F>(&mut self, mut heap_free: F)
    //  where F: FnMut()
    // {
    //     let o = unsafe { &mut *(self.object as *mut Object<T>) };
    //     loop {
    //         let c = o.rc.load(Relaxed);
    //         if c == 0 { // already released
    //             break;
    //         }
    //         let r = c - 1;
    //         let ret = o.rc.compare_exchange(c, r, Release, Relaxed);
    //         if let Ok(_) = ret {
    //             if r == 0 { // rc 1->0: release, should be only called once.
    //                 let _b = unsafe {
    //                     Box::from_raw(&mut *(self.object as *mut Object<T>))
    //                 };
    //                 self.object = std::ptr::null();

    //                 heap_free(); // free the heap slot

    //             }
    //             break;
    //         }
    //     }
    // }

    pub fn get_type(&self) -> &'static YsObjectType<T> {
        unsafe { &*self.__type }
    }

    pub fn get_object(&self) -> &mut T {
        unsafe { &mut *self.obj.get() }
    }

    pub fn get_as<R>(&self) -> &mut R {
        unsafe { &mut *(self.obj.get() as *mut R) }
    }

    // pub fn get_properties(&self) -> &mut HashMap<String, Value> {
    //     &mut unsafe { &mut *(self.object as *mut Object<T>) }.loaded_properties
    // }

    // pub fn move_to_raw(self) -> YsObject<()> {
    //     YsObject {
    //         __type: self.__type as *const YsObjectType<()>,
    //         object: self.object as *const Object<()>,
    //     }
    // }

    #[inline]
    pub fn from_raw(o: &mut YsObject<()>) -> &mut YsObject<T> {
        unsafe { &mut *(o as *const YsObject<()> as *mut YsObject<T>) }
    }

    #[inline]
    pub fn to_raw(o: &mut YsObject<T>) -> *const YsObject<()> {
        o as *const YsObject<T> as *const YsObject<()>
    }
}

// #[derive(Debug)]
// pub enum HeapObject {
//     Free,
//     Object(YsObject<()>),
// }

// impl HeapObject {
//     pub fn get_object_raw(&mut self) -> YsResult<&mut YsObject<()>> {
//         match self {
//             HeapObject::Object(o) => Ok(o),
//             _ => Err(vm_error!("Heap reference error")),
//         }
//     }

//     pub fn get_object<T>(&mut self) -> YsResult<&mut YsObject<T>> {
//         Ok(YsObject::from_raw(self.get_object_raw()?))
//     }
// }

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
pub struct NativeMethodFrame {
    pub this: Value,
    pub method: NativeMethod,
    pub func_name: &'static str, // string
}

#[derive(Debug, Clone)]
pub struct YsCallFrame {
    pub module_idx: usize,
    pub func_index: usize,
    pub module: &'static Module,
    pub func: &'static Function,
    pub ip: usize,
    pub upvalues: Vec<Value>, // UpValues
    pub function_name: String,
}

#[derive(Debug, Clone)]
pub enum Frame {
    NativeMethodFrame(NativeMethodFrame),
    YsCallFrame(YsCallFrame),
}

#[derive(Debug, Clone)]
pub struct CallFrame {
    pub local_variables: Vec<(Value, *const UpValue)>,
    pub frame: Frame,
}

impl CallFrame {
    pub fn new(
        vm: &Arc<YsVM>,
        args: Vec<Value>,
        callable: Callable,
    ) -> Result<Self, YsError> {
        let mut loc = Vec::with_capacity(args.len());
        for v in &args {
            loc.push((*v, std::ptr::null())); // not referenced by any inner closure initially
        }
        let f = match callable {
            Callable::Func(f) => (f, None),
            Callable::Closure(c) => {
                let closure = c.get_closure()?;
                (closure.func, None)
            }
            Callable::ObjectMeth(m) => {
                let this = m.this;
                match m.method {
                    MethodCallable::Func(f) => (f, Some(this)),
                    MethodCallable::Closure(c) => {
                        let closure = c.get_closure()?;
                        (closure.func, Some(this))
                    }
                    MethodCallable::Method(m) => {
                        let t = this.get_obj_type()?;
                        let meth = *t.methods.get(m as usize).ok_or(vm_error!(
                            "Method not found, index: {}, type: {}",
                            m,
                            t.name
                        ))?;
                        let frame = Frame::NativeMethodFrame(NativeMethodFrame {
                            this,
                            method: meth,
                            func_name: "",
                        });
                        return Ok(Self {
                            local_variables: loc,
                            frame,
                        });
                    }
                }
            }
        };
        if let Some(v) = f.1 {
            loc.insert(0, (v, std::ptr::null()));
        }

        let mut module = vm.get_module(f.0.module_idx as usize)?;
        let mut func = module
            .module
            .get_function(f.0.func_idx as usize)
            .ok_or_else(|| {
                vm_error!(
                    "Function not found, index: {}, module: {}",
                    f.0.func_idx,
                    &module.module.name
                )
            })?;

        let mut m_idx = f.0.module_idx as usize;
        let mut f_idx = f.0.func_idx as usize;
        if func.is_native() && module.module.ex_module.is_none() {
            // only builtin functions called without the module prefix go here
            let m = vm.load_module("builtin")?;
            let bm = m.0.module;
            let bf = bm.load_function(&func.name).ok_or_else(|| {
                runtime_error!("No builtin function found: {}", &func.name)
            })?;
            if bm.ex_module.is_none() {
                return Err(vm_error!("No interpreter for native function: {}", &func.name));
            }
            m_idx = m.1;
            f_idx = bf.0;
            module = m.0;
            func = bf.1;
        }

        Ok(CallFrame {
            local_variables: loc,
            frame: Frame::YsCallFrame(YsCallFrame {
            module_idx: m_idx,
            func_index: f_idx,
            module: module.module,
            func: func,
            ip: 0,
            upvalues: Vec::new(),
            function_name: func.name.clone(),
            })
        })
    }

    pub fn close_upvalues(&self) {
        self.local_variables
            .iter()
            .filter(|(_, u)| !(*u).is_null())
            .map(|(v, i)| (v, unsafe { &mut *(*i as *mut UpValue) }))
            .for_each(|(v, r)| r.close(*v));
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

// fn register_value_type(t: *const YsObjectType<()>) {
//     unsafe {
//         let r = &mut *(t as *mut YsObjectType<()>);
//         if r.id == VT_OPAQUE as usize {
//             let i = TYPES.len();
//             r.id = i;
//         }
//         TYPES.push(r);
//     };
// }

// pub fn get_value_type(i: usize) -> &'static YsObjectType<()> {
//     unsafe { *TYPES.get(i).unwrap() }
// }

// pub static mut X: Vec<u8> = Vec::new();

// pub static mut TYPES: LazyLock<Vec<&'static YsObjectType<()>>> = LazyLock::new(|| {

//     Vec::new()
// });

/// order matters
pub static YS_TYPES: LazyLock<[&'static YsObjectType<()>; VT_MAX as usize]> = LazyLock::new(|| {
    [
        to_raw_type(*NULLTYPE),
        to_raw_type(*INTEGERTYPE),
        to_raw_type(*FLOATTYPE),
        to_raw_type(*BOOLTYPE),
        to_raw_type(*FUNCTYPE),
        to_raw_type(*NMCALLTYPE),
        to_raw_type(*YMCALLTYPE),
        to_raw_type(*CMCALLTYPE),
        to_raw_type(*MODULETYPE),
        to_raw_type(*YRTYPE),
        to_raw_type(*STRINGTYPE),
        to_raw_type(*OBJECTTYPE),
        to_raw_type(*ARRAYTYPE),
        to_raw_type(*BYTEARRAYTYPE),
        to_raw_type(*CLOSURETYPE),
        to_raw_type(*UPVALUETYPE),
        to_raw_type(*RANGETYPE),
        to_raw_type(*ITERATORTYPE),
        to_raw_type(*YSERRORTYPE),
    ]
});

fn no_check_div_zero(_: &Value) -> YsResult<()> {
    Ok(())
}

fn check_div_zero(b: &Value) -> YsResult<()> {
    if b.get_type() == VT_INTEGER && b.get_int()? == 0 {
        Err(argument_error!("Division by zero"))
    } else {
        Ok(())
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
            if a.get_type() == VT_INTEGER && b.get_type() == VT_INTEGER {
                $check(b)?;
                Ok(Value::int(a.get_int()? $op b.get_int()?))
            } else if a.get_type() == VT_FLOAT && b.get_type() == VT_FLOAT {
                Ok(Value::float(a.get_float()? $op b.get_float()?))
            } else if a.get_type() == VT_INTEGER && b.get_type() == VT_FLOAT {
                Ok(Value::float(a.get_int()? as f64 $op b.get_float()?))
            } else if a.get_type() == VT_FLOAT && b.get_type() == VT_INTEGER {
                Ok(Value::float(a.get_float()? $op b.get_int()? as f64))
            } else {
                Err(argument_error!(
                    "Invalid types for {}: {:?} and {:?}",
                    stringify!($op), a, b))
            }
        }
    };
}

macro_rules! numeric_rel_op {
    ($name:ident, $op:tt) => {
        fn $name(a: &Value, b: &Value) -> YsResult<Value> {
            if a.get_type() == VT_INTEGER && b.get_type() == VT_INTEGER {
                Ok(Value::bool(a.get_int()? $op b.get_int()?))
            } else if a.get_type() == VT_FLOAT && b.get_type() == VT_FLOAT {
                Ok(Value::bool(a.get_float()? $op b.get_float()?))
            } else if a.get_type() == VT_INTEGER && b.get_type() == VT_FLOAT {
                Ok(Value::bool((a.get_int()? as f64) $op b.get_float()?))
            } else if a.get_type() == VT_FLOAT && b.get_type() == VT_INTEGER {
                Ok(Value::bool(a.get_float()? $op b.get_int()? as f64))
            } else {
                Err(argument_error!(
                    "Invalid types for {}: {:?} and {:?}",
                    stringify!($op), a, b))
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

type Null = ();
#[ys_type(Null, "Null", VT_NULL)]
impl NullType {}

#[ys_type(i64, "Integer", VT_INTEGER)]
impl IntegerType {
    // #[encode_mcall]
    // pub fn e_mcall(mcall: MethodCall) -> YsResult<Value> {
    //     todo!()
    // }

    // #[decode_mcall]
    // pub fn d_mcall(mcall: Value) -> YsResult<MethodCall> {
    //     todo!()
    // }

    #[method("+")]
    pub fn add(this: Value, args: &[Value]) -> YsResult<CallResult> {
        check_args(args, 1)?;
        Ok(CallResult::Return(Some(numeric_add(&this, &args[0])?)))
    }

    #[method("-")]
    pub fn sub(this: Value, args: &[Value]) -> YsResult<CallResult> {
        check_args(args, 1)?;
        Ok(CallResult::Return(Some(numeric_sub(&this, &args[0])?)))
    }

    #[method("*")]
    pub fn mul(this: Value, args: &[Value]) -> YsResult<CallResult> {
        check_args(args, 1)?;
        Ok(CallResult::Return(Some(numeric_mul(&this, &args[0])?)))
    }

    #[method("/")]
    pub fn div(this: Value, args: &[Value]) -> YsResult<CallResult> {
        check_args(args, 1)?;
        Ok(CallResult::Return(Some(numeric_div(&this, &args[0])?)))
    }

    #[method("%")]
    pub fn mod_(this: Value, args: &[Value]) -> YsResult<CallResult> {
        check_args(args, 1)?;
        Ok(CallResult::Return(Some(numeric_mod(&this, &args[0])?)))
    }

    #[method("=")]
    pub fn equal(this: Value, args: &[Value]) -> YsResult<CallResult> {
        check_args(args, 1)?;
        Ok(CallResult::Return(Some(numeric_equal(&this, &args[0])?)))
    }

    #[method("<")]
    pub fn less_than(this: Value, args: &[Value]) -> YsResult<CallResult> {
        check_args(args, 1)?;
        Ok(CallResult::Return(Some(numeric_less_than(
            &this, &args[0],
        )?)))
    }

    #[method("asFloat")]
    pub fn as_float(this: Value, _args: &[Value]) -> YsResult<CallResult> {
        Ok(CallResult::Return(Some(Value::float(
            this.get_int()? as f64
        ))))
    }

    #[method("asBool")]
    pub fn as_bool(this: Value, _args: &[Value]) -> YsResult<CallResult> {
        Ok(CallResult::Return(Some(Value::bool(
            if this.get_int()? == 0 { false } else { true },
        ))))
    }
}

#[ys_type(f64, "Float", VT_FLOAT)]
impl FloatType {
    #[method("+")]
    pub fn add(this: Value, args: &[Value]) -> YsResult<CallResult> {
        check_args(args, 1)?;
        Ok(CallResult::Return(Some(numeric_add(&this, &args[0])?)))
    }

    #[method("-")]
    pub fn sub(this: Value, args: &[Value]) -> YsResult<CallResult> {
        check_args(args, 1)?;
        Ok(CallResult::Return(Some(numeric_sub(&this, &args[0])?)))
    }

    #[method("*")]
    pub fn mul(this: Value, args: &[Value]) -> YsResult<CallResult> {
        check_args(args, 1)?;
        Ok(CallResult::Return(Some(numeric_mul(&this, &args[0])?)))
    }

    #[method("/")]
    pub fn div(this: Value, args: &[Value]) -> YsResult<CallResult> {
        check_args(args, 1)?;
        Ok(CallResult::Return(Some(numeric_div(&this, &args[0])?)))
    }

    #[method("%")]
    pub fn mod_(this: Value, args: &[Value]) -> YsResult<CallResult> {
        check_args(args, 1)?;
        Ok(CallResult::Return(Some(numeric_mod(&this, &args[0])?)))
    }

    #[method("=")]
    pub fn equal(this: Value, args: &[Value]) -> YsResult<CallResult> {
        check_args(args, 1)?;
        Ok(CallResult::Return(Some(numeric_equal(&this, &args[0])?)))
    }

    #[method("<")]
    pub fn less_than(this: Value, args: &[Value]) -> YsResult<CallResult> {
        check_args(args, 1)?;
        Ok(CallResult::Return(Some(numeric_less_than(
            &this, &args[0],
        )?)))
    }

    #[method("asInt")]
    pub fn as_int(this: Value, _: &[Value]) -> YsResult<CallResult> {
        Ok(CallResult::Return(Some(Value::int(
            this.get_float()? as i64
        ))))
    }

    #[method("asBool")]
    pub fn as_bool(this: Value, _: &[Value]) -> YsResult<CallResult> {
        Ok(CallResult::Return(Some(Value::bool(
            if this.get_float()? == 0. { false } else { true },
        ))))
    }
}

#[ys_type(bool, "Bool", VT_BOOL)]
impl BoolType {
    #[method("=")]
    pub fn equal(this: Value, args: &[Value]) -> YsResult<CallResult> {
        check_args(args, 1)?;
        Ok(CallResult::Return(Some(Value::bool(
            this.get_bool()? == args[0].get_bool()?,
        ))))
    }
}

#[ys_type(Func, "Function", VT_FUNC)]
impl FuncType {}

#[ys_type(ObjectMethodCall, "NMCall", VT_NMCALL)]
impl NMcallType {}

#[ys_type(ObjectMethodCall, "YMCall", VT_YMCALL)]
impl YMcallType {}

#[ys_type(ObjectMethodCall, "CMCall", VT_CMCALL)]
impl CMcallType {}

#[ys_type(Null, "Module", VT_MODULE)]
impl ModuleType {

    #[get_attr]
    fn get_attr(this: Value, key: Value) -> YsResult<Option<Value>> {
        let id = this.get_module_id()?;
        let m = cur_vm().get_module(id as usize)?;
        Ok(m.get_exports().get(key.get_string()?).cloned())
    }
}

#[ys_type(Null, "YsRoutine", VT_YR)]
impl YrType {}

#[ys_type(String, "String", VT_STRING)]
impl StringType {
    #[method("=")]
    pub fn equal(this: Value, args: &[Value]) -> YsResult<CallResult> {
        check_args(args, 1)?;
        let s1 = this.get_string()?;
        let s2 = args[0].get_string()?;
        Ok(CallResult::Return(Some(Value::bool(s1 == s2))))
    }

    #[method("+")]
    pub fn cat(this: Value, args: &[Value]) -> YsResult<CallResult> {
        check_args(args, 1)?;
        let s1 = this.get_string()?;
        let s2 = args[0].get_string()?;
        let r = s1.to_owned() + s2.as_str();
        Ok(CallResult::Return(Some(Value::string(r))))
    }

    #[method("parseInt")]
    pub fn parse_int(this: Value, _: &[Value]) -> YsResult<CallResult> {
        let s1 = this.get_string()?;
        let i = s1.parse::<i64>().map_err(|e| argument_error!("{}", e.to_string()))?;
        Ok(CallResult::Return(Some(Value::int(i))))
    }

    #[method("parseFloat")]
    pub fn parse_float(this: Value, _: &[Value]) -> YsResult<CallResult> {
        let s1 = this.get_string()?;
        let i = s1.parse::<f64>().map_err(|e| argument_error!("{}", e.to_string()))?;
        Ok(CallResult::Return(Some(Value::float(i))))
    }
}

// for the macro to work
type Obj = HashMap<String, Value>;
#[ys_type(Obj, "Object", VT_OBJECT)]
impl ObjectType {

    #[get_attr]
    fn get_attr(this: Value, key: Value) -> YsResult<Option<Value>> {
        let h = this.get_object()?;
        let k = key.get_string()?;
        Ok(h.get(k).cloned())
    }

}

#[ys_type(UpValue, "UpValue", VT_UPVALUE)]
impl UpValueType {}

#[ys_type(Closure, "Closure", VT_CLOSURE)]
impl ClosureType {}

type Array = Vec<Value>;
#[ys_type(Array, "Array", VT_ARRAY)]
impl ArrayType {}

type ByteArray = Vec<u8>;
#[ys_type(ByteArray, "ByteArray", VT_BYTEARRAY)]
impl ByteArrayType {}

#[ys_type(IteratorValue, "Iterator", VT_ITERATOR)]
impl IteratorType {}

#[ys_type(RangeValue, "Range", VT_RANGE)]
impl RangeType {}

#[ys_type(YsError, "Range", VT_ERROR)]
impl YsErrorType {}

// const VT_NMCALL: u8 = 5;
// const VT_YMCALL: u8 = 6;
// const VT_CMCALL: u8 = 7;

// const VT_MODULE: u8 = 8;
// const VT_YR: u8 = 9;

// /// ======== heap allocation=======
// const VT_HEAP_OBJ: u8 = 10;
// const VT_STRING: u8 = VT_HEAP_OBJ;
// const VT_OBJECT: u8 = VT_HEAP_OBJ + 1;
// const VT_ARRAY: u8 = VT_HEAP_OBJ + 2;
// const VT_BYTEARRAY: u8 = VT_HEAP_OBJ + 3;
// const VT_CLOSURE: u8 = VT_HEAP_OBJ + 4;
// const VT_RANGE: u8 = VT_HEAP_OBJ + 5;
// const VT_ITERATOR: u8 = VT_HEAP_OBJ + 6;
// const VT_ERROR: u8 = VT_HEAP_OBJ + 7;
// const VT_OPAQUE: u8 = VT_HEAP_OBJ + 8;
// const VT_MAX: u8 = VT_OPAQUE;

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

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use crate::{
        error::YsError,
        rt::{Closure, INTEGERTYPE, Value, YsObject, YsObjectType},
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
        // let mut oa = YsObjectType::<A>::new("A", HashMap::new()).alloc_object(a);

        // let aa = &oa;

        // if !Vec::<i32>::new().is_empty() {}
        // YsObjectType::<i64>::alloc_object(1i64, Box::leak(tp));

        // i.methods.get(k)
    }
}
